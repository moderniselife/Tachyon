//! Home automation feed (Home Assistant, Homebridge, anything that can send an HTTP request):
//! what is playing right now, and a live stream of play, pause, resume and stop.
//!
//! Access is a read-only **automation token** an admin makes in the admin panel. It is not a
//! sign-in token: it opens `/automation/*` and nothing else, so a leaked one can look at what is
//! playing but can't browse the library, change anything or sign in. Only a hash is stored; the
//! token is shown once, when it is made.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{FromRef, FromRequestParts, Path, State};
use axum::http::request::Parts;
use axum::http::StatusCode;
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::routing::{delete, get};
use axum::{Json, Router};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::sync::broadcast;

use crate::admin::AdminAuthed;
use crate::{ApiError, ApiState};

/// Every automation token starts with this, so people (and secret scanners) know what it is.
pub const TOKEN_PREFIX: &str = "tat_";

/// The event names, in the order they are documented.
pub const EVENTS: [&str; 5] = [
    "play.start",
    "play.pause",
    "play.resume",
    "play.stop",
    "play.progress",
];

/// Most live event streams open at once (each holds a connection and a small queue).
const MAX_STREAMS: usize = 16;
/// Events a stream may fall behind by before it is dropped (a slow consumer).
const QUEUE: usize = 64;
/// Least time between two `play.progress` events of one session.
const PROGRESS_EVERY: Duration = Duration::from_secs(15);
/// A session that has not reported for this long has ended (the same as the admin's list).
pub(crate) const SESSION_TIMEOUT: Duration = Duration::from_secs(150);
/// Wrong tokens tried per minute, over all callers, before sign-ins are refused for a while.
const MAX_BAD_TOKENS_PER_MIN: u32 = 60;

/// One thing that happened to a playback session.
#[derive(Debug, Clone)]
pub struct AutoEvent {
    pub seq: u64,
    pub kind: &'static str,
    pub at: DateTime<Utc>,
    pub session: Value,
}

impl AutoEvent {
    pub fn json(&self) -> Value {
        json!({ "event": self.kind, "at": self.at, "session": self.session })
    }
}

/// The event bus and the limits around it; one per server (see `ApiState`).
pub struct Hub {
    tx: broadcast::Sender<Arc<AutoEvent>>,
    streams: AtomicUsize,
    seq: AtomicU64,
    last_progress: Mutex<HashMap<String, Instant>>,
    bad: Mutex<(Instant, u32)>,
}

impl Default for Hub {
    fn default() -> Self {
        Self {
            tx: broadcast::channel(QUEUE).0,
            streams: AtomicUsize::new(0),
            seq: AtomicU64::new(0),
            last_progress: Default::default(),
            bad: Mutex::new((Instant::now(), 0)),
        }
    }
}

impl Hub {
    /// Whether a `play.progress` for this session is due (at most one every 15 seconds).
    pub(crate) fn progress_due(&self, id: &str) -> bool {
        let mut m = self.last_progress.lock().expect("progress lock");
        let now = Instant::now();
        match m.get(id) {
            Some(t) if now.duration_since(*t) < PROGRESS_EVERY => false,
            _ => {
                m.insert(id.to_owned(), now);
                true
            }
        }
    }

    fn forget(&self, id: &str) {
        self.last_progress.lock().expect("progress lock").remove(id);
    }

    fn bad_token(&self) {
        let mut b = self.bad.lock().expect("bad lock");
        if b.0.elapsed() >= Duration::from_secs(60) {
            *b = (Instant::now(), 0);
        }
        b.1 += 1;
    }

    fn locked_out(&self) -> bool {
        let mut b = self.bad.lock().expect("bad lock");
        if b.0.elapsed() >= Duration::from_secs(60) {
            *b = (Instant::now(), 0);
        }
        b.1 >= MAX_BAD_TOKENS_PER_MIN
    }
}

impl ApiState {
    pub(crate) fn automation_progress_due(&self, id: &str) -> bool {
        self.automation.progress_due(id)
    }

