//! Playback: PlaybackInfo, the static stream (proxied to Tachyon's `/stream` in process, with its
//! exact Range semantics) and the start/progress/stopped reports that write watch state.

use axum::body::{Body, Bytes};
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, HeaderName, Method, Request, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::Json;
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde_json::Value;
use tachyon_catalog::{ProfileId, TitleId};
use tachyon_jellyfin_api::*;
use tower::ServiceExt;

use super::{json_value, lenient_json};
use crate::auth::Auth;
use crate::dto;
use crate::error::{JfError, JfResult};
use crate::ids::{self, IdKind};
use crate::params::Params;
use crate::store::{self, FileRow};
use crate::JfState;

use super::library::profile_for;

// ---- playback info --------------------------------------------------------------------------

fn title_of(id: &str) -> JfResult<i64> {
    ids::parse_title(id).ok_or_else(|| JfError::not_found("no such item"))
}

pub async fn playback_info(
    State(st): State<JfState>,
    a: Auth,
    Path(id): Path<String>,
    p: Params,
    peer: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    headers: HeaderMap,
    body: Bytes,
) -> JfResult<Json<PlaybackInfoResponse>> {
    let title = title_of(&id)?;
    let profile = profile_for(&st, &a, p.get("userid")).await?;
    if store::item_by_id(st.pool(), profile, title)
        .await?
        .is_none()
    {
        return Err(JfError::not_found("no such item"));
    }
    let mut dto_in: PlaybackInfoDto = lenient_json(&body).unwrap_or_default();
    // Clients outside the local network get the remote bitrate cap, as in Tachyon's own API.
    if let Some(cap_kbps) = remote_cap_kbps(&st, peer.map(|c| c.0.ip()), &headers).await {
        let asked = dto_in
            .max_streaming_bitrate
            .or_else(|| p.get("maxstreamingbitrate").and_then(|v| v.parse().ok()));
        dto_in.max_streaming_bitrate = Some(capped_bps(asked, cap_kbps));
    }
    let kind = store::title_kind(st.pool(), title)
        .await?
        .ok_or_else(|| JfError::not_found("no such item"))?;
    if !matches!(kind.as_str(), "movie" | "episode") {
        return Err(JfError::not_found("item is not playable"));
    }
    let play_session_id = hex::encode(rand::random::<[u8; 12]>());
    let mut files = store::files_for(st.pool(), &[title])
        .await?
        .remove(&title)
        .unwrap_or_default();
    store::healthy_first(&mut files, |s| st.hooks.source_down(s));
    if files.is_empty() {
        return Ok(Json(PlaybackInfoResponse {
            media_sources: Vec::new(),
            play_session_id: Some(play_session_id),
            error_code: Some(PlaybackErrorCode::NoCompatibleStream),
        }));
    }
    let wanted = dto_in
        .media_source_id
        .clone()
        .or_else(|| p.get("mediasourceid").map(str::to_owned));
    let selected: Vec<(usize, &FileRow)> = match wanted
        .as_deref()
        .and_then(|w| select_index(&files, title, w))
    {
        Some(i) => vec![(i, &files[i])],
        None => files.iter().enumerate().collect(),
    };
    let streams =
        store::streams_for(st.pool(), &files.iter().map(|f| f.id).collect::<Vec<_>>()).await?;
    let item = ids::title(title);
    let mut media_sources: Vec<MediaSourceInfo> = selected
        .iter()
        .map(|(i, f)| {
            dto::media_source(
                item,
                f,
                *i == 0,
                streams.get(&f.id).map(Vec::as_slice).unwrap_or(&[]),
                true,
            )
        })
        .collect();
    // The server's audio language is the default track when the file's own default isn't in it.
    let langs = tachyon_api::languages::audio_language_names(st.pool())
        .await
        .unwrap_or_default();
    for (src, (_, f)) in media_sources.iter_mut().zip(selected.iter()) {
        let rows = streams.get(&f.id).map(Vec::as_slice).unwrap_or(&[]);
        prefer_audio(src, rows, &langs);
    }
    // A client that sent a device profile it can't direct-play this file with gets an HLS
    // remux or transcode (NVENC when configured) of the first selected version.
    if let (Some(first), Some(&(_, file))) = (media_sources.first_mut(), selected.first()) {
        let rows = streams.get(&file.id).map(Vec::as_slice).unwrap_or(&[]);
        if let Some(url) = transcode_url(&st, &dto_in, &p, file, rows, &play_session_id).await {
            first.supports_direct_play = false;
            first.supports_direct_stream = false;
            first.supports_transcoding = true;
            first.transcoding_url = Some(url);
            first.transcoding_sub_protocol = MediaStreamProtocol::Hls;
            first.transcoding_container = Some("mp4".into());
        }
    }
    // Warm the open index of this file and the next episodes, like Tachyon's own play call.
    let upcoming = store::following_n(st.pool(), title, 3)
        .await
        .unwrap_or_default();
    st.hooks.on_play(title, upcoming);
    Ok(Json(PlaybackInfoResponse {
        media_sources,
        play_session_id: Some(play_session_id),
        error_code: None,
    }))
}

