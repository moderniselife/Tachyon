//! Requests for titles the library doesn't have, through Seerr (or any Overseerr/Jellyseerr
//! compatible server). An admin sets `{url, apiKey}`; the key is write-only. Users search Seerr's
//! TMDB index, see what's already here, and request; limited (parental) profiles can't request.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::admin::AdminAuthed;
use crate::{ApiError, ApiState, Authed};

const KEY: &str = "requests";
const TMDB_IMG: &str = "https://image.tmdb.org/t/p/w342";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Settings {
    enabled: bool,
    url: String,
    api_key: String,
}

async fn settings(pool: &PgPool) -> Result<Settings, ApiError> {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = $1").bind(KEY).fetch_optional(pool).await?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default())
}

fn public(s: &Settings) -> Value {
    json!({ "enabled": s.enabled, "url": s.url, "hasKey": !s.api_key.is_empty() })
}

fn ready(s: &Settings) -> bool {
    s.enabled && !s.url.is_empty() && !s.api_key.is_empty()
}

/// Calls Seerr. Never puts the key in an error message.
async fn seerr(s: &Settings, method: reqwest::Method, path: &str, query: &[(&str, String)], body: Option<Value>) -> Result<Value, ApiError> {
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(15)).build().map_err(|e| ApiError::internal(&e.to_string()))?;
    let url = format!("{}/api/v1{path}", s.url.trim_end_matches('/'));
    let mut req = client.request(method, &url).header("X-Api-Key", &s.api_key).query(query);
    if let Some(b) = body {
        req = req.header(reqwest::header::CONTENT_TYPE, "application/json").body(b.to_string());
    }
    let res = req.send().await.map_err(|e| ApiError::bad_gateway(&format!("Seerr is unreachable: {}", e.without_url())))?;
    let status = res.status();
    let bytes = res.bytes().await.map_err(|e| ApiError::bad_gateway(&e.without_url().to_string()))?;
    if !status.is_success() {
        let msg = serde_json::from_slice::<Value>(&bytes).ok().and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_owned)).unwrap_or_default();
        return Err(match status.as_u16() {
            401 | 403 => ApiError::bad_gateway("Seerr refused the API key"),
            409 => ApiError::conflict(if msg.is_empty() { "already requested" } else { &msg }),
            _ => ApiError::bad_gateway(&format!("Seerr answered {status}{}", if msg.is_empty() { String::new() } else { format!(": {msg}") })),
        });
    }
    serde_json::from_slice(&bytes).map_err(|_| ApiError::bad_gateway("Seerr sent something that isn't JSON"))
}

/// Seerr's `mediaInfo.status`: 1 unknown, 2 pending, 3 processing, 4 partially available, 5 available.
fn media_status(v: &Value) -> &'static str {
    match v.pointer("/mediaInfo/status").and_then(Value::as_i64) {
        Some(2) => "pending",
        Some(3) => "processing",
        Some(4) => "partial",
        Some(5) => "available",
        _ => "none",
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SearchHit {
    pub media_type: String,
    pub tmdb_id: i64,
    pub title: String,
    pub year: Option<i32>,
    pub overview: Option<String>,
    pub poster: Option<String>,
    /// Seerr's view: `none`, `pending`, `processing`, `partial` or `available`.
    pub status: String,
    /// The Tachyon title, when the library already has it.
    pub title_id: Option<String>,
}

/// Seerr search results (movies and shows only) as hits, before the library check.
pub fn hits_from(results: &Value) -> Vec<SearchHit> {
    let Some(items) = results.get("results").and_then(Value::as_array) else { return Vec::new() };
    items
        .iter()
        .filter_map(|r| {
            let mt = r.get("mediaType").and_then(Value::as_str)?;
            if mt != "movie" && mt != "tv" {
                return None;
            }
            let title = r.get("title").or_else(|| r.get("name")).and_then(Value::as_str)?.to_string();
            let date = r.get("releaseDate").or_else(|| r.get("firstAirDate")).and_then(Value::as_str).unwrap_or("");
            Some(SearchHit {
                media_type: mt.into(),
                tmdb_id: r.get("id").and_then(Value::as_i64)?,
                title,
                year: date.get(..4).and_then(|y| y.parse().ok()),
                overview: r.get("overview").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned),
                poster: r.get("posterPath").and_then(Value::as_str).map(|p| format!("{TMDB_IMG}{p}")),
                status: media_status(r).into(),
                title_id: None,
            })
        })
        .collect()
}

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/requests/status", get(status))
        .route("/requests/search", get(search))
        .route("/requests", get(list).post(create))
        .route("/requests/:id", axum::routing::delete(cancel))
}

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new().route("/requests/config", get(admin_config).put(admin_put_config)).route("/requests/test", post(admin_test))
}

