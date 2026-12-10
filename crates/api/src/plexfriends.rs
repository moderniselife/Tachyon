//! Streaming from friends' Plex servers: the admin's Plex account link and server list
//! (`/admin/plex/*`), and the proxy that serves a friend's transcode to the player
//! (`/plex-remote/hls/{session}/{file}`; the session id is the credential, like `/hls`).
//!
//! Tokens (the account's and each server's) are write-only: never returned by any route.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use tachyon_plexfriends::{FriendError, FriendTitles, HlsReply, PinState, PlexFriends, Transcode};

use crate::admin::AdminAuthed;
use crate::{ApiError, ApiState};

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/admin/plex", get(overview))
        .route("/admin/plex/token", put(link_token))
        .route("/admin/plex/pin", post(start_pin))
        .route("/admin/plex/pin/:id", get(poll_pin))
        .route("/admin/plex/account", delete(unlink))
        .route("/admin/plex/refresh", post(refresh))
        .route("/admin/plex/options", put(set_options))
        .route("/admin/plex/servers/:machine", put(set_server))
        .route(
            "/admin/plex/servers/:machine/libraries",
            post(refresh_libraries),
        )
        .route(
            "/admin/plex/servers/:machine/libraries/:key",
            put(set_library),
        )
        .route("/admin/plex/servers/:machine/import", post(start_import))
        .route("/plex-remote/hls/:session/:file", get(hls_file))
}

/// Path ids come from the client: no NUL or control characters (the database refuses them).
fn clean(parts: &[&str]) -> Result<(), ApiError> {
    if parts.iter().any(|p| p.chars().any(char::is_control)) {
        return Err(ApiError::bad_request(
            "the id can't contain control characters",
        ));
    }
    Ok(())
}

fn svc(st: &ApiState) -> Result<Arc<PlexFriends>, ApiError> {
    st.friends.clone().ok_or_else(|| {
        ApiError::not_found("streaming from friends' Plex servers is not set up on this server")
    })
}

pub(crate) fn friend_err(e: FriendError) -> ApiError {
    match e {
        FriendError::NotLinked => ApiError::conflict("link a Plex account first"),
        FriendError::UnknownServer => ApiError::not_found("no such friend server or session"),
        FriendError::NotEnabled(_) => ApiError::conflict(&e.to_string()),
        FriendError::Offline(..) | FriendError::Plex(_) => ApiError::bad_gateway(&e.to_string()),
        FriendError::Busy(_) => ApiError::unavailable(&e.to_string()),
        FriendError::Other(m) => ApiError::bad_request(&m),
        FriendError::Db(e) => ApiError::from(e),
    }
}

async fn overview(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let f = svc(&st)?;
    let account = f.account().await.map_err(friend_err)?;
    let options = f.options().await.map_err(friend_err)?;
    let libs = f.libraries(None).await.map_err(friend_err)?;
    let active = f.streams.active();
    let servers = f.servers().await.map_err(friend_err)?;
    let mut out = Vec::new();
    for s in &servers {
        let mine: Vec<Value> = libs
            .iter()
            .filter(|l| l.machine_id == s.machine_id)
            .map(|l| json!({ "sectionKey": l.section_key, "title": l.title, "kind": l.kind, "enabled": l.enabled, "items": l.items, "lastImportAt": l.last_import_at, "lastFullAt": l.last_full_at }))
            .collect();
        out.push(json!({
            "machineId": s.machine_id, "name": s.name, "owner": s.owner_name, "owned": s.owned, "enabled": s.enabled,
            "online": s.online, "latencyMs": s.latency_ms, "checkedAt": s.checked_at, "error": s.error,
            "itemsImported": s.items_imported, "lastImportAt": s.last_import_at, "importError": s.import_error,
            "importing": f.importing(&s.machine_id), "activeStreams": f.streams.count(&s.machine_id),
            "libraries": mine,
        }));
    }
    let activity: Vec<Value> = active
        .iter()
        .map(|a| json!({ "machineId": a.machine_id, "server": servers.iter().find(|s| s.machine_id == a.machine_id).map(|s| s.name.clone()), "seconds": a.started.elapsed().as_secs() }))
        .collect();
    Ok(Json(json!({
        "linked": account.is_some(),
        "username": account.as_ref().map(|a| a.username.clone()),
        "linkedAt": account.as_ref().and_then(|a| a.linked_at),
        "options": { "friendTitles": options.friend_titles, "maxStreams": options.max_streams, "transcode": options.transcode, "fullRescanHours": options.full_rescan_hours },
        "servers": out,
        "activity": activity,
    })))
}

#[derive(Deserialize)]
struct TokenIn {
    token: String,
}

/// `PUT /admin/plex/token`: link with a token the admin already has.
async fn link_token(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<TokenIn>,
) -> Result<Json<Value>, ApiError> {
    let f = svc(&st)?;
    let username = f.link_token(&b.token).await.map_err(|e| match e {
        FriendError::Plex(_) => ApiError::bad_request("plex.tv did not accept that token"),
        e => friend_err(e),
    })?;
    Ok(Json(json!({ "linked": true, "username": username })))
}