    /// Tell everyone listening (event streams, the webhook) what happened to a session.
    /// `reason` is for stops: "stopped" (the app said so), "timeout" or "replaced".
    pub(crate) fn automation_emit(&self, kind: &'static str, mut session: Value, reason: &str) {
        let id = session["id"].as_str().unwrap_or("").to_owned();
        if kind == "play.stop" {
            session["state"] = json!("stopped");
            session["reason"] = json!(reason);
            self.automation.forget(&id);
        }
        let ev = Arc::new(AutoEvent {
            seq: self.automation.seq.fetch_add(1, Ordering::Relaxed) + 1,
            kind,
            at: Utc::now(),
            session,
        });
        // no listeners is fine
        let _ = self.automation.tx.send(ev.clone());
        if kind != "play.progress" {
            let pool = self.catalog.pool().clone();
            tokio::spawn(async move {
                crate::notify::emit_play(&pool, ev.kind, &ev.session).await;
            });
        }
    }

    /// Subscribe to the event bus (tests, and the stream route).
    pub fn automation_subscribe(&self) -> broadcast::Receiver<Arc<AutoEvent>> {
        self.automation.tx.subscribe()
    }

    /// Sessions that have not reported for `idle` have ended: say so once (`play.stop`, reason
    /// "timeout"). They stay known so a late report brings them back. The server calls this
    /// every few seconds with [`SESSION_TIMEOUT`].
    pub async fn expire_sessions(&self, idle: Duration) -> usize {
        let gone: Vec<Value> = {
            let mut s = self.sessions.lock().expect("sessions lock");
            s.iter_mut()
                .filter(|(_, s)| !s.gone && s.last_seen.elapsed() >= idle)
                .map(|(id, s)| {
                    s.gone = true;
                    snapshot(id, s)
                })
                .collect()
        };
        let n = gone.len();
        for g in gone {
            self.automation_emit("play.stop", g, "timeout");
        }
        n
    }

    /// The sessions that are playing or paused now, newest first, in the automation shape.
    pub fn automation_sessions(&self) -> Vec<Value> {
        let s = self.sessions.lock().expect("sessions lock");
        let mut v: Vec<(DateTime<Utc>, Value)> = s
            .iter()
            .filter(|(_, s)| !s.gone && s.last_seen.elapsed() < SESSION_TIMEOUT)
            .map(|(id, s)| (s.meta.started_at, snapshot(id, s)))
            .collect();
        v.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
        v.into_iter().map(|(_, v)| v).collect()
    }
}

/// Checks for ended sessions every 10 seconds, for the life of the server.
pub fn spawn_reaper(state: ApiState) {
    tokio::spawn(async move {
        crate::playsessions::prune(&state).await;
        let mut tick = tokio::time::interval(Duration::from_secs(10));
        loop {
            tick.tick().await;
            state.expire_sessions(SESSION_TIMEOUT).await;
        }
    });
}

/// A session in the shape automations get. Stable: fields are only ever added.
pub(crate) fn snapshot(id: &str, s: &crate::Session) -> Value {
    let m = &s.meta;
    json!({
        "id": id,
        "state": if m.paused { "paused" } else { "playing" },
        "title": m.item_title,
        "displayTitle": m.title_name,
        "kind": m.kind,
        "titleId": s.title.0.to_string(),
        "show": m.show,
        "season": m.season,
        "episode": m.episode,
        "year": m.year,
        "poster": m.poster,
        "user": m.user_name,
        "profile": m.profile_name,
        "client": m.client,
        "positionMs": m.position_ms,
        "durationMs": s.duration_ms,
        "startedAt": m.started_at,
    })
}

/// The overall picture: `state` is "playing" if anything plays, else "paused" if anything is
/// paused, else "idle".
pub fn now_playing_json(sessions: Vec<Value>) -> Value {
    let playing = sessions.iter().any(|s| s["state"] == "playing");
    let paused = sessions.iter().any(|s| s["state"] == "paused");
    json!({
        "playing": playing,
        "state": if playing { "playing" } else if paused { "paused" } else { "idle" },
        "count": sessions.len(),
        "sessions": sessions,
    })
}

// ---- tokens -------------------------------------------------------------------------------

fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// A fresh token: 256 random bits. Its hash is all that is kept.
fn new_token() -> String {
    let bytes: [u8; 32] = rand::random();
    format!("{TOKEN_PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes))
}

/// A caller holding a valid automation token. Take this (and nothing else) in a handler to let
/// automation tokens in; every other extractor refuses them, because they aren't sign-in tokens.
pub struct AutomationAuthed {
    pub token_id: i64,
}

#[axum::async_trait]
impl<S> FromRequestParts<S> for AutomationAuthed
where
    ApiState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        let st = ApiState::from_ref(state);
        // the header only: a token in an address ends up in logs and browser history
        let token = parts
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|h| {
                h.strip_prefix("Bearer ")
                    .or_else(|| h.strip_prefix("bearer "))
            })
            .map(str::trim)
            .filter(|t| t.starts_with(TOKEN_PREFIX))
            .ok_or_else(|| ApiError::unauthorized("an automation token is needed"))?;
        if st.automation.locked_out() {
            return Err(ApiError::too_many_requests(
                "too many wrong tokens: try again in a minute",
                60,
            ));
        }
        let id: Option<i64> = sqlx::query_scalar(
            "UPDATE automation_tokens SET last_used_at = now() \
             WHERE token_hash = $1 \
               AND (last_used_at IS NULL OR last_used_at < now() - interval '1 minute') \
             RETURNING id",
        )
        .bind(hash(token))
        .fetch_optional(st.catalog.pool())
        .await?;
        let id = match id {
            Some(id) => id,
            // valid, but used within the last minute (so not touched): look it up
            None => sqlx::query_scalar("SELECT id FROM automation_tokens WHERE token_hash = $1")
                .bind(hash(token))
                .fetch_optional(st.catalog.pool())
                .await?
                .ok_or_else(|| {
                    st.automation.bad_token();
                    ApiError::unauthorized("that automation token is not valid (revoked?)")
                })?,
        };
        Ok(AutomationAuthed { token_id: id })
    }
}

// ---- routes -------------------------------------------------------------------------------

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/automation/now-playing", get(now_playing))
        .route("/automation/events", get(events))
}

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/automation/tokens", get(list_tokens).post(create_token))
        .route("/automation/tokens/:id", delete(revoke_token))
}

async fn now_playing(State(st): State<ApiState>, _a: AutomationAuthed) -> Json<Value> {
    Json(now_playing_json(st.automation_sessions()))
}

/// Keeps the count of open streams right however a stream ends.
struct StreamSlot(Arc<Hub>);

impl Drop for StreamSlot {
    fn drop(&mut self) {
        self.0.streams.fetch_sub(1, Ordering::SeqCst);
    }
}

struct StreamState {
    rx: broadcast::Receiver<Arc<AutoEvent>>,
    first: Option<Value>,
    token_id: i64,
    state: ApiState,
    check: tokio::time::Interval,
    _slot: StreamSlot,
}

/// Server-sent events: first a `snapshot` (the same as now-playing), then `play.*` as they
/// happen. A comment line every 15 seconds keeps the connection open. A stream that falls too
/// far behind is closed (reconnect, the snapshot catches you up), and so is one whose token was
/// revoked.
async fn events(
    State(st): State<ApiState>,
    a: AutomationAuthed,
) -> Result<Sse<impl futures::Stream<Item = Result<SseEvent, Infallible>>>, ApiError> {
    let open = st.automation.streams.fetch_add(1, Ordering::SeqCst);
    let slot = StreamSlot(st.automation.clone());
    if open >= MAX_STREAMS {
        return Err(ApiError::too_many_requests(
            "too many event streams are open: close one and try again",
            30,
        ));
    }
    // subscribe before the snapshot so nothing between them is missed
    let rx = st.automation_subscribe();
    let first = now_playing_json(st.automation_sessions());
    let init = StreamState {
        rx,
        first: Some(first),
        token_id: a.token_id,
        state: st.clone(),
        check: tokio::time::interval(Duration::from_secs(15)),
        _slot: slot,
    };
    let stream = futures::stream::unfold(init, |mut s| async move {
        if let Some(f) = s.first.take() {
            let e = SseEvent::default().event("snapshot").data(f.to_string());
            return Some((Ok(e), s));
        }
        loop {
            tokio::select! {
                r = s.rx.recv() => match r {
                    Ok(ev) => {
                        let e = SseEvent::default()
                            .event(ev.kind)
                            .id(ev.seq.to_string())
                            .data(ev.json().to_string());
                        return Some((Ok(e), s));
                    }
                    // fell behind, or the bus is gone: end the stream
                    Err(_) => return None,
                },
                _ = s.check.tick() => {
                    let live: Result<Option<i64>, _> = sqlx::query_scalar(
                        "SELECT id FROM automation_tokens WHERE id = $1",
                    )
                    .bind(s.token_id)
                    .fetch_optional(s.state.catalog.pool())
                    .await;
                    if matches!(live, Ok(None)) {
                        return None;
                    }
                }
            }
        }
    });
    Ok(Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("keep-alive"),
    ))
}