async fn may_request(state: &ApiState, a: &Authed) -> Result<Settings, ApiError> {
    let s = settings(state.catalog.pool()).await?;
    if !ready(&s) {
        return Err(ApiError::not_found("requests are not set up on this server"));
    }
    if state.qa(a).await?.max_age.is_some() {
        return Err(ApiError::forbidden("this profile can't request titles"));
    }
    Ok(s)
}

async fn status(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    let s = settings(state.catalog.pool()).await?;
    let limited = state.qa(&a).await?.max_age.is_some();
    Ok(Json(json!({ "enabled": ready(&s), "canRequest": ready(&s) && !limited })))
}

#[derive(Deserialize)]
struct SearchQ {
    q: String,
    page: Option<u32>,
}

async fn search(State(state): State<ApiState>, a: Authed, Query(q): Query<SearchQ>) -> Result<Json<Value>, ApiError> {
    let s = may_request(&state, &a).await?;
    let term = q.q.trim();
    if term.is_empty() {
        return Ok(Json(json!({ "items": [] })));
    }
    // Seerr wants the query percent-encoded beyond what URL builders do (it rejects raw `'`, `!` …).
    let encoded = percent_encoding::utf8_percent_encode(term, percent_encoding::NON_ALPHANUMERIC).to_string();
    let res = seerr(&s, reqwest::Method::GET, &format!("/search?query={encoded}&page={}", q.page.unwrap_or(1).clamp(1, 20)), &[], None).await?;
    let mut hits = hits_from(&res);
    let ids: Vec<i64> = hits.iter().map(|h| h.tmdb_id).collect();
    let rows: Vec<(i64, String, i64)> = sqlx::query_as(
        "SELECT t.tmdb_id, t.kind, t.id FROM titles t WHERE t.tmdb_id = ANY($1) AND t.kind IN ('movie', 'show') AND t.playable",
    )
    .bind(&ids)
    .fetch_all(state.catalog.pool())
    .await?;
    let q = state.qa(&a).await?;
    let visible: std::collections::HashSet<i64> = q.visible(rows.iter().map(|r| r.2).collect()).await?.into_iter().collect();
    for h in &mut hits {
        let kind = if h.media_type == "movie" { "movie" } else { "show" };
        h.title_id = rows.iter().find(|r| r.0 == h.tmdb_id && r.1 == kind && visible.contains(&r.2)).map(|r| r.2.to_string());
    }
    Ok(Json(json!({ "items": hits, "page": res.get("page"), "totalPages": res.get("totalPages") })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewRequest {
    media_type: String,
    tmdb_id: i64,
    /// Season numbers for shows; omitted = every season.
    seasons: Option<Vec<i32>>,
}

async fn create(State(state): State<ApiState>, a: Authed, Json(b): Json<NewRequest>) -> Result<Json<Value>, ApiError> {
    let s = may_request(&state, &a).await?;
    if b.media_type != "movie" && b.media_type != "tv" {
        return Err(ApiError::bad_request("mediaType must be movie or tv"));
    }
    if b.seasons.as_ref().is_some_and(|v| v.is_empty() || v.iter().any(|n| *n < 0)) {
        return Err(ApiError::bad_request("seasons must be a non-empty list of season numbers"));
    }
    // Details for the local record (title, year, poster) come from Seerr too.
    let details = seerr(&s, reqwest::Method::GET, &format!("/{}/{}", b.media_type, b.tmdb_id), &[], None).await?;
    let title = details.get("title").or_else(|| details.get("name")).and_then(Value::as_str).unwrap_or("Unknown").to_string();
    let date = details.get("releaseDate").or_else(|| details.get("firstAirDate")).and_then(Value::as_str).unwrap_or("");
    let year: Option<i32> = date.get(..4).and_then(|y| y.parse().ok());
    let poster = details.get("posterPath").and_then(Value::as_str).map(str::to_owned);
    let mut body = json!({ "mediaType": b.media_type, "mediaId": b.tmdb_id });
    if b.media_type == "tv" {
        body["seasons"] = match &b.seasons {
            Some(v) => json!(v),
            None => json!("all"),
        };
    }
    let r = seerr(&s, reqwest::Method::POST, "/request", &[], Some(body)).await?;
    let seerr_id = r.get("id").and_then(Value::as_i64);
    let row: (i64,) = sqlx::query_as(
        "INSERT INTO media_requests (user_id, profile_id, media_type, tmdb_id, title, year, poster_path, seasons, seerr_request_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (media_type, tmdb_id, user_id) DO UPDATE SET seerr_request_id = EXCLUDED.seerr_request_id,
             seasons = EXCLUDED.seasons, status = 'pending', updated_at = now()
         RETURNING id",
    )
    .bind(a.user)
    .bind(a.profile.0)
    .bind(&b.media_type)
    .bind(b.tmdb_id)
    .bind(&title)
    .bind(year)
    .bind(&poster)
    .bind(b.seasons.as_ref().map(|v| json!(v)))
    .bind(seerr_id)
    .fetch_one(state.catalog.pool())
    .await?;
    Ok(Json(json!({ "id": row.0.to_string(), "title": title, "status": "pending" })))
}

#[derive(Deserialize)]
struct ListQ {
    /// `all` (admins only) or mine (default).
    scope: Option<String>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    user_name: String,
    media_type: String,
    tmdb_id: i64,
    title: String,
    year: Option<i32>,
    poster_path: Option<String>,
    seasons: Option<Value>,
    seerr_request_id: Option<i64>,
    status: String,
    created_at: chrono::DateTime<chrono::Utc>,
    title_id: Option<i64>,
}

/// Seerr request status: 1 pending approval, 2 approved, 3 declined, 4 failed, 5 completed;
/// media status 5 means it's available.
fn request_status(v: &Value) -> Option<&'static str> {
    if v.pointer("/media/status").and_then(Value::as_i64) == Some(5) {
        return Some("available");
    }
    Some(match v.get("status").and_then(Value::as_i64)? {
        1 => "pending",
        2 => "approved",
        3 => "declined",
        4 => "failed",
        5 => "available",
        _ => return None,
    })
}

async fn list(State(state): State<ApiState>, a: Authed, Query(q): Query<ListQ>) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let all = q.scope.as_deref() == Some("all");
    if all {
        let perms = crate::admin_queries::permissions_of(pool, a.user).await?.unwrap_or_default();
        if !crate::admin::is_admin(&perms) {
            return Err(ApiError::forbidden("admin access required"));
        }
    }
    let mut rows: Vec<Row> = sqlx::query_as(
        "SELECT r.id, u.name AS user_name, r.media_type, r.tmdb_id, r.title, r.year, r.poster_path, r.seasons, r.seerr_request_id, r.status, r.created_at,
                (SELECT t.id FROM titles t WHERE t.tmdb_id = r.tmdb_id AND t.kind = CASE r.media_type WHEN 'movie' THEN 'movie' ELSE 'show' END AND t.playable LIMIT 1) AS title_id
         FROM media_requests r JOIN users u ON u.id = r.user_id
         WHERE ($1 OR r.user_id = $2) ORDER BY r.created_at DESC LIMIT 200",
    )
    .bind(all)
    .bind(a.user)
    .fetch_all(pool)
    .await?;
    // Refresh statuses that can still change (best effort; Seerr being down keeps the last ones).
    let s = settings(pool).await?;
    if ready(&s) {
        for r in rows.iter_mut().filter(|r| !matches!(r.status.as_str(), "available" | "declined")) {
            if r.title_id.is_some() {
                r.status = "available".into();
            } else if let Some(id) = r.seerr_request_id {
                if let Ok(v) = seerr(&s, reqwest::Method::GET, &format!("/request/{id}"), &[], None).await {
                    if let Some(st) = request_status(&v) {
                        r.status = st.into();
                    }
                }
            } else {
                continue;
            }
            let _ = sqlx::query("UPDATE media_requests SET status = $2, updated_at = now() WHERE id = $1 AND status <> $2").bind(r.id).bind(&r.status).execute(pool).await;
        }
    }
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "id": r.id.to_string(), "user": r.user_name, "mediaType": r.media_type, "tmdbId": r.tmdb_id, "title": r.title, "year": r.year,
                "poster": r.poster_path.as_ref().map(|p| format!("{TMDB_IMG}{p}")), "seasons": r.seasons, "status": r.status,
                "createdAt": r.created_at, "titleId": r.title_id.map(|t| t.to_string()),
            })
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}