/// Make the track in a wanted language the source's default audio (and the only audio stream
/// flagged default), when the file's own default isn't in one.
fn prefer_audio(src: &mut MediaSourceInfo, rows: &[store::StreamRow], wanted: &[String]) {
    let audio = rows.iter().filter(|r| r.kind == "audio");
    let Some(i) = tachyon_api::tachyon_playback::media::preferred_track(
        audio.map(|r| (r.idx, r.language.as_deref(), r.is_default)),
        wanted,
    ) else {
        return;
    };
    src.default_audio_stream_index = Some(i);
    for m in src.media_streams.iter_mut().flatten() {
        if m.stream_type == MediaStreamType::Audio {
            m.is_default = m.index == i;
        }
    }
}

/// The client's own limit (bits/s) lowered to the remote cap (kbps).
fn capped_bps(asked: Option<i32>, cap_kbps: u32) -> i32 {
    let cap_bps = (cap_kbps as i64 * 1000).min(i32::MAX as i64) as i32;
    asked.filter(|a| *a > 0).map_or(cap_bps, |a| a.min(cap_bps))
}

/// The remote bitrate cap (kbps) when the caller is outside the local network and a cap is set.
async fn remote_cap_kbps(
    st: &JfState,
    peer: Option<std::net::IpAddr>,
    headers: &HeaderMap,
) -> Option<u32> {
    let header = |n: &str| headers.get(n).and_then(|v| v.to_str().ok());
    let ip = tachyon_api::remote::client_ip(
        peer,
        header("x-forwarded-for"),
        header("x-real-ip"),
        &st.remote.trusted_proxies,
    )?;
    if tachyon_api::remote::is_lan(&ip) {
        return None;
    }
    let saved: Option<serde_json::Value> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'remote_max_bitrate_kbps'")
            .fetch_optional(st.pool())
            .await
            .ok()
            .flatten();
    let cap = saved
        .and_then(|v| v.as_u64())
        .map(|v| v as u32)
        .unwrap_or(st.remote.remote_max_bitrate_kbps);
    (cap > 0).then_some(cap)
}

/// The client's direct-play abilities, from its Jellyfin device profile.
fn client_profile(
    dp: &DeviceProfile,
    max_bitrate: Option<i32>,
) -> tachyon_api::tachyon_playback::ClientProfile {
    let split = |s: Option<&str>, out: &mut Vec<String>| {
        for c in s
            .unwrap_or("")
            .split(',')
            .map(|c| c.trim().to_ascii_lowercase())
            .filter(|c| !c.is_empty())
        {
            if !out.contains(&c) {
                out.push(c);
            }
        }
    };
    let mut p = tachyon_api::tachyon_playback::ClientProfile::default();
    for d in dp
        .direct_play_profiles
        .iter()
        .filter(|d| format!("{:?}", d.profile_type) == "Video")
    {
        split(Some(&d.container), &mut p.containers);
        split(d.video_codec.as_deref(), &mut p.video_codecs);
        split(d.audio_codec.as_deref(), &mut p.audio_codecs);
    }
    p.max_bitrate_kbps = max_bitrate
        .or(dp.max_streaming_bitrate)
        .filter(|b| *b > 0)
        .map(|b| b as i64 / 1000);
    p.hdr = true;
    p.subtitles = vec![
        "srt".into(),
        "subrip".into(),
        "ass".into(),
        "ssa".into(),
        "vtt".into(),
    ];
    p.hls = true;
    p
}

