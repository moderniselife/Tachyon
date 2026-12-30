//! Ending a stream from the admin panel: Now Playing's "Stop" on one stream and "Stop all
//! streams" for maintenance (`POST /admin/sessions/:id/stop`, `POST /admin/sessions/stop-all`).
//!
//! Stopping ends everything the stream holds: the session, an ffmpeg transcode or remux, the
//! live TV run and the tuner slot it uses, a friend's server slot, a YouTube session. The viewer
//! is told in plain words: the next progress report of a stopped session, and every playlist,
//! segment or subtitle request on it, answers `410` with the code `stream_stopped` and the admin's
//! message (see `docs/api.md`, "Playback errors"). A direct play can't be cut mid-file, because
//! the player reads the file from its source without the server in between; it learns on its
//! next progress report, a few seconds later.
//!
//! Each stop is written to `stream_stops` (who stopped what, for whom, and the message), shown on
//! the Activity page.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::admin::{AdminAuthed, DiagAuthed};
use crate::{automation, trakt, ApiError, ApiState};

/// How long a stopped session is remembered (a paused player can come back after a long time).
const KEEP: Duration = Duration::from_secs(12 * 3600);
/// Most stopped sessions remembered; the oldest go first.
const MOST: usize = 4096;
/// The longest message an admin can send, in characters.
pub const MAX_MESSAGE_CHARS: usize = 300;

/// A message tidied for showing to a viewer: no control characters, trimmed, cut at
/// [`MAX_MESSAGE_CHARS`].
pub fn clean_message(m: &str) -> String {
    let m: String = m
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    m.trim().chars().take(MAX_MESSAGE_CHARS).collect()
}

type Stamped = (Instant, String);

#[derive(Default)]
struct Inner {
    sessions: HashMap<String, Stamped>,
    /// YouTube reports progress by video, not by session: `(profile, video)`.
    videos: HashMap<(i64, String), Stamped>,
}

/// The sessions an admin stopped, with their messages, so a later request on one can be answered
/// with `stream_stopped` instead of "no such session".
#[derive(Default)]
pub(crate) struct Book {
    inner: Mutex<Inner>,
}

fn prune<K: Clone + Eq + std::hash::Hash>(
    m: &mut HashMap<K, Stamped>,
    keep: Duration,
    most: usize,
) {
    m.retain(|_, (at, _)| at.elapsed() < keep);
    while m.len() > most {
        let Some(oldest) = m
            .iter()
            .min_by_key(|(_, (at, _))| *at)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        m.remove(&oldest);
    }
}

impl Book {
    pub fn stop_session(&self, id: &str, message: &str) {
        let mut i = self.inner.lock().expect("stops lock");
        i.sessions
            .insert(id.to_owned(), (Instant::now(), message.to_owned()));
        prune(&mut i.sessions, KEEP, MOST);
    }

    /// The admin's message when `id` was stopped by an admin (blank: no message).
    pub fn stopped(&self, id: &str) -> Option<String> {
        let i = self.inner.lock().expect("stops lock");
        i.sessions
            .get(id)
            .filter(|(at, _)| at.elapsed() < KEEP)
            .map(|(_, m)| m.clone())
    }

    pub fn stop_video(&self, profile: i64, video: &str, message: &str) {
        let mut i = self.inner.lock().expect("stops lock");
        i.videos.insert(
            (profile, video.to_owned()),
            (Instant::now(), message.to_owned()),
        );
        prune(&mut i.videos, KEEP, MOST);
    }

    pub fn stopped_video(&self, profile: i64, video: &str) -> Option<String> {
        let i = self.inner.lock().expect("stops lock");
        i.videos
            .get(&(profile, video.to_owned()))
            .filter(|(at, _)| at.elapsed() < KEEP)
            .map(|(_, m)| m.clone())
    }

    /// The same person starts the video again: it is a new stream, not the stopped one.
    pub fn clear_video(&self, profile: i64, video: &str) {
        self.inner
            .lock()
            .expect("stops lock")
            .videos
            .remove(&(profile, video.to_owned()));
    }
}

/// The session id in a playlist, segment or subtitle path (`/hls/{session}/..`,
/// `/livetv/hls/{session}/..`, `/youtube/hls/{session}/..`, `/subtitles/{session}/..`).
pub(crate) fn session_in_path(path: &str) -> Option<&str> {
    let mut parts = path.split('/');
    while let Some(seg) = parts.next() {
        if seg == "hls" || seg == "subtitles" {
            return parts.next().filter(|s| !s.is_empty());
        }
    }
    None
}

/// Answers `410 stream_stopped` for a playlist, segment or subtitle request on a stopped session,
/// before the route would say "no such session".
pub(crate) async fn refuse_stopped(
    State(book): State<Arc<Book>>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    if let Some(m) = session_in_path(req.uri().path()).and_then(|s| book.stopped(s)) {
        return ApiError::stream_stopped(&m).into_response();
    }
    next.run(req).await
}

