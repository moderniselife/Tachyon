//! The sign-in screens' backdrop: a wall of posters from this server's library, shown before
//! anyone signs in. Only posters (no titles), only titles anyone could see (no adult ratings),
//! and only the current handful: an artwork key outside that set is refused, so the public route
//! can't be used to page through the library. An admin can switch it off with the setting
//! `login` = `{"backdrop": false}`.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::response::Response;
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{ApiError, ApiState};

/// How many posters the wall gets.
const COUNT: i64 = 24;
/// How long one set is kept before a new one is picked.
const KEEP: Duration = Duration::from_secs(15 * 60);
/// The widest poster served here.
const MAX_W: u32 = 480;

/// Ratings kept off a screen anyone can see.
const ADULT: &[&str] = &[
    "R", "NC-17", "X", "TV-MA", "18", "18+", "R18", "R18+", "MA15+", "NC16", "16",
];

static SET: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/auth/backdrop", get(list))
        .route("/auth/backdrop/:key", get(image))
}

/// The artwork key in a stored poster address (`/api/v1/art/<key>`).
pub(crate) fn art_key(poster: &str) -> Option<&str> {
    let key = poster.rsplit_once("/art/")?.1;
    let key = key.split(['?', '#']).next()?;
    (!key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric())).then_some(key)
}

async fn enabled(state: &ApiState) -> bool {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'login'")
        .fetch_optional(state.catalog.pool())
        .await
        .ok()
        .flatten();
    v.and_then(|v| v.get("backdrop").and_then(Value::as_bool))
        .unwrap_or(true)
}

/// The current set, picked again every `KEEP`: half the newest arrivals, half at random.
async fn current(state: &ApiState) -> Result<Vec<String>, ApiError> {
    if let Some((at, keys)) = SET.lock().unwrap().as_ref() {
        if at.elapsed() < KEEP {
            return Ok(keys.clone());
        }
    }
    let rows: Vec<String> = sqlx::query_scalar(
        "(SELECT metadata->>'poster' FROM titles
           WHERE parent_id IS NULL AND kind IN ('movie', 'show') AND NOT lang_hidden
             AND metadata->>'poster' LIKE '%/art/%'
             AND NOT (COALESCE(metadata->>'contentRating', '') = ANY($1))
           ORDER BY added_at DESC LIMIT $2)
         UNION
         (SELECT metadata->>'poster' FROM titles
           WHERE parent_id IS NULL AND kind IN ('movie', 'show') AND NOT lang_hidden
             AND metadata->>'poster' LIKE '%/art/%'
             AND NOT (COALESCE(metadata->>'contentRating', '') = ANY($1))
           ORDER BY random() LIMIT $2)",
    )
    .bind(ADULT.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    .bind(COUNT / 2)
    .fetch_all(state.catalog.pool())
    .await?;
    let mut keys: Vec<String> = rows
        .iter()
        .filter_map(|p| art_key(p))
        .map(str::to_string)
        .collect();
    keys.sort();
    keys.dedup();
    // shuffle so new arrivals don't all sit together
    keys.sort_by_key(|k| k.chars().rev().collect::<String>());
    keys.truncate(COUNT as usize);
    *SET.lock().unwrap() = Some((Instant::now(), keys.clone()));
    Ok(keys)
}

/// `GET /auth/backdrop`: `{ "posters": ["/api/v1/auth/backdrop/<key>", ...] }` (empty when off).
async fn list(State(state): State<ApiState>) -> Result<Json<Value>, ApiError> {
    if !enabled(&state).await {
        return Ok(Json(json!({ "posters": [] })));
    }
    let keys = current(&state).await?;
    let posters: Vec<String> = keys
        .iter()
        .map(|k| format!("/api/v1/auth/backdrop/{k}"))
        .collect();
    Ok(Json(json!({ "posters": posters })))
}

#[derive(Deserialize)]
struct ImageQuery {
    w: Option<u32>,
}

/// `GET /auth/backdrop/:key?w=`: one poster of the current set.
async fn image(
    State(state): State<ApiState>,
    Path(key): Path<String>,
    Query(q): Query<ImageQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if !enabled(&state).await || !current(&state).await?.contains(&key) {
        return Err(ApiError::not_found("no such poster"));
    }
    crate::serve_art(
        &state,
        &key,
        Some(q.w.unwrap_or(MAX_W).min(MAX_W)),
        &headers,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_come_from_art_addresses_only() {
        assert_eq!(art_key("/api/v1/art/373e4c40bd"), Some("373e4c40bd"));
        assert_eq!(art_key("/api/v1/art/abc?w=300"), Some("abc"));
        assert_eq!(art_key("https://image.tmdb.org/t/p/w500/x.jpg"), None);
        assert_eq!(art_key("/api/v1/art/../secret"), None);
    }
}