/// Starts an HLS session when the client's profile can't take the file as it is, and returns
/// the playlist URL. None means direct play (or no transcoder on this server).
async fn transcode_url(
    st: &JfState,
    dto_in: &PlaybackInfoDto,
    p: &Params,
    file: &FileRow,
    rows: &[store::StreamRow],
    sid: &str,
) -> Option<String> {
    use tachyon_api::tachyon_playback::{
        decide, media, profile::norm_container, Method, PlayRequest, Selection, StartRequest,
    };
    let pb = st.hooks.playback()?;
    let dp = dto_in.device_profile.as_ref()?;
    if dto_in.enable_transcoding == Some(false) || dp.direct_play_profiles.is_empty() {
        return None;
    }
    let profile = client_profile(
        dp,
        dto_in
            .max_streaming_bitrate
            .or_else(|| p.get("maxstreamingbitrate").and_then(|v| v.parse().ok())),
    );
    let ext = file.path.rsplit('.').next().unwrap_or("");
    let mut container = file.container.clone();
    let mut duration_ms = file.duration_ms;
    // Not probed yet: probe now (the open index is built first, so this is quick) and keep it.
    let probed: Vec<store::StreamRow>;
    let rows = if rows.is_empty() {
        match pb.probe(&file.source, &file.path).await {
            Ok(r) => {
                let infos: Vec<tachyon_catalog::StreamInfo> =
                    r.streams.iter().map(tachyon_api::probed_to_info).collect();
                let dur = r.duration_ms.or(duration_ms).unwrap_or(0);
                let cat = tachyon_catalog::Catalog::from_pool(st.pool().clone());
                if let Err(e) = cat
                    .record_probe(tachyon_catalog::FileId(file.id), dur, &r.container, &infos)
                    .await
                {
                    tracing::warn!(file = file.id, "storing probe failed: {e}");
                } else {
                    let _ = cat
                        .record_chapters(
                            tachyon_catalog::FileId(file.id),
                            &tachyon_api::chapter_rows(&r),
                        )
                        .await;
                }
                duration_ms = Some(dur).filter(|d| *d > 0).or(duration_ms);
                container = Some(r.container.clone());
                probed = r
                    .streams
                    .iter()
                    .map(|s| store::StreamRow {
                        file_id: file.id,
                        idx: s.index,
                        kind: s.kind.clone(),
                        codec: Some(s.codec.clone()),
                        language: s.language.clone(),
                        channels: s.channels,
                        bitrate: s.bitrate,
                        width: s.width,
                        height: s.height,
                        hdr: s.hdr.clone(),
                        is_default: s.default,
                        pix_fmt: s.pix_fmt.clone(),
                    })
                    .collect();
                &probed[..]
            }
            Err(e) => {
                tracing::warn!(path = %file.path, "probe for jellyfin playback failed: {e}");
                rows
            }
        }
    } else {
        rows
    };
    let mut info = media::MediaInfo {
        container: norm_container(container.as_deref().unwrap_or(ext)),
        duration_ms,
        ..Default::default()
    };
    for s in rows {
        let codec = s.codec.clone().unwrap_or_default();
        match s.kind.as_str() {
            "video" if info.video.is_none() => {
                info.video = Some(media::VideoStream {
                    index: s.idx,
                    codec,
                    width: s.width,
                    height: s.height,
                    bitrate_kbps: s.bitrate.map(|b| b / 1000),
                    hdr: s.hdr.clone(),
                    pix_fmt: s.pix_fmt.clone(),
                })
            }
            "audio" => info.audio.push(media::AudioStream {
                index: s.idx,
                codec,
                language: s.language.clone(),
                title: None,
                channels: s.channels,
                bitrate_kbps: s.bitrate.map(|b| b / 1000),
                default: s.is_default,
            }),
            "subtitle" => info.subs.push(media::SubStream {
                index: s.idx,
                codec,
                language: s.language.clone(),
                title: None,
                default: s.is_default,
                forced: false,
            }),
            _ => {}
        }
    }
    let wanted = tachyon_api::languages::audio_language_names(st.pool())
        .await
        .unwrap_or_default();
    let audio_index = dto_in
        .audio_stream_index
        .or_else(|| p.get("audiostreamindex").and_then(|v| v.parse().ok()))
        .or_else(|| info.preferred_audio(&wanted));
    let subtitle_index = dto_in
        .subtitle_stream_index
        .or_else(|| p.get("subtitlestreamindex").and_then(|v| v.parse().ok()))
        .filter(|i| *i >= 0);
    let sel = Selection {
        audio_index,
        subtitle_index,
        no_video_copy: None,
        force_hls: false,
    };
    // Not probed yet: let the session start probe it; probed and direct-playable: nothing to do.
    if info.video.is_some() && decide(&info, &profile, &sel).method == Method::Direct {
        return None;
    }
    let start_ms = dto_in
        .start_time_ticks
        .or_else(|| p.get("starttimeticks").and_then(|v| v.parse().ok()))
        .map(|t| t / 10_000)
        .unwrap_or(0);
    let request = PlayRequest {
        profile: Some(profile),
        audio_index,
        subtitle_index,
        start_ms: Some(start_ms),
        file_id: None,
        force_hls: false,
        ..Default::default()
    };
    match pb
        .start(StartRequest {
            id: sid.to_owned(),
            source: file.source.clone(),
            path: file.path.clone(),
            media: info,
            request,
            start_ms,
            loudness_lufs: None,
        })
        .await
    {
        Ok(started) if started.decision.method != Method::Direct => {
            Some(format!("/api/v1/hls/{sid}/master.m3u8"))
        }
        Ok(_) => None,
        Err(e) => {
            tracing::warn!(path = %file.path, "jellyfin transcode session: {e}");
            None
        }
    }
}

