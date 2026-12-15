//! Watch together: a party plays one movie or episode in step for everyone in it.
//!
//! The party keeps where the picture is (`positionMs` at `updatedAt`, playing or paused). Each
//! player sends a beat every couple of seconds (which also joins it) and gets the party back;
//! when someone plays, pauses or seeks, their player sends `control` and the `version` goes up,
//! so the others follow at their next beat. Moving on to the next episode is a `control` with
//! the new `titleId`. A party with nobody seen for six hours is cleared away.
//!
//! A Live TV party plays a channel instead (`channelId`, `kind: "live"`): there's no position to
//! keep, and a `control` with a new `channelId` moves everyone to that channel.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::error::ApiError;
use crate::{ApiState, Authed};

/// Members not heard from in this long are shown as gone.
const AWAY_SECS: i64 = 30;

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/parties", post(create))
        .route("/parties/:code", get(show))
        .route("/parties/:code/beat", post(beat))
        .route("/parties/:code/control", post(control))
        .route("/parties/:code/leave", post(leave))
}

/// Six letters and digits nobody mixes up when reading them out (no 0/O, 1/I/L).
fn new_code() -> String {
    const A: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    (0..6)
        .map(|_| A[rand::random::<usize>() % A.len()] as char)
        .collect()
}

fn norm(code: &str) -> Result<String, ApiError> {
    let c: String = code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_uppercase();
    if c.len() != 6 {
        return Err(ApiError::not_found("no watch party with that code"));
    }
    Ok(c)
}

/// Where the picture is now: the stored position moved on by the time since, when playing.
pub fn position_now(
    position_ms: i64,
    playing: bool,
    rate: f32,
    updated: DateTime<Utc>,
    now: DateTime<Utc>,
) -> i64 {
    if !playing {
        return position_ms;
    }
    let gone = (now - updated).num_milliseconds().max(0) as f64 * f64::from(rate);
    position_ms + gone as i64
}

async fn title_of(
    state: &ApiState,
    a: &Authed,
    id: i64,
) -> Result<(String, String, Option<String>), ApiError> {
    state
        .qa(a)
        .await?
        .check_title(tachyon_catalog::TitleId(id))
        .await?;
    let row: Option<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT t.kind, t.name, s.name FROM titles t
           LEFT JOIN titles p ON p.id = t.parent_id LEFT JOIN titles s ON s.id = p.parent_id
          WHERE t.id = $1",
    )
    .bind(id)
    .fetch_optional(state.catalog.pool())
    .await?;
    let Some(r) = row else {
        return Err(ApiError::not_found("no such title"));
    };
    if r.0 != "movie" && r.0 != "episode" {
        return Err(ApiError::bad_request(
            "a watch party plays a movie or an episode",
        ));
    }
    Ok(r)
}

/// A live channel's name, if there is such a channel.
async fn channel_name(state: &ApiState, id: i64) -> Result<String, ApiError> {
    sqlx::query_scalar("SELECT name FROM tv_channels WHERE id = $1")
        .bind(id)
        .fetch_optional(state.catalog.pool())
        .await?
        .ok_or_else(|| ApiError::not_found("no such channel"))
}

type PartyRow = (
    String,
    i64,
    Option<i64>,
    Option<i64>,
    bool,
    i64,
    f32,
    i64,
    Option<String>,
    DateTime<Utc>,
);

async fn party_json(state: &ApiState, a: &Authed, code: &str) -> Result<Value, ApiError> {
    let pool = state.catalog.pool();
    let row: Option<PartyRow> = sqlx::query_as(
        "SELECT code, host_user, title_id, channel_id, playing, position_ms, rate, version, changed_by, updated_at
           FROM watch_parties WHERE code = $1",
    )
    .bind(code)
    .fetch_optional(pool)
    .await?;
    let Some((code, host, title_id, channel_id, playing, pos, rate, version, changed_by, updated)) =
        row
    else {
        return Err(ApiError::not_found("no watch party with that code"));
    };
    let (name, show) = match (title_id, channel_id) {
        (Some(t), _) => {
            let (_, name, show) = title_of(state, a, t).await?;
            (name, show)
        }
        (None, Some(c)) => (channel_name(state, c).await?, None),
        (None, None) => return Err(ApiError::not_found("no watch party with that code")),
    };
    type M = (i64, i64, String, Option<i64>, bool, DateTime<Utc>);
    let members: Vec<M> = sqlx::query_as(
        "SELECT m.profile_id, m.user_id, p.name, m.position_ms, m.buffering, m.seen_at
           FROM watch_party_members m JOIN profiles p ON p.id = m.profile_id
          WHERE m.code = $1 ORDER BY m.joined_at",
    )
    .bind(&code)
    .fetch_all(pool)
    .await?;
    let now = Utc::now();
    let members: Vec<Value> = members
        .into_iter()
        .filter(|m| (now - m.5).num_seconds() < AWAY_SECS)
        .map(|(pid, uid, n, p, buffering, _)| {
            json!({ "name": n, "host": uid == host, "you": pid == a.profile.0, "positionMs": p, "buffering": buffering })
        })
        .collect();
    Ok(json!({
        "code": code,
        "kind": if channel_id.is_some() { "live" } else { "title" },
        // a string for every party (empty for Live TV), so older apps can still read the party
        "titleId": title_id.map(|t| t.to_string()).unwrap_or_default(),
        "channelId": channel_id.map(|c| c.to_string()),
        "title": name,
        "showTitle": show,
        "playing": playing,
        "positionMs": pos,
        "positionNowMs": position_now(pos, playing, rate, updated, now),
        "rate": rate,
        "version": version,
        "changedBy": changed_by,
        "updatedAt": updated.timestamp_millis(),
        "serverNow": now.timestamp_millis(),
        "host": host == a.user,
        "members": members,
    }))
}