/// A live TV or YouTube stream the server started for someone. Title sessions carry this in
/// their own `LiveMeta`; these have no progress reports, so the admin's list needs it.
#[derive(Debug, Clone)]
pub(crate) struct Other {
    pub user: i64,
    pub profile: i64,
    pub user_name: String,
    pub profile_name: String,
    /// The channel's name, or the video's title.
    pub title: String,
    /// The video's id (YouTube), to tell the progress route.
    pub video: Option<String>,
    pub client: String,
    pub ip: Option<String>,
    pub started_at: DateTime<Utc>,
}

/// The user and profile names of a profile, for the list.
pub(crate) async fn names_of(pool: &PgPool, profile: i64) -> (String, String) {
    sqlx::query_as(
        "SELECT u.name, p.name FROM profiles p JOIN users u ON u.id = p.user_id WHERE p.id = $1",
    )
    .bind(profile)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .unwrap_or_default()
}

impl ApiState {
    /// Remember who a live TV or YouTube session belongs to, for "Now Playing".
    pub(crate) fn register_other(&self, session: &str, other: Other) {
        let mut o = self.others.lock().expect("others lock");
        o.retain(|_, v| (Utc::now() - v.started_at).num_hours() < 24);
        o.insert(session.to_owned(), other);
    }

    /// Live TV and YouTube streams running now, as entries of the Now Playing list.
    pub(crate) fn other_streams(&self) -> Vec<(DateTime<Utc>, Value)> {
        let known = self.others.lock().expect("others lock").clone();
        let mut out = vec![];
        if let Some(tv) = &self.livetv {
            for v in tv.viewer_sessions() {
                let o = known.get(&v.session);
                out.push((
                    v.session.clone(),
                    "live",
                    o.cloned(),
                    format!("Live channel {}", v.channel_id),
                    v.method.clone(),
                    v.idle_secs,
                ));
            }
        }
        if let Some(yt) = &self.youtube {
            for s in yt.sessions() {
                let o = known.get(&s.id);
                out.push((
                    s.id.clone(),
                    "youtube",
                    o.cloned(),
                    "YouTube video".to_owned(),
                    "transcode".to_owned(),
                    s.idle_secs.max(0) as u64,
                ));
            }
        }
        out.into_iter()
            .map(|(id, kind, o, fallback, method, idle)| {
                let started = o.as_ref().map(|o| o.started_at).unwrap_or_else(Utc::now);
                let o = o.unwrap_or_else(|| Other {
                    user: 0,
                    profile: 0,
                    user_name: String::new(),
                    profile_name: String::new(),
                    title: fallback,
                    video: None,
                    client: String::new(),
                    ip: None,
                    started_at: started,
                });
                (
                    started,
                    json!({
                        "id": id,
                        "user": o.user_name,
                        "userId": o.user.to_string(),
                        "profile": o.profile_name,
                        "title": o.title,
                        "group": "",
                        "kind": kind,
                        "titleId": "",
                        "state": "playing",
                        "method": method,
                        "positionMs": 0,
                        "durationMs": null,
                        "bitrateKbps": null,
                        "client": o.client,
                        "ip": o.ip,
                        "startedAt": started,
                        "lastSeenSecs": idle,
                        "sourceLabel": "",
                        "failover": null,
                    }),
                )
            })
            .collect()
    }
}

/// What one stopped stream was, for the log and the answer.
struct Ended {
    kind: String,
    title: String,
    user: String,
    profile: String,
    client: String,
}