/// Index of the file a `mediaSourceId` names: the item's own id means the best file, a file GUID that file.
fn select_index(files: &[FileRow], title: i64, wanted: &str) -> Option<usize> {
    match ids::parse(wanted.parse().ok()?)? {
        (IdKind::Title, t) if t as i64 == title => Some(0),
        (IdKind::File, f) => files.iter().position(|x| x.id == f as i64),
        _ => None,
    }
}

// ---- streaming ------------------------------------------------------------------------------

/// Percent-encoding for one URL segment of the in-process `/stream` request.
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');
const PATH: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~')
    .remove(b'/');

/// Headers that decide what bytes come back and must reach the stream handler unchanged.
const FORWARDED: [HeaderName; 4] = [
    header::RANGE,
    header::IF_RANGE,
    header::IF_NONE_MATCH,
    header::IF_MODIFIED_SINCE,
];

async fn proxy(
    st: &JfState,
    a: &Auth,
    method: Method,
    headers: &HeaderMap,
    f: &FileRow,
) -> JfResult<Response> {
    let Some(router) = &st.stream else {
        // No in-process stream service: send the client to the token'd URL (Range is then the
        // client's to resend, which works for players that follow redirects with headers).
        let file_token =
            st.tokens
                .issue_file_for(&a.token, &f.source, &f.path, chrono::Utc::now().timestamp());
        return Ok(
            Redirect::temporary(&st.hooks.stream_url(&f.source, &f.path, &file_token))
                .into_response(),
        );
    };
    let uri = format!(
        "/stream/{}/{}",
        utf8_percent_encode(&f.source, SEGMENT),
        utf8_percent_encode(&f.path, PATH)
    );
    let mut req = Request::builder()
        .method(if method == Method::HEAD {
            Method::HEAD
        } else {
            Method::GET
        })
        .uri(uri);
    for h in &FORWARDED {
        if let Some(v) = headers.get(h) {
            req = req.header(h, v);
        }
    }
    let req = req
        .body(Body::empty())
        .map_err(|e| JfError::internal(e.to_string()))?;
    let res = router
        .clone()
        .oneshot(req)
        .await
        .map_err(|e| JfError::internal(format!("stream: {e:?}")))?;
    Ok(res.into_response())
}