async fn profile_name(pool: &PgPool, a: &Authed) -> Result<String, ApiError> {
    Ok(
        sqlx::query_scalar("SELECT name FROM profiles WHERE id = $1")
            .bind(a.profile.0)
            .fetch_optional(pool)
            .await?
            .unwrap_or_else(|| "Someone".into()),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Create {
    title_id: Option<String>,
    /// A Live TV party: the channel, instead of a title.
    channel_id: Option<String>,
    #[serde(default)]
    position_ms: i64,
    #[serde(default)]
    playing: bool,
}

async fn create(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<Create>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let (title, channel) = match (&b.title_id, &b.channel_id) {
        (Some(t), None) => {
            let id = crate::parse_id(t)?;
            title_of(&state, &a, id.0).await?;
            (Some(id.0), None)
        }
        (None, Some(c)) => {
            let id: i64 = c
                .trim()
                .parse()
                .map_err(|_| ApiError::not_found("no such channel"))?;
            channel_name(&state, id).await?;
            (None, Some(id))
        }
        _ => {
            return Err(ApiError::bad_request(
                "a watch party plays a title (titleId) or a live channel (channelId)",
            ))
        }
    };
    let pool = state.catalog.pool();
    // tidy away parties nobody is in any more
    sqlx::query(
        "DELETE FROM watch_parties w WHERE created_at < now() - interval '6 hours'
            AND NOT EXISTS (SELECT 1 FROM watch_party_members m WHERE m.code = w.code AND m.seen_at > now() - interval '6 hours')",
    )
    .execute(pool)
    .await?;
    // one party at a time per profile
    sqlx::query("DELETE FROM watch_party_members WHERE profile_id = $1")
        .bind(a.profile.0)
        .execute(pool)
        .await?;
    let who = profile_name(pool, &a).await?;
    let mut code = new_code();
    for _ in 0..5 {
        let done = sqlx::query(
            "INSERT INTO watch_parties (code, host_user, title_id, channel_id, playing, position_ms, changed_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT (code) DO NOTHING",
        )
        .bind(&code)
        .bind(a.user)
        .bind(title)
        .bind(channel)
        .bind(b.playing)
        .bind(b.position_ms.max(0))
        .bind(&who)
        .execute(pool)
        .await?
        .rows_affected();
        if done == 1 {
            break;
        }
        code = new_code();
    }
    join(pool, &code, &a, Some(b.position_ms), false).await?;
    Ok((
        StatusCode::CREATED,
        Json(party_json(&state, &a, &code).await?),
    ))
}

async fn join(
    pool: &PgPool,
    code: &str,
    a: &Authed,
    pos: Option<i64>,
    buffering: bool,
) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO watch_party_members (code, profile_id, user_id, position_ms, buffering)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (code, profile_id) DO UPDATE SET position_ms = EXCLUDED.position_ms,
             buffering = EXCLUDED.buffering, seen_at = now()",
    )
    .bind(code)
    .bind(a.profile.0)
    .bind(a.user)
    .bind(pos)
    .bind(buffering)
    .execute(pool)
    .await?;
    Ok(())
}