/// Stops the stream `id` (a title session, a live TV session or a YouTube session) and tells
/// its viewer. `None` when no such stream is running.
async fn stop_one(
    state: &ApiState,
    admin: (i64, &str),
    id: &str,
    message: &str,
    all: bool,
) -> Option<Value> {
    let ended = end_stream(state, id, message).await?;
    tracing::info!(
        session = id,
        by = admin.1,
        kind = %ended.kind,
        "stream stopped by an admin: {}",
        ended.title
    );
    let row = sqlx::query(
        "INSERT INTO stream_stops (admin_id, admin_name, session_id, kind, title_name, user_name, profile_name, client, message, all_streams)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(admin.0)
    .bind(admin.1)
    .bind(id)
    .bind(&ended.kind)
    .bind(&ended.title)
    .bind(&ended.user)
    .bind(&ended.profile)
    .bind(&ended.client)
    .bind(message)
    .bind(all)
    .execute(state.catalog.pool())
    .await;
    if let Err(e) = row {
        tracing::warn!("stream stop log: {e}");
    }
    Some(json!({
        "id": id, "kind": ended.kind, "title": ended.title, "user": ended.user,
    }))
}

/// Ends the stream and everything it holds. `None` when there is no such stream.
async fn end_stream(state: &ApiState, id: &str, message: &str) -> Option<Ended> {
    // a title (film or episode) session
    let session = state.sessions.lock().expect("sessions lock").remove(id);
    if let Some(s) = session {
        state.stops.stop_session(id, message);
        crate::playsessions::forget(state, id).await;
        if !s.gone {
            let mut snap = automation::snapshot(id, &s);
            snap["positionMs"] = json!(s.meta.position_ms.max(0));
            state.automation_emit("play.stop", snap, "stopped by an admin");
        }
        if let Some(pb) = state.hooks.playback() {
            pb.stop(id).await;
        }
        if let Some(f) = &state.friends {
            f.release(id).await;
        }
        crate::admin::session_progress(state, s.meta.history, s.meta.position_ms).await;
        trakt::scrobble(
            state.catalog.pool(),
            s.profile.0,
            s.title.0,
            trakt::Phase::Stop,
            s.meta.position_ms,
            s.duration_ms,
        );
        return Some(Ended {
            kind: s.meta.kind.clone(),
            title: s.meta.title_name.clone(),
            user: s.meta.user_name.clone(),
            profile: s.meta.profile_name.clone(),
            client: s.meta.client.clone(),
        });
    }
    let other = state.others.lock().expect("others lock").remove(id);
    // live TV: the ffmpeg run and the tuner slot go now
    if let Some(tv) = &state.livetv {
        if tv.stop_session_now(id).await {
            state.stops.stop_session(id, message);
            let o = other;
            return Some(Ended {
                kind: "live".into(),
                title: o.as_ref().map_or("Live TV".into(), |o| o.title.clone()),
                user: o.as_ref().map_or(String::new(), |o| o.user_name.clone()),
                profile: o.as_ref().map_or(String::new(), |o| o.profile_name.clone()),
                client: o.as_ref().map_or(String::new(), |o| o.client.clone()),
            });
        }
    }
    if let Some(yt) = &state.youtube {
        if yt.sessions().iter().any(|s| s.id == id) {
            yt.stop(id).await;
            state.stops.stop_session(id, message);
            if let Some((profile, video)) = other
                .as_ref()
                .and_then(|o| o.video.clone().map(|v| (o.profile, v)))
            {
                state.stops.stop_video(profile, &video, message);
            }
            let o = other;
            return Some(Ended {
                kind: "youtube".into(),
                title: o
                    .as_ref()
                    .map_or("YouTube video".into(), |o| o.title.clone()),
                user: o.as_ref().map_or(String::new(), |o| o.user_name.clone()),
                profile: o.as_ref().map_or(String::new(), |o| o.profile_name.clone()),
                client: o.as_ref().map_or(String::new(), |o| o.client.clone()),
            });
        }
    }
    None
}

async fn admin_name(pool: &PgPool, user: i64) -> String {
    sqlx::query_scalar("SELECT name FROM users WHERE id = $1")
        .bind(user)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct StopBody {
    /// Shown to the viewer; blank shows the standard wording.
    message: String,
}

fn body_of(body: &[u8]) -> Result<StopBody, ApiError> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(StopBody::default());
    }
    serde_json::from_slice(body)
        .map_err(|e| ApiError::bad_request(&format!("bad stop request: {e}")))
}

/// `POST /admin/sessions/:id/stop` `{message?}`: ends one stream.
async fn stop_stream(
    State(state): State<ApiState>,
    a: AdminAuthed,
    Path(id): Path<String>,
    body: bytes::Bytes,
) -> Result<Json<Value>, ApiError> {
    let message = clean_message(&body_of(&body)?.message);
    let name = admin_name(state.catalog.pool(), a.0.user).await;
    match stop_one(&state, (a.0.user, &name), &id, &message, false).await {
        Some(v) => Ok(Json(json!({ "stopped": 1, "streams": [v] }))),
        None => Err(ApiError::not_found("that stream has already ended")),
    }
}

/// `POST /admin/sessions/stop-all` `{message?}`: ends every stream running now, for maintenance.
async fn stop_all(
    State(state): State<ApiState>,
    a: AdminAuthed,
    body: bytes::Bytes,
) -> Result<Json<Value>, ApiError> {
    let message = clean_message(&body_of(&body)?.message);
    let name = admin_name(state.catalog.pool(), a.0.user).await;
    let ids: Vec<String> = state
        .live_sessions()
        .iter()
        .filter_map(|s| s["id"].as_str().map(str::to_owned))
        .collect();
    let mut stopped = vec![];
    for id in ids {
        if let Some(v) = stop_one(&state, (a.0.user, &name), &id, &message, true).await {
            stopped.push(v);
        }
    }
    Ok(Json(
        json!({ "stopped": stopped.len(), "streams": stopped }),
    ))
}