async fn stream_item(
    st: &JfState,
    a: &Auth,
    method: Method,
    headers: &HeaderMap,
    id: &str,
    source: Option<&str>,
) -> JfResult<Response> {
    let title = title_of(id)?;
    if store::item_by_id(st.pool(), a.profile, title)
        .await?
        .is_none()
    {
        return Err(JfError::not_found("no such item"));
    }
    let mut files = store::files_for(st.pool(), &[title])
        .await?
        .remove(&title)
        .unwrap_or_default();
    store::healthy_first(&mut files, |s| st.hooks.source_down(s));
    let idx = source
        .and_then(|s| select_index(&files, title, s))
        .unwrap_or(0);
    let Some(file) = files.get(idx) else {
        return Err(JfError::not_found("no available file"));
    };
    proxy(st, a, method, headers, file).await
}

/// `/Videos/{id}/stream`, `/Videos/{id}/stream.mkv` (and `/Audio/...`). Always the original file
/// (`static=true`): there is no transcoder, so `master.m3u8` and friends are 404.
pub async fn video_stream(
    State(st): State<JfState>,
    a: Auth,
    method: Method,
    Path((id, file)): Path<(String, String)>,
    p: Params,
    headers: HeaderMap,
) -> JfResult<Response> {
    if file != "stream" && !file.starts_with("stream.") {
        return Err(JfError::not_found("no such route"));
    }
    stream_item(&st, &a, method, &headers, &id, p.get("mediasourceid")).await
}

pub async fn download(
    State(st): State<JfState>,
    a: Auth,
    method: Method,
    Path(id): Path<String>,
    p: Params,
    headers: HeaderMap,
) -> JfResult<Response> {
    stream_item(&st, &a, method, &headers, &id, p.get("mediasourceid")).await
}

// ---- reports --------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Start,
    Progress,
    Stop,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub item: i64,
    pub position_ticks: Option<i64>,
    pub failed: bool,
    pub paused: bool,
}

fn int(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
        .or_else(|| v.as_f64().map(|f| f as i64))
}

/// What a report body (any of the three shapes) says, tolerating missing or odd properties.
pub fn parse_report(body: &Value, q: &Params) -> Option<Report> {
    let item = body["ItemId"]
        .as_str()
        .or_else(|| body["Item"]["Id"].as_str())
        .or_else(|| q.get("itemid"))
        .and_then(ids::parse_title)?;
    Some(Report {
        item,
        position_ticks: int(&body["PositionTicks"]).or_else(|| q.i64("positionticks")),
        failed: body["Failed"].as_bool().unwrap_or(false),
        paused: body["IsPaused"].as_bool().unwrap_or(false),
    })
}

/// Watched once 92% in, or within 3 minutes of the end of anything longer than 30 minutes
/// (the same rule as Tachyon's own progress endpoint).
pub fn finished(position_ms: i64, duration_ms: Option<i64>) -> bool {
    match duration_ms {
        Some(d) if d > 0 => {
            position_ms * 100 >= d * 92 || (d > 30 * 60_000 && d - position_ms <= 3 * 60_000)
        }
        _ => false,
    }
}

/// Jellyfin's resume rules: no resume point in the first 5% or for anything under 5 minutes.
pub fn below_resume_threshold(position_ms: i64, duration_ms: Option<i64>) -> bool {
    match duration_ms {
        Some(d) if d > 0 => d < 300_000 || position_ms * 100 < d * 5,
        _ => position_ms <= 0,
    }
}