async fn list_tokens(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    type Row = (i64, String, String, DateTime<Utc>, Option<DateTime<Utc>>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, name, hint, created_at, last_used_at FROM automation_tokens ORDER BY id",
    )
    .fetch_all(st.catalog.pool())
    .await?;
    Ok(Json(json!({
        "tokens": rows.into_iter().map(|(id, name, hint, created, used)| json!({
            "id": id.to_string(), "name": name, "hint": hint,
            "createdAt": created, "lastUsedAt": used,
        })).collect::<Vec<_>>(),
        "streams": st.automation.streams.load(Ordering::SeqCst),
    })))
}

async fn create_token(
    State(st): State<ApiState>,
    a: AdminAuthed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let name = b
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if name.is_empty() || name.chars().count() > 60 {
        return Err(ApiError::bad_request(
            "give the token a name of up to 60 letters, like \"Home Assistant\"",
        ));
    }
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM automation_tokens")
        .fetch_one(st.catalog.pool())
        .await?;
    if n >= 50 {
        return Err(ApiError::conflict(
            "there are 50 automation tokens already: revoke one you don't use",
        ));
    }
    let token = new_token();
    let hint: String = token.chars().skip(token.chars().count() - 4).collect();
    let (id, created): (i64, DateTime<Utc>) = sqlx::query_as(
        "INSERT INTO automation_tokens (name, token_hash, hint, created_by) \
         VALUES ($1, $2, $3, $4) RETURNING id, created_at",
    )
    .bind(name)
    .bind(hash(&token))
    .bind(&hint)
    .bind(a.0.user)
    .fetch_one(st.catalog.pool())
    .await?;
    // the only time the token is shown
    Ok(Json(json!({
        "id": id.to_string(), "name": name, "hint": hint, "createdAt": created,
        "lastUsedAt": null, "token": token,
    })))
}

async fn revoke_token(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::bad_request("bad token id"))?;
    let n = sqlx::query("DELETE FROM automation_tokens WHERE id = $1")
        .bind(id)
        .execute(st.catalog.pool())
        .await?
        .rows_affected();
    if n == 0 {
        return Err(ApiError::not_found("no such token"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_long_prefixed_and_hash_differently() {
        let a = new_token();
        let b = new_token();
        assert!(a.starts_with(TOKEN_PREFIX));
        assert!(a.len() >= 40);
        assert_ne!(a, b);
        assert_ne!(hash(&a), hash(&b));
        assert_eq!(hash(&a).len(), 32);
        assert!(!String::from_utf8_lossy(&hash(&a)).contains(&a));
    }

    #[test]
    fn overall_state_prefers_playing_over_paused() {
        let p = |s: &str| json!({ "state": s });
        assert_eq!(now_playing_json(vec![])["state"], "idle");
        assert_eq!(now_playing_json(vec![])["playing"], false);
        let v = now_playing_json(vec![p("paused"), p("playing")]);
        assert_eq!(
            (v["state"].as_str(), v["count"].as_i64()),
            (Some("playing"), Some(2))
        );
        assert_eq!(now_playing_json(vec![p("paused")])["state"], "paused");
        assert_eq!(now_playing_json(vec![p("paused")])["playing"], false);
    }

    #[test]
    fn progress_is_throttled_per_session() {
        let h = Hub::default();
        assert!(h.progress_due("a"));
        assert!(!h.progress_due("a"));
        assert!(h.progress_due("b"));
        h.forget("a");
        assert!(h.progress_due("a"));
    }

    #[test]
    fn too_many_wrong_tokens_lock_the_door_for_a_while() {
        let h = Hub::default();
        assert!(!h.locked_out());
        for _ in 0..MAX_BAD_TOKENS_PER_MIN {
            h.bad_token();
        }
        assert!(h.locked_out());
    }
}
