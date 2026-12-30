//! Open playback sessions on disk. Sessions live in memory; a row for each lets a player that was
//! already playing when the server restarted carry on reporting. Nothing here fails playback: a
//! database problem is logged and the session carries on in memory.

use std::time::{Duration, Instant};

use sqlx::types::Json;
use tachyon_catalog::{ProfileId, TitleId};

use crate::{admin::LiveMeta, ApiState, Session};

/// How often a playing session's row is brought up to date.
const SAVE_EVERY: Duration = Duration::from_secs(60);

fn warn(e: sqlx::Error) {
    tracing::warn!("play sessions: {e}");
}

/// Writes down a new session, and drops the rows it replaces (the same profile, title, device and
/// address, including ones from before a restart) and rows too old to come back.
pub(crate) async fn created(state: &ApiState, id: &str, s: &Session, file: Option<i64>) {
    let pool = state.catalog.pool();
    let old = sqlx::query(
        "DELETE FROM play_sessions WHERE last_seen_at < now() - interval '12 hours' \
         OR (profile_id = $1 AND title_id = $2 AND meta->>'client' = $3 \
             AND meta->>'ip' IS NOT DISTINCT FROM $4)",
    )
    .bind(s.profile.0)
    .bind(s.title.0)
    .bind(&s.meta.client)
    .bind(s.meta.ip.as_deref())
    .execute(pool)
    .await;
    if let Err(e) = old {
        warn(e);
    }
    let row = sqlx::query(
        "INSERT INTO play_sessions (id, profile_id, title_id, file_id, duration_ms, meta) \
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(id)
    .bind(s.profile.0)
    .bind(s.title.0)
    .bind(file)
    .bind(s.duration_ms)
    .bind(Json(&s.meta))
    .execute(pool)
    .await;
    if let Err(e) = row {
        warn(e);
    }
}

/// Brings a session's row up to date, if it hasn't been for a minute.
pub(crate) async fn touch(state: &ApiState, id: &str) {
    let due = {
        let mut sessions = state.sessions.lock().expect("sessions lock");
        sessions
            .get_mut(id)
            .filter(|s| s.saved.elapsed() >= SAVE_EVERY)
            .map(|s| {
                s.saved = Instant::now();
                (s.meta.clone(), s.furthest_ms)
            })
    };
    let Some((meta, furthest)) = due else {
        return;
    };
    let row = sqlx::query(
        "UPDATE play_sessions SET meta = $2, furthest_ms = $3, last_seen_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(Json(meta))
    .bind(furthest)
    .execute(state.catalog.pool())
    .await;
    if let Err(e) = row {
        warn(e);
    }
}

/// The session has ended.
pub(crate) async fn forget(state: &ApiState, id: &str) {
    let row = sqlx::query("DELETE FROM play_sessions WHERE id = $1")
        .bind(id)
        .execute(state.catalog.pool())
        .await;
    if let Err(e) = row {
        warn(e);
    }
}

/// At startup: sessions nobody has reported for in 12 hours are over.
pub(crate) async fn prune(state: &ApiState) {
    let row =
        sqlx::query("DELETE FROM play_sessions WHERE last_seen_at < now() - interval '12 hours'")
            .execute(state.catalog.pool())
            .await;
    if let Err(e) = row {
        warn(e);
    }
}

type Row = (
    i64,
    i64,
    Option<i64>,
    Json<LiveMeta>,
    i64,
    Option<String>,
    Option<String>,
);

/// Puts a session from before a restart back in memory. Only its own profile can do that; for
/// anyone else it is left where it is and the caller is told it isn't theirs.
pub(crate) async fn restore(state: &ApiState, profile: ProfileId, id: &str) -> Option<ProfileId> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT p.profile_id, p.title_id, p.duration_ms, p.meta, p.furthest_ms, s.name, f.path \
         FROM play_sessions p \
         LEFT JOIN files f ON f.id = p.file_id LEFT JOIN sources s ON s.id = f.source_id \
         WHERE p.id = $1 AND p.last_seen_at >= now() - interval '12 hours'",
    )
    .bind(id)
    .fetch_optional(state.catalog.pool())
    .await
    .map_err(warn)
    .ok()
    .flatten();
    let (owner, title, duration_ms, Json(meta), furthest_ms, source, path) = row?;
    let owner = ProfileId(owner);
    if owner == profile {
        // the server's own jobs keep out of the way of this file again
        if let (Some(source), Some(path)) = (source, path) {
            state.viewers.started(id, source, path);
        }
        state
            .sessions
            .lock()
            .expect("sessions lock")
            .entry(id.to_owned())
            .or_insert(Session {
                profile: owner,
                title: TitleId(title),
                duration_ms,
                last_seen: Instant::now(),
                gone: false,
                meta,
                furthest_ms,
                paused_since: None,
                // write it down again with the first report
                saved: Instant::now()
                    .checked_sub(SAVE_EVERY)
                    .unwrap_or_else(Instant::now),
            });
    }
    Some(owner)
}