pub async fn apply(st: &JfState, profile: i64, r: &Report, phase: Phase) -> JfResult<()> {
    if r.failed {
        return Ok(());
    }
    let Some((kind, duration)) = store::kind_and_duration(st.pool(), r.item).await? else {
        return Ok(());
    };
    if !matches!(kind.as_str(), "movie" | "episode") {
        return Ok(());
    }
    let pos_ms = tachyon_jellyfin_api::ticks_to_ms(r.position_ticks.unwrap_or(0)).max(0);
    let (profile_id, title_id) = (ProfileId(profile), TitleId(r.item));
    let trakt_phase = match phase {
        Phase::Stop => tachyon_api::trakt::Phase::Stop,
        _ if r.paused => tachyon_api::trakt::Phase::Pause,
        _ => tachyon_api::trakt::Phase::Start,
    };
    tachyon_api::trakt::scrobble(st.pool(), profile, r.item, trakt_phase, pos_ms, duration);
    if phase != Phase::Stop && pos_ms == 0 {
        return Ok(());
    }
    let done = finished(pos_ms, duration);
    let already_played = st
        .catalog
        .watch_state(profile_id, title_id)
        .await?
        .is_some_and(|w| w.played);
    if done {
        st.catalog
            .set_watch_state(profile_id, title_id, 0, true)
            .await?;
    } else if !already_played {
        let keep = if phase == Phase::Stop && below_resume_threshold(pos_ms, duration) {
            0
        } else {
            pos_ms
        };
        st.catalog
            .set_watch_state(profile_id, title_id, keep, false)
            .await?;
    }
    Ok(())
}

