//! The admin panel's Indexers page: the tracker sites SchroDrive searches itself, passed through
//! from SchroDrive's `/api/indexers`. Saved passwords never come back from it, only a placeholder.

use axum::extract::{Path, State};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::admin::{AdminAuthed, DiagAuthed};
use crate::torrents::{base, camel, schrodrive};
use crate::{ApiError, ApiState};

/// Trying a slow site takes a sign-in and a few pages. Under the 100 seconds Cloudflare waits.
const TRY_SECS: u64 = 90;

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/indexers", get(list).post(add))
        .route("/indexers/available", get(available))
        .route("/indexers/import", post(import))
        .route("/indexers/:id", put(change).delete(remove))
        .route("/indexers/:id/test", post(test))
}

async fn ask(
    state: &ApiState,
    m: Method,
    path: &str,
    body: Option<Value>,
) -> Result<Value, ApiError> {
    let b = base(state).await?;
    let path = format!("/api/indexers{path}");
    schrodrive(&b, m, &path, body, TRY_SECS, "0.17").await
}

fn id_ok(id: &str) -> Result<&str, ApiError> {
    if !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        Ok(id)
    } else {
        Err(ApiError::not_found("no such indexer"))
    }
}

/// `GET /admin/indexers`: the indexers that were added and how they are doing. `searched` is
/// whether requests use them, `localTorrents` whether private trackers' torrents can be downloaded.
async fn list(State(state): State<ApiState>, _a: DiagAuthed) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let Some(b) = crate::requests::schrodrive_url(pool).await? else {
        return Ok(Json(json!({ "configured": false })));
    };
    let (mine, local, searched) = tokio::join!(
        schrodrive(&b, Method::GET, "/api/indexers", None, 30, "0.17"),
        schrodrive(&b, Method::GET, "/api/local-torrents", None, 10, "0.16"),
        crate::requests::searches_schrodrive(pool),
    );
    let v = camel(mine?);
    Ok(Json(json!({
        "configured": true,
        "searched": searched?,
        "localTorrents": local.is_ok_and(|l| l["enabled"].as_bool() == Some(true)),
        "indexers": v["indexers"],
        "problems": v["problems"],
        "prowlarr": v["prowlarr"],
    })))
}

/// `GET /admin/indexers/available`: every tracker that can be added, and what it needs.
async fn available(
    State(state): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    let v = camel(ask(&state, Method::GET, "/available", None).await?);
    Ok(Json(json!({ "available": v["available"] })))
}

#[derive(Deserialize, Serialize)]
struct Change {
    #[serde(skip_serializing_if = "Option::is_none")]
    definition: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    settings: Option<Map<String, Value>>,
}

/// `POST /admin/indexers` with `{ definition, url?, settings? }`: adds a tracker and tries it. It
/// stays added when that fails, with the reason in `error`.
async fn add(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(c): Json<Change>,
) -> Result<Json<Value>, ApiError> {
    let v = ask(&state, Method::POST, "", Some(json!(c))).await?;
    Ok(Json(camel(v["indexer"].clone())))
}

/// `PUT /admin/indexers/{id}` with `{ url?, enabled?, settings? }`. A changed address or setting is
/// tried straight away.
async fn change(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<String>,
    Json(mut c): Json<Change>,
) -> Result<Json<Value>, ApiError> {
    c.definition = None;
    let path = format!("/{}", id_ok(&id)?);
    let v = ask(&state, Method::PUT, &path, Some(json!(c))).await?;
    Ok(Json(camel(v["indexer"].clone())))
}

async fn remove(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    ask(&state, Method::DELETE, &format!("/{}", id_ok(&id)?), None).await?;
    Ok(Json(json!({ "ok": true })))
}

/// `POST /admin/indexers/{id}/test`: `{ results, error }`.
async fn test(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let path = format!("/{}/test", id_ok(&id)?);
    let v = ask(&state, Method::POST, &path, Some(json!({}))).await?;
    Ok(Json(
        json!({ "results": v["results"], "error": v["error"] }),
    ))
}

/// `POST /admin/indexers/import`: adds what the Prowlarr that SchroDrive uses has.
async fn import(State(state): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let v = ask(&state, Method::POST, "/import", Some(json!({}))).await?;
    Ok(Json(camel(v["import"].clone())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_id_goes_into_the_address() {
        assert!(id_ok("0a1b2c3d4e5f").is_ok());
        for bad in ["", "../local-torrents", "a/b", "a?b", &"a".repeat(41)] {
            assert!(id_ok(bad).is_err(), "{bad}");
        }
    }
}
