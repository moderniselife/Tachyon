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

pub async fn playback_info(State(st): State<JfState>, a: Auth, Path(id): Path<String>, p: Params, body: Bytes) -> JfResult<Json<PlaybackInfoResponse>> {
    let title = title_of(&id)?;
    let _ = profile_for(&st, &a, p.get("userid")).await?;
    let dto_in: PlaybackInfoDto = lenient_json(&body).unwrap_or_default();
    let kind = store::title_kind(st.pool(), title).await?.ok_or_else(|| JfError::not_found("no such item"))?;
    if !matches!(kind.as_str(), "movie" | "episode") {
        return Err(JfError::not_found("item is not playable"));
    }
    let play_session_id = hex::encode(rand::random::<[u8; 12]>());
    let files = store::files_for(st.pool(), &[title]).await?.remove(&title).unwrap_or_default();
    if files.is_empty() {
        return Ok(Json(PlaybackInfoResponse { media_sources: Vec::new(), play_session_id: Some(play_session_id), error_code: Some(PlaybackErrorCode::NoCompatibleStream) }));
    }
    let wanted = dto_in.media_source_id.or_else(|| p.get("mediasourceid").map(str::to_owned));
    let selected: Vec<(usize, &FileRow)> = match wanted.as_deref().and_then(|w| select_index(&files, title, w)) {
        Some(i) => vec![(i, &files[i])],
        None => files.iter().enumerate().collect(),
    };
    let streams = store::streams_for(st.pool(), &files.iter().map(|f| f.id).collect::<Vec<_>>()).await?;
    let item = ids::title(title);
    let media_sources = selected.iter().map(|(i, f)| dto::media_source(item, f, *i == 0, streams.get(&f.id).map(Vec::as_slice).unwrap_or(&[]), true)).collect();
    // Warm the open index of this file and the next episodes, like Tachyon's own play call.
    let upcoming = store::following_n(st.pool(), title, 3).await.unwrap_or_default();
    st.hooks.on_play(title, upcoming);
    Ok(Json(PlaybackInfoResponse { media_sources, play_session_id: Some(play_session_id), error_code: None }))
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
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');
const PATH: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~').remove(b'/');

/// Headers that decide what bytes come back and must reach the stream handler unchanged.
const FORWARDED: [HeaderName; 4] = [header::RANGE, header::IF_RANGE, header::IF_NONE_MATCH, header::IF_MODIFIED_SINCE];

async fn proxy(st: &JfState, a: &Auth, method: Method, headers: &HeaderMap, f: &FileRow) -> JfResult<Response> {
    let Some(router) = &st.stream else {
        // No in-process stream service: send the client to the token'd URL (Range is then the
        // client's to resend, which works for players that follow redirects with headers).
        return Ok(Redirect::temporary(&st.hooks.stream_url(&f.source, &f.path, &a.token)).into_response());
    };
    let uri = format!("/stream/{}/{}", utf8_percent_encode(&f.source, SEGMENT), utf8_percent_encode(&f.path, PATH));
    let mut req = Request::builder().method(if method == Method::HEAD { Method::HEAD } else { Method::GET }).uri(uri);
    for h in &FORWARDED {
        if let Some(v) = headers.get(h) {
            req = req.header(h, v);
        }
    }
    let req = req.body(Body::empty()).map_err(|e| JfError::internal(e.to_string()))?;
    let res = router.clone().oneshot(req).await.map_err(|e| JfError::internal(format!("stream: {e:?}")))?;
    Ok(res.into_response())
}

async fn stream_item(st: &JfState, a: &Auth, method: Method, headers: &HeaderMap, id: &str, source: Option<&str>) -> JfResult<Response> {
    let title = title_of(id)?;
    let files = store::files_for(st.pool(), &[title]).await?.remove(&title).unwrap_or_default();
    let idx = source.and_then(|s| select_index(&files, title, s)).unwrap_or(0);
    let Some(file) = files.get(idx) else { return Err(JfError::not_found("no available file")) };
    proxy(st, a, method, headers, file).await
}

/// `/Videos/{id}/stream`, `/Videos/{id}/stream.mkv` (and `/Audio/...`). Always the original file
/// (`static=true`): there is no transcoder, so `master.m3u8` and friends are 404.
pub async fn video_stream(State(st): State<JfState>, a: Auth, method: Method, Path((id, file)): Path<(String, String)>, p: Params, headers: HeaderMap) -> JfResult<Response> {
    if file != "stream" && !file.starts_with("stream.") {
        return Err(JfError::not_found("no such route"));
    }
    stream_item(&st, &a, method, &headers, &id, p.get("mediasourceid")).await
}

pub async fn download(State(st): State<JfState>, a: Auth, method: Method, Path(id): Path<String>, p: Params, headers: HeaderMap) -> JfResult<Response> {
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
}

fn int(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).or_else(|| v.as_f64().map(|f| f as i64))
}

/// What a report body (any of the three shapes) says, tolerating missing or odd properties.
pub fn parse_report(body: &Value, q: &Params) -> Option<Report> {
    let item = body["ItemId"]
        .as_str()
        .or_else(|| body["Item"]["Id"].as_str())
        .or_else(|| q.get("itemid"))
        .and_then(ids::parse_title)?;
    Some(Report { item, position_ticks: int(&body["PositionTicks"]).or_else(|| q.i64("positionticks")), failed: body["Failed"].as_bool().unwrap_or(false) })
}

