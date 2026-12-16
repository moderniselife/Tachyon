//! Linking a Discord account to a Tachyon account, for a support helper on Discord (a bot with the
//! look-only diagnostics account): in Settings, someone gets a short code and sends it to the
//! helper, which links their Discord id to their account. From then on the helper can look up
//! that person's devices, recent plays and reports itself when they ask for help, instead of
//! asking them. Only the person can start a link (the code), and they can remove it any time.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::admin::DiagAuthed;
use crate::error::ApiError;
use crate::{ApiState, Authed};

/// How long a code works.
const CODE_MINUTES: i64 = 10;
/// What the apps say to do with the code, unless the admin has set `discordLinkHint`.
const DEFAULT_HINT: &str = "Send this code to the Tachyon helper on Discord.";

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/me/discord", get(status).delete(unlink))
        .route("/me/discord/code", post(new_code))
        .route("/discord/link", post(link))
        .route("/discord/accounts/:discord_id", get(account))
}

/// Six letters and digits nobody mixes up when reading them out (no 0/O, 1/I/L).
fn make_code() -> String {
    const A: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    (0..6)
        .map(|_| A[rand::random::<usize>() % A.len()] as char)
        .collect()
}

fn norm(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_uppercase()
}

async fn hint(st: &ApiState) -> String {
    crate::admin::saved_setting(&st.catalog, "discordLinkHint")
        .await
        .and_then(|v| v.as_str().map(str::to_owned))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_HINT.to_owned())
}

/// Whether this account is linked, and what to do to link it.
async fn status(State(st): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    let row: Option<(String, DateTime<Utc>)> =
        sqlx::query_as("SELECT discord_id, linked_at FROM discord_links WHERE user_id = $1")
            .bind(a.user)
            .fetch_optional(st.catalog.pool())
            .await?;
    Ok(Json(json!({
        "linked": row.is_some(),
        "discordId": row.as_ref().map(|r| &r.0),
        "linkedAt": row.as_ref().map(|r| r.1),
        "hint": hint(&st).await,
    })))
}

/// A new code (any earlier one stops working).
async fn new_code(State(st): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    sqlx::query("DELETE FROM discord_link_codes WHERE user_id = $1 OR expires_at < now()")
        .bind(a.user)
        .execute(pool)
        .await?;
    let mut code = make_code();
    for _ in 0..5 {
        let done = sqlx::query(
            "INSERT INTO discord_link_codes (code, user_id, expires_at)
             VALUES ($1, $2, now() + make_interval(mins => $3::int)) ON CONFLICT DO NOTHING",
        )
        .bind(&code)
        .bind(a.user)
        .bind(CODE_MINUTES as i32)
        .execute(pool)
        .await?
        .rows_affected();
        if done == 1 {
            let expires: DateTime<Utc> =
                sqlx::query_scalar("SELECT expires_at FROM discord_link_codes WHERE code = $1")
                    .bind(&code)
                    .fetch_one(pool)
                    .await?;
            return Ok(Json(
                json!({ "code": code, "expiresAt": expires, "hint": hint(&st).await }),
            ));
        }
        code = make_code();
    }
    Err(ApiError::internal("could not make a code: try again"))
}

async fn unlink(State(st): State<ApiState>, a: Authed) -> Result<StatusCode, ApiError> {
    sqlx::query("DELETE FROM discord_links WHERE user_id = $1")
        .bind(a.user)
        .execute(st.catalog.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinkBody {
    code: String,
    discord_id: String,
}

/// The helper redeems a code someone sent it, for the Discord id that sent it.
async fn link(
    State(st): State<ApiState>,
    _d: DiagAuthed,
    Json(b): Json<LinkBody>,
) -> Result<Json<Value>, ApiError> {
    let discord_id = b.discord_id.trim();
    if discord_id.is_empty()
        || discord_id.len() > 32
        || !discord_id.chars().all(|c| c.is_ascii_digit())
    {
        return Err(ApiError::bad_request(
            "discordId must be a Discord user id (digits)",
        ));
    }
    let pool = st.catalog.pool();
    let mut tx = pool.begin().await?;
    let user: Option<i64> = sqlx::query_scalar(
        "DELETE FROM discord_link_codes WHERE code = $1 AND expires_at > now() RETURNING user_id",
    )
    .bind(norm(&b.code))
    .fetch_optional(&mut *tx)
    .await?;
    let user = user.ok_or_else(|| {
        ApiError::not_found("that code doesn't work: it may have run out (codes last ten minutes)")
    })?;
    // one Tachyon account per Discord account and the other way round: a new link replaces old ones
    sqlx::query("DELETE FROM discord_links WHERE discord_id = $1 OR user_id = $2")
        .bind(discord_id)
        .bind(user)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO discord_links (user_id, discord_id) VALUES ($1, $2)")
        .bind(user)
        .bind(discord_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    let name: String = sqlx::query_scalar("SELECT name FROM users WHERE id = $1")
        .bind(user)
        .fetch_one(pool)
        .await?;
    tracing::info!(user, "Discord account linked");
    Ok(Json(json!({ "linked": true, "user": name })))
}

/// Everything the helper needs about a linked person: their account and profiles, what they're
/// playing now and on which app, their latest plays (app, version, how it played), their reports.
async fn account(
    State(st): State<ApiState>,
    _d: DiagAuthed,
    Path(discord_id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let row: Option<(i64, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT u.id, u.name, l.linked_at FROM discord_links l JOIN users u ON u.id = l.user_id WHERE l.discord_id = $1",
    )
    .bind(discord_id.trim())
    .fetch_optional(pool)
    .await?;
    let Some((user, name, linked_at)) = row else {
        return Err(ApiError::not_found(
            "that Discord account isn't linked: they can link it in Settings > Discord",
        ));
    };
    let profiles: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, name FROM profiles WHERE user_id = $1 ORDER BY id")
            .bind(user)
            .fetch_all(pool)
            .await?;
    let issues: Vec<(i64, String, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT i.id, coalesce(t.name, ''), i.status, i.created_at FROM issues i
         LEFT JOIN titles t ON t.id = i.title_id WHERE i.user_id = $1 ORDER BY i.created_at DESC LIMIT 10",
    )
    .bind(user)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    // each profile's watch-history imports (what came through from Netflix and the like)
    let mut with_imports = vec![];
    for (id, n) in &profiles {
        with_imports.push(json!({
            "id": id.to_string(),
            "name": n,
            "historyImports": crate::history_import::imports_of(pool, *id).await?,
        }));
    }
    let now: Vec<Value> = st
        .live_sessions()
        .into_iter()
        .filter(|s| s.get("user").and_then(Value::as_str) == Some(name.as_str()))
        .collect();
    Ok(Json(json!({
        "userId": user.to_string(),
        "user": name,
        "linkedAt": linked_at,
        "profiles": with_imports,
        "playingNow": now,
        "recentPlays": crate::admin::history_of(pool, &name, 15).await?,
        "issues": issues.iter().map(|(id, t, s, at)| json!({ "id": id.to_string(), "title": t, "status": s, "createdAt": at })).collect::<Vec<_>>(),
    })))
}