async fn cancel(State(state): State<ApiState>, a: Authed, Path(id): Path<String>) -> Result<axum::http::StatusCode, ApiError> {
    let id: i64 = id.parse().map_err(|_| ApiError::not_found("no such request"))?;
    let pool = state.catalog.pool();
    let row: Option<(i64, Option<i64>, String)> = sqlx::query_as("SELECT user_id, seerr_request_id, status FROM media_requests WHERE id = $1").bind(id).fetch_optional(pool).await?;
    let Some((owner, seerr_id, status)) = row else { return Err(ApiError::not_found("no such request")) };
    let perms = crate::admin_queries::permissions_of(pool, a.user).await?.unwrap_or_default();
    if owner != a.user && !crate::admin::is_admin(&perms) {
        return Err(ApiError::not_found("no such request"));
    }
    // Only a request still waiting for approval is withdrawn in Seerr too.
    if status == "pending" {
        if let Some(sid) = seerr_id {
            let s = settings(pool).await?;
            if ready(&s) {
                let _ = seerr(&s, reqwest::Method::DELETE, &format!("/request/{sid}"), &[], None).await;
            }
        }
    }
    sqlx::query("DELETE FROM media_requests WHERE id = $1").bind(id).execute(pool).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

async fn admin_config(State(state): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    Ok(Json(public(&settings(state.catalog.pool()).await?)))
}

/// `{enabled?, url?, apiKey?}`; an empty `apiKey` clears it, a missing one keeps it.
fn merged(cur: &Settings, b: &Value) -> Result<Settings, ApiError> {
    let mut s = cur.clone();
    if let Some(v) = b.get("enabled") {
        s.enabled = v.as_bool().ok_or_else(|| ApiError::bad_request("enabled must be true or false"))?;
    }
    if let Some(v) = b.get("url") {
        let u = v.as_str().ok_or_else(|| ApiError::bad_request("url must be text"))?.trim().trim_end_matches('/').to_string();
        if !u.is_empty() && !(u.starts_with("http://") || u.starts_with("https://")) {
            return Err(ApiError::bad_request("url must start with http:// or https://"));
        }
        s.url = u;
    }
    if let Some(v) = b.get("apiKey") {
        s.api_key = v.as_str().ok_or_else(|| ApiError::bad_request("apiKey must be text"))?.trim().to_string();
    }
    Ok(s)
}

async fn admin_put_config(State(state): State<ApiState>, _a: AdminAuthed, Json(b): Json<Value>) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let s = merged(&settings(pool).await?, &b)?;
    sqlx::query("INSERT INTO settings (key, value, updated_at) VALUES ($1, $2, now()) ON CONFLICT (key) DO UPDATE SET value = $2, updated_at = now()")
        .bind(KEY)
        .bind(serde_json::to_value(&s).unwrap_or_default())
        .execute(pool)
        .await?;
    Ok(Json(public(&s)))
}