#[derive(Deserialize)]
struct StopsQuery {
    limit: Option<i64>,
}

/// `GET /admin/activity/stops`: the latest streams an admin stopped, newest first.
async fn stops(
    State(state): State<ApiState>,
    _d: DiagAuthed,
    Query(q): Query<StopsQuery>,
) -> Result<Json<Value>, ApiError> {
    let rows = recent_stops(state.catalog.pool(), q.limit.unwrap_or(50).clamp(1, 200)).await?;
    Ok(Json(json!({ "items": rows })))
}

type StopRow = (
    i64,
    DateTime<Utc>,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    bool,
);

pub(crate) async fn recent_stops(pool: &PgPool, limit: i64) -> Result<Vec<Value>, ApiError> {
    let rows: Vec<StopRow> = sqlx::query_as(
        "SELECT id, stopped_at, admin_name, kind, title_name, user_name, profile_name, client, message, all_streams
           FROM stream_stops ORDER BY stopped_at DESC, id DESC LIMIT $1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, at, admin, kind, title, user, profile, client, message, all)| {
                json!({
                    "id": id.to_string(), "stoppedAt": at, "admin": admin, "kind": kind, "title": title,
                    "user": user, "profile": profile, "client": client, "message": message, "all": all,
                })
            },
        )
        .collect())
}

/// The admin routes, merged into `/admin`.
pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/sessions/:id/stop", post(stop_stream))
        .route("/sessions/stop-all", post(stop_all))
        .route("/activity/stops", get(stops))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_tidied_for_the_viewer() {
        assert_eq!(
            clean_message("  Back in 10 minutes \n"),
            "Back in 10 minutes"
        );
        assert_eq!(clean_message("a\u{0}b\tc"), "a b c");
        assert_eq!(clean_message("   "), "");
        assert_eq!(
            clean_message(&"x".repeat(1000)).chars().count(),
            MAX_MESSAGE_CHARS
        );
    }

    #[test]
    fn the_session_is_found_in_every_kind_of_path() {
        assert_eq!(session_in_path("/api/v1/hls/abc/master.m3u8"), Some("abc"));
        assert_eq!(session_in_path("/hls/abc/seg_1.m4s"), Some("abc"));
        assert_eq!(session_in_path("/livetv/hls/abc/index.m3u8"), Some("abc"));
        assert_eq!(session_in_path("/youtube/hls/abc/init.mp4"), Some("abc"));
        assert_eq!(session_in_path("/api/v1/subtitles/abc/0.vtt"), Some("abc"));
        assert_eq!(session_in_path("/api/v1/sessions/abc/progress"), None);
        assert_eq!(session_in_path("/api/v1/hls/"), None);
    }

    #[test]
    fn a_stopped_session_is_remembered_with_its_message() {
        let b = Book::default();
        assert_eq!(b.stopped("s1"), None);
        b.stop_session("s1", "Back in 10 minutes");
        b.stop_session("s2", "");
        assert_eq!(b.stopped("s1").as_deref(), Some("Back in 10 minutes"));
        assert_eq!(b.stopped("s2").as_deref(), Some(""), "stopped, no message");
        assert_eq!(b.stopped("s3"), None);
    }

    #[test]
    fn a_youtube_video_stopped_for_one_profile_is_not_stopped_for_another() {
        let b = Book::default();
        b.stop_video(1, "vid", "Maintenance");
        assert_eq!(b.stopped_video(1, "vid").as_deref(), Some("Maintenance"));
        assert_eq!(b.stopped_video(2, "vid"), None);
        b.clear_video(1, "vid");
        assert_eq!(
            b.stopped_video(1, "vid"),
            None,
            "playing it again is a new stream"
        );
    }

    #[test]
    fn the_oldest_stops_are_forgotten_first() {
        let mut m: HashMap<String, Stamped> = HashMap::new();
        for i in 0..5 {
            m.insert(format!("s{i}"), (Instant::now(), String::new()));
            std::thread::sleep(Duration::from_millis(2));
        }
        prune(&mut m, KEEP, 3);
        let mut left: Vec<_> = m.keys().cloned().collect();
        left.sort();
        assert_eq!(left, ["s2", "s3", "s4"]);
    }

    #[test]
    fn the_stopped_error_says_what_the_admin_wrote_or_the_standard_words() {
        let e = ApiError::stream_stopped("Server maintenance, back in 10 minutes");
        assert_eq!(e.status, axum::http::StatusCode::GONE);
        assert_eq!(e.code, "stream_stopped");
        assert_eq!(e.message, "Server maintenance, back in 10 minutes");
        assert_eq!(e.data.unwrap()["custom"], true);
        let e = ApiError::stream_stopped("  ");
        assert_eq!(e.message, crate::error::STREAM_STOPPED_DEFAULT);
        assert_eq!(e.data.unwrap()["custom"], false);
    }
}