/// Watched once 92% in, or within 3 minutes of the end of anything longer than 30 minutes
/// (the same rule as Tachyon's own progress endpoint).
pub fn finished(position_ms: i64, duration_ms: Option<i64>) -> bool {
    match duration_ms {
        Some(d) if d > 0 => position_ms * 100 >= d * 92 || (d > 30 * 60_000 && d - position_ms <= 3 * 60_000),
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
    let Some((kind, duration)) = store::kind_and_duration(st.pool(), r.item).await? else { return Ok(()) };
    if !matches!(kind.as_str(), "movie" | "episode") {
        return Ok(());
    }
    let pos_ms = tachyon_jellyfin_api::ticks_to_ms(r.position_ticks.unwrap_or(0)).max(0);
    let (profile_id, title_id) = (ProfileId(profile), TitleId(r.item));
    if phase != Phase::Stop && pos_ms == 0 {
        return Ok(());
    }
    let done = finished(pos_ms, duration);
    let already_played = st.catalog.watch_state(profile_id, title_id).await?.is_some_and(|w| w.played);
    if done {
        st.catalog.set_watch_state(profile_id, title_id, 0, true).await?;
    } else if !already_played {
        let keep = if phase == Phase::Stop && below_resume_threshold(pos_ms, duration) { 0 } else { pos_ms };
        st.catalog.set_watch_state(profile_id, title_id, keep, false).await?;
    }
    Ok(())
}

async fn report(st: &JfState, a: &Auth, body: &Bytes, p: &Params, phase: Phase) -> JfResult<StatusCode> {
    let v = json_value(body);
    if let Some(r) = parse_report(&v, p) {
        let profile = profile_for(st, a, p.get("userid")).await?;
        apply(st, profile, &r, phase).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn start(State(st): State<JfState>, a: Auth, p: Params, body: Bytes) -> JfResult<StatusCode> {
    report(&st, &a, &body, &p, Phase::Start).await
}

pub async fn progress(State(st): State<JfState>, a: Auth, p: Params, body: Bytes) -> JfResult<StatusCode> {
    report(&st, &a, &body, &p, Phase::Progress).await
}

pub async fn stopped(State(st): State<JfState>, a: Auth, p: Params, body: Bytes) -> JfResult<StatusCode> {
    report(&st, &a, &body, &p, Phase::Stop).await
}

/// Legacy `/Users/{userId}/PlayingItems/{itemId}`: parameters in the query instead of a body.
fn legacy_params(mut p: Params, uid: String, id: String) -> Params {
    p.0.push(("userid".into(), uid));
    p.0.push(("itemid".into(), id));
    p
}

pub async fn start_legacy(State(st): State<JfState>, a: Auth, Path((uid, id)): Path<(String, String)>, p: Params, body: Bytes) -> JfResult<StatusCode> {
    report(&st, &a, &body, &legacy_params(p, uid, id), Phase::Start).await
}

pub async fn progress_legacy(State(st): State<JfState>, a: Auth, Path((uid, id)): Path<(String, String)>, p: Params, body: Bytes) -> JfResult<StatusCode> {
    report(&st, &a, &body, &legacy_params(p, uid, id), Phase::Progress).await
}

pub async fn stopped_legacy(State(st): State<JfState>, a: Auth, Path((uid, id)): Path<(String, String)>, p: Params, body: Bytes) -> JfResult<StatusCode> {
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
        assert!(finished(7_000_000, Some(7_150_000)), "3 min left of a 2h film");
        assert!(!finished(5_000, None));
    }

    #[test]
    fn resume_threshold() {
        assert!(below_resume_threshold(10_000, Some(8_160_000)), "first 5%");
        assert!(!below_resume_threshold(600_000, Some(8_160_000)));
        assert!(below_resume_threshold(100_000, Some(240_000)), "under 5 minutes never resumes");
    }

    #[test]
    fn report_parsing() {
        let item = ids::title(7).to_string();
        let r = parse_report(&json!({"ItemId": item, "PositionTicks": 12_000_000_000i64, "Failed": false}), &Params::default()).unwrap();
        assert_eq!(r, Report { item: 7, position_ticks: Some(12_000_000_000), failed: false });
        // The id may only be inside `Item`, positions may be strings.
        let r = parse_report(&json!({"Item": {"Id": item}, "PositionTicks": "5"}), &Params::default()).unwrap();
        assert_eq!((r.item, r.position_ticks), (7, Some(5)));
        // Legacy: everything in the query.
        let q = Params::parse(Some(&format!("itemId={item}&positionTicks=99")));
        assert_eq!(parse_report(&Value::Null, &q).unwrap().position_ticks, Some(99));
        assert!(parse_report(&json!({"ItemId": "garbage"}), &Params::default()).is_none());
        assert!(parse_report(&json!({"ItemId": ids::library(1).to_string()}), &Params::default()).is_none());
    }

    #[test]
    fn media_source_selection() {
        let f = |id| FileRow { id, title_id: 5, path: "a.mkv".into(), size: 1, container: None, duration_ms: None, source: "s".into() };
        let files = [f(1), f(2)];
        assert_eq!(select_index(&files, 5, &ids::title(5).to_string()), Some(0));
        assert_eq!(select_index(&files, 5, &ids::file(2).to_string()), Some(1));
        assert_eq!(select_index(&files, 5, &ids::file(9).to_string()), None);
        assert_eq!(select_index(&files, 5, &ids::title(6).to_string()), None);
        assert_eq!(select_index(&files, 5, "nonsense"), None);
    }
}