/// Checks `{url?, apiKey?}` (falling back to the saved ones) against Seerr's `/auth/me`.
async fn admin_test(State(state): State<ApiState>, _a: AdminAuthed, Json(b): Json<Value>) -> Result<Json<Value>, ApiError> {
    let s = merged(&settings(state.catalog.pool()).await?, &b)?;
    if s.url.is_empty() || s.api_key.is_empty() {
        return Err(ApiError::bad_request("set the Seerr URL and API key first"));
    }
    match seerr(&s, reqwest::Method::GET, "/status", &[], None).await {
        Ok(v) => {
            // `/status` is public; `/settings/main` proves the key works.
            match seerr(&s, reqwest::Method::GET, "/settings/main", &[], None).await {
                Ok(_) => Ok(Json(json!({ "ok": true, "version": v.get("version") }))),
                Err(e) => Ok(Json(json!({ "ok": false, "error": e.message }))),
            }
        }
        Err(e) => Ok(Json(json!({ "ok": false, "error": e.message }))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hits_keep_movies_and_shows() {
        let v = json!({"results": [
            {"id": 603, "mediaType": "movie", "title": "The Matrix", "releaseDate": "1999-03-30", "posterPath": "/p.jpg", "overview": "Neo.", "mediaInfo": {"status": 5}},
            {"id": 1399, "mediaType": "tv", "name": "Game of Thrones", "firstAirDate": "2011-04-17"},
            {"id": 9, "mediaType": "person", "name": "Someone"}
        ]});
        let h = hits_from(&v);
        assert_eq!(h.len(), 2);
        assert_eq!((h[0].title.as_str(), h[0].year, h[0].status.as_str()), ("The Matrix", Some(1999), "available"));
        assert_eq!(h[0].poster.as_deref(), Some("https://image.tmdb.org/t/p/w342/p.jpg"));
        assert_eq!((h[1].media_type.as_str(), h[1].title.as_str(), h[1].status.as_str()), ("tv", "Game of Thrones", "none"));
    }

    #[test]
    fn statuses() {
        assert_eq!(request_status(&json!({"status": 1})), Some("pending"));
        assert_eq!(request_status(&json!({"status": 2, "media": {"status": 5}})), Some("available"));
        assert_eq!(request_status(&json!({})), None);
    }

    #[test]
    fn config_merge_validates_and_keeps_key() {
        let cur = Settings { enabled: true, url: "http://a".into(), api_key: "k".into() };
        let s = merged(&cur, &json!({"url": "http://seerr:5055/"})).unwrap();
        assert_eq!((s.url.as_str(), s.api_key.as_str()), ("http://seerr:5055", "k"));
        assert!(merged(&cur, &json!({"url": "ftp://x"})).is_err());
        assert_eq!(merged(&cur, &json!({"apiKey": ""})).unwrap().api_key, "");
        assert_eq!(public(&cur)["hasKey"], true);
        assert!(public(&cur).get("apiKey").is_none());
    }
}