/// `POST /admin/plex/pin`: starts the sign-in; the admin opens `authUrl` and approves.
async fn start_pin(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let f = svc(&st)?;
    let (pin, url) = f.start_pin().await.map_err(friend_err)?;
    Ok(Json(
        json!({ "id": pin.id, "code": pin.code, "authUrl": url, "expiresInSeconds": 1800 }),
    ))
}

/// `GET /admin/plex/pin/{id}`: `pending`, `linked` (with the user name) or `expired`.
async fn poll_pin(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let f = svc(&st)?;
    Ok(Json(match f.poll_pin(id).await.map_err(friend_err)? {
        PinState::Pending => json!({ "state": "pending" }),
        PinState::Expired => json!({ "state": "expired" }),
        PinState::Linked(u) => json!({ "state": "linked", "username": u }),
    }))
}

async fn unlink(State(st): State<ApiState>, _a: AdminAuthed) -> Result<StatusCode, ApiError> {
    svc(&st)?.unlink().await.map_err(friend_err)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /admin/plex/refresh`: asks plex.tv for the servers shared with the account again.
async fn refresh(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let n = svc(&st)?.refresh_servers().await.map_err(friend_err)?;
    Ok(Json(json!({ "servers": n })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OptionsIn {
    friend_titles: Option<FriendTitles>,
    max_streams: Option<usize>,
    transcode: Option<Transcode>,
}

async fn set_options(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<OptionsIn>,
) -> Result<Json<Value>, ApiError> {
    let f = svc(&st)?;
    let mut o = f.options().await.map_err(friend_err)?;
    if let Some(v) = b.friend_titles {
        o.friend_titles = v;
    }
    if let Some(n) = b.max_streams {
        if !(1..=20).contains(&n) {
            return Err(ApiError::bad_request("maxStreams must be between 1 and 20"));
        }
        o.max_streams = n;
    }
    if let Some(v) = b.transcode {
        o.transcode = v;
    }
    tachyon_plexfriends::settings::save_options(&st.catalog.pool().clone(), &o)
        .await
        .map_err(|e| ApiError::internal(&e.to_string()))?;
    Ok(Json(
        json!({ "friendTitles": o.friend_titles, "maxStreams": o.max_streams, "transcode": o.transcode }),
    ))
}

#[derive(Deserialize)]
struct EnabledIn {
    enabled: bool,
}

async fn set_server(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(machine): Path<String>,
    Json(b): Json<EnabledIn>,
) -> Result<Json<Value>, ApiError> {
    clean(&[&machine])?;
    let s = svc(&st)?
        .set_enabled(&machine, b.enabled)
        .await
        .map_err(friend_err)?;
    Ok(Json(
        json!({ "machineId": s.machine_id, "enabled": s.enabled, "online": s.online, "error": s.error }),
    ))
}

async fn refresh_libraries(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(machine): Path<String>,
) -> Result<Json<Value>, ApiError> {
    clean(&[&machine])?;
    let n = svc(&st)?
        .sync_libraries(&machine)
        .await
        .map_err(friend_err)?;
    Ok(Json(json!({ "libraries": n })))
}

async fn set_library(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path((machine, key)): Path<(String, String)>,
    Json(b): Json<EnabledIn>,
) -> Result<StatusCode, ApiError> {
    clean(&[&machine, &key])?;
    svc(&st)?
        .set_library_enabled(&machine, &key, b.enabled)
        .await
        .map_err(friend_err)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /admin/plex/servers/{id}/import`: imports the picked libraries in the background.
async fn start_import(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(machine): Path<String>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    clean(&[&machine])?;
    let f = svc(&st)?;
    let s = f.server(&machine).await.map_err(friend_err)?;
    if !s.enabled {
        return Err(friend_err(FriendError::NotEnabled(s.name)));
    }
    if f.importing(&machine) {
        return Err(ApiError::conflict(
            "an import from this server is already running",
        ));
    }
    tokio::spawn(async move {
        match f.import_server(&machine).await {
            Ok(stats) => tracing::info!(server = %s.name, ?stats, "friend server import finished"),
            Err(e) => tracing::warn!(server = %s.name, "friend server import: {e}"),
        }
    });
    Ok((StatusCode::ACCEPTED, Json(json!({ "started": true }))))
}

async fn hls_file(
    State(st): State<ApiState>,
    Path((session, file)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let f = svc(&st)?;
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    match f
        .hls_file(&session, &file, range)
        .await
        .map_err(friend_err)?
    {
        HlsReply::Playlist(body) => Ok((
            [
                (header::CONTENT_TYPE, "application/vnd.apple.mpegurl"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            body,
        )
            .into_response()),
        HlsReply::Passthrough(res) => {
            let mut out = Response::builder()
                .status(StatusCode::from_u16(res.status().as_u16()).unwrap_or(StatusCode::OK));
            for name in [
                header::CONTENT_TYPE,
                header::CONTENT_LENGTH,
                header::CONTENT_RANGE,
                header::ACCEPT_RANGES,
            ] {
                if let Some(v) = res.headers().get(&name) {
                    out = out.header(&name, v);
                }
            }
            out.header(header::CACHE_CONTROL, "private, max-age=3600")
                .body(Body::from_stream(res.bytes_stream()))
                .map_err(|e| ApiError::internal(&e.to_string()))
        }
    }
}