async fn show(
    State(state): State<ApiState>,
    a: Authed,
    Path(code): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let code = norm(&code)?;
    Ok(Json(party_json(&state, &a, &code).await?))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Beat {
    position_ms: Option<i64>,
    #[serde(default)]
    buffering: bool,
}

async fn beat(
    State(state): State<ApiState>,
    a: Authed,
    Path(code): Path<String>,
    b: Option<Json<Beat>>,
) -> Result<Json<Value>, ApiError> {
    let code = norm(&code)?;
    let b = b.map(|Json(b)| b).unwrap_or_default();
    // the party (and this viewer's right to its title) first, so a wrong code joins nothing
    party_json(&state, &a, &code).await?;
    join(state.catalog.pool(), &code, &a, b.position_ms, b.buffering).await?;
    Ok(Json(party_json(&state, &a, &code).await?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Control {
    #[serde(default = "yes")]
    playing: bool,
    #[serde(default)]
    position_ms: i64,
    title_id: Option<String>,
    /// A Live TV party: the channel everyone moves to.
    channel_id: Option<String>,
    rate: Option<f32>,
}

async fn control(
    State(state): State<ApiState>,
    a: Authed,
    Path(code): Path<String>,
    Json(b): Json<Control>,
) -> Result<Json<Value>, ApiError> {
    let code = norm(&code)?;
    let pool = state.catalog.pool();
    let member: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM watch_party_members WHERE code = $1 AND profile_id = $2)",
    )
    .bind(&code)
    .bind(a.profile.0)
    .fetch_one(pool)
    .await?;
    if !member {
        return Err(ApiError::not_found("join the watch party first"));
    }
    let title = match &b.title_id {
        Some(t) => {
            let id = crate::parse_id(t)?;
            title_of(&state, &a, id.0).await?;
            Some(id.0)
        }
        None => None,
    };
    let channel = match &b.channel_id {
        Some(c) => {
            let live: bool = sqlx::query_scalar(
                "SELECT channel_id IS NOT NULL FROM watch_parties WHERE code = $1",
            )
            .bind(&code)
            .fetch_one(pool)
            .await?;
            if !live {
                return Err(ApiError::bad_request(
                    "this watch party plays a title, not a channel",
                ));
            }
            let id: i64 = c
                .trim()
                .parse()
                .map_err(|_| ApiError::not_found("no such channel"))?;
            channel_name(&state, id).await?;
            Some(id)
        }
        None => None,
    };
    if title.is_some() {
        let live: bool =
            sqlx::query_scalar("SELECT channel_id IS NOT NULL FROM watch_parties WHERE code = $1")
                .bind(&code)
                .fetch_one(pool)
                .await?;
        if live {
            return Err(ApiError::bad_request(
                "this watch party plays a channel, not a title",
            ));
        }
    }
    let rate = b.rate.filter(|r| (0.25..=4.0).contains(r));
    let who = profile_name(pool, &a).await?;
    sqlx::query(
        "UPDATE watch_parties SET playing = $2, position_ms = $3, title_id = COALESCE($4, title_id),
             rate = COALESCE($5, rate), changed_by = $6, channel_id = COALESCE($7, channel_id),
             version = version + 1, updated_at = now()
          WHERE code = $1",
    )
    .bind(&code)
    .bind(b.playing)
    .bind(b.position_ms.max(0))
    .bind(title)
    .bind(rate)
    .bind(&who)
    .bind(channel)
    .execute(pool)
    .await?;
    join(pool, &code, &a, Some(b.position_ms), false).await?;
    Ok(Json(party_json(&state, &a, &code).await?))
}

fn yes() -> bool {
    true
}

async fn leave(
    State(state): State<ApiState>,
    a: Authed,
    Path(code): Path<String>,
) -> Result<StatusCode, ApiError> {
    let code = norm(&code)?;
    let pool = state.catalog.pool();
    sqlx::query("DELETE FROM watch_party_members WHERE code = $1 AND profile_id = $2")
        .bind(&code)
        .bind(a.profile.0)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM watch_parties w WHERE code = $1 AND NOT EXISTS (SELECT 1 FROM watch_party_members m WHERE m.code = w.code)")
        .bind(&code)
        .execute(pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_moves_on_only_while_playing() {
        let t0 = Utc::now();
        let t1 = t0 + chrono::Duration::milliseconds(4000);
        assert_eq!(position_now(10_000, true, 1.0, t0, t1), 14_000);
        assert_eq!(position_now(10_000, false, 1.0, t0, t1), 10_000);
        assert_eq!(position_now(10_000, true, 1.5, t0, t1), 16_000);
    }

    #[test]
    fn codes_are_easy_to_read_out() {
        for _ in 0..50 {
            let c = new_code();
            assert_eq!(c.len(), 6);
            assert!(!c.contains(['0', 'O', '1', 'I', 'L']));
        }
        assert_eq!(norm("abc-23x").unwrap(), "ABC23X");
        assert!(norm("abc").is_err());
    }
}