async fn report(
    st: &JfState,
    a: &Auth,
    body: &Bytes,
    p: &Params,
    phase: Phase,
) -> JfResult<StatusCode> {
    let v = json_value(body);
    if phase == Phase::Stop {
        if let (Some(pb), Some(sid)) = (
            st.hooks.playback(),
            v.get("PlaySessionId").and_then(Value::as_str),
        ) {
            pb.stop(sid).await;
        }
    }
    if let Some(r) = parse_report(&v, p) {
        let profile = profile_for(st, a, p.get("userid")).await?;
        apply(st, profile, &r, phase).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn start(
    State(st): State<JfState>,
    a: Auth,
    p: Params,
    body: Bytes,
) -> JfResult<StatusCode> {
    report(&st, &a, &body, &p, Phase::Start).await
}

pub async fn progress(
    State(st): State<JfState>,
    a: Auth,
    p: Params,
    body: Bytes,
) -> JfResult<StatusCode> {
    report(&st, &a, &body, &p, Phase::Progress).await
}

pub async fn stopped(
    State(st): State<JfState>,
    a: Auth,
    p: Params,
    body: Bytes,
) -> JfResult<StatusCode> {
    report(&st, &a, &body, &p, Phase::Stop).await
}

/// Legacy `/Users/{userId}/PlayingItems/{itemId}`: parameters in the query instead of a body.
fn legacy_params(mut p: Params, uid: String, id: String) -> Params {
    p.0.push(("userid".into(), uid));
    p.0.push(("itemid".into(), id));
    p
}

pub async fn start_legacy(
    State(st): State<JfState>,
    a: Auth,
    Path((uid, id)): Path<(String, String)>,
    p: Params,
    body: Bytes,
) -> JfResult<StatusCode> {
    report(&st, &a, &body, &legacy_params(p, uid, id), Phase::Start).await
}

pub async fn progress_legacy(
    State(st): State<JfState>,
    a: Auth,
    Path((uid, id)): Path<(String, String)>,
    p: Params,
    body: Bytes,
) -> JfResult<StatusCode> {
    report(&st, &a, &body, &legacy_params(p, uid, id), Phase::Progress).await
}

pub async fn stopped_legacy(
    State(st): State<JfState>,
    a: Auth,
    Path((uid, id)): Path<(String, String)>,
    p: Params,
    body: Bytes,
) -> JfResult<StatusCode> {
    report(&st, &a, &body, &legacy_params(p, uid, id), Phase::Stop).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn watched_threshold_matches_the_v1_api() {
        assert!(!finished(10_000, Some(1_320_000)));
        assert!(finished(1_220_000, Some(1_320_000)));
        assert!(
            finished(7_000_000, Some(7_150_000)),
            "3 min left of a 2h film"
        );
        assert!(!finished(5_000, None));
    }

    #[test]
    fn resume_threshold() {
        assert!(below_resume_threshold(10_000, Some(8_160_000)), "first 5%");
        assert!(!below_resume_threshold(600_000, Some(8_160_000)));
        assert!(
            below_resume_threshold(100_000, Some(240_000)),
            "under 5 minutes never resumes"
        );
    }

    #[test]
    fn report_parsing() {
        let item = ids::title(7).to_string();
        let r = parse_report(
            &json!({"ItemId": item, "PositionTicks": 12_000_000_000i64, "Failed": false}),
            &Params::default(),
        )
        .unwrap();
        assert_eq!(
            r,
            Report {
                item: 7,
                position_ticks: Some(12_000_000_000),
                failed: false,
                paused: false
            }
        );
        // The id may only be inside `Item`, positions may be strings.
        let r = parse_report(
            &json!({"Item": {"Id": item}, "PositionTicks": "5"}),
            &Params::default(),
        )
        .unwrap();
        assert_eq!((r.item, r.position_ticks), (7, Some(5)));
        // Legacy: everything in the query.
        let q = Params::parse(Some(&format!("itemId={item}&positionTicks=99")));
        assert_eq!(
            parse_report(&Value::Null, &q).unwrap().position_ticks,
            Some(99)
        );
        assert!(parse_report(&json!({"ItemId": "garbage"}), &Params::default()).is_none());
        assert!(parse_report(
            &json!({"ItemId": ids::library(1).to_string()}),
            &Params::default()
        )
        .is_none());
    }

    #[test]
    fn remote_cap_lowers_the_client_limit() {
        assert_eq!(capped_bps(None, 4000), 4_000_000);
        assert_eq!(capped_bps(Some(120_000_000), 4000), 4_000_000);
        assert_eq!(capped_bps(Some(2_000_000), 4000), 2_000_000);
        assert_eq!(capped_bps(Some(0), 4000), 4_000_000);
    }

    #[test]
    fn device_profile_maps_to_client_profile() {
        let dp: DeviceProfile = serde_json::from_value(serde_json::json!({
            "MaxStreamingBitrate": 20000000,
            "DirectPlayProfiles": [
                {"Container": "webm", "Type": "Video", "VideoCodec": "vp8,vp9,av1", "AudioCodec": "vorbis,opus"},
                {"Container": "mp4,m4v", "Type": "Video", "VideoCodec": "h264,vp9,av1", "AudioCodec": "aac,mp3,opus,flac"},
                {"Container": "mp3", "Type": "Audio"}
            ],
            "TranscodingProfiles": [], "ContainerProfiles": [], "CodecProfiles": [], "SubtitleProfiles": []
        }))
        .unwrap();
        let p = client_profile(&dp, None);
        assert_eq!(
            p.containers,
            ["webm", "mp4", "m4v"],
            "audio-only profiles are ignored"
        );
        assert!(
            p.video_codecs.contains(&"h264".to_string())
                && !p.video_codecs.contains(&"hevc".to_string())
        );
        assert_eq!(
            p.audio_codecs.iter().filter(|c| *c == "opus").count(),
            1,
            "deduplicated"
        );
        assert_eq!(p.max_bitrate_kbps, Some(20_000));
        assert_eq!(
            client_profile(&dp, Some(8_000_000)).max_bitrate_kbps,
            Some(8_000),
            "the request's cap wins"
        );
    }

    #[test]
    fn media_source_selection() {
        let f = |id| FileRow {
            id,
            title_id: 5,
            path: "a.mkv".into(),
            size: 1,
            container: None,
            duration_ms: None,
            source: "s".into(),
            label: None,
        };
        let files = [f(1), f(2)];
        assert_eq!(select_index(&files, 5, &ids::title(5).to_string()), Some(0));
        assert_eq!(select_index(&files, 5, &ids::file(2).to_string()), Some(1));
        assert_eq!(select_index(&files, 5, &ids::file(9).to_string()), None);
        assert_eq!(select_index(&files, 5, &ids::title(6).to_string()), None);
        assert_eq!(select_index(&files, 5, "nonsense"), None);
    }
}
