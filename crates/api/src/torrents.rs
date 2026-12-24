//! The admin panel's Downloads page: SchroDrive's own torrents (what debrid couldn't get, and
//! everything from private trackers), passed through from SchroDrive's `/api/local-torrents`.

use std::time::Duration;

use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::admin::{AdminAuthed, DiagAuthed};
use crate::{ApiError, ApiState};

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route(
            "/torrents",
            get(list)
                .post(add)
                .layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route("/torrents/:hash", delete(remove))
        .route("/torrents/:hash/:action", post(act))
        .route("/torrent-limits", put(limits))
        .route("/torrent-trackers/:host", put(tracker))
        .route("/torrent-vpn", get(vpn).put(set_vpn).delete(drop_vpn))
        .route("/torrent-vpn/check", post(check_vpn))
}

/// SchroDrive's `snake_case` as this API's `camelCase`, all the way down. A choice's `options` are
/// keyed by values that go back to SchroDrive, so those stay as they are.
pub(crate) fn camel(v: Value) -> Value {
    match v {
        Value::Object(o) => Value::Object(
            o.into_iter()
                .map(|(k, v)| {
                    let mut up = false;
                    let k = k.chars().fold(String::new(), |mut s, c| {
                        if c == '_' {
                            up = true;
                        } else if std::mem::take(&mut up) {
                            s.extend(c.to_uppercase());
                        } else {
                            s.push(c);
                        }
                        s
                    });
                    let v = if k == "options" { v } else { camel(v) };
                    (k, v)
                })
                .collect::<Map<_, _>>(),
        ),
        Value::Array(a) => Value::Array(a.into_iter().map(camel).collect()),
        v => v,
    }
}

async fn ask(base: &str, m: Method, path: &str, body: Option<Value>) -> Result<Value, ApiError> {
    let path = format!("/api/local-torrents{path}");
    schrodrive(base, m, &path, body, 20, "0.16").await
}

/// Said when SchroDrive has a key and ours is missing or wrong.
pub(crate) const NEEDS_KEY: &str =
    "SchroDrive needs its API key (its SCHRODRIVE_API_KEY). Enter it under Requests";

static KEYS: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

/// Remembers the API key of the SchroDrive at `url` (from the requests settings).
pub(crate) fn set_key(url: &str, key: Option<String>) {
    let url = url.trim_end_matches('/');
    let mut k = KEYS.lock().unwrap();
    k.retain(|(u, _)| u != url);
    if let Some(key) = key {
        k.push((url.to_owned(), key));
    }
}

/// Signs a question to the SchroDrive at `base`, when it has a key.
pub(crate) fn signed(req: reqwest::RequestBuilder, base: &str) -> reqwest::RequestBuilder {
    let k = KEYS.lock().unwrap();
    match k.iter().find(|(u, _)| u == base.trim_end_matches('/')) {
        Some((_, key)) => req.header("X-Api-Key", key),
        None => req,
    }
}

/// Asks SchroDrive something. `since` is the first version that knows the answer.
pub(crate) async fn schrodrive(
    base: &str,
    m: Method,
    path: &str,
    body: Option<Value>,
    secs: u64,
    since: &str,
) -> Result<Value, ApiError> {
    let mut req = reqwest::Client::builder()
        .timeout(Duration::from_secs(secs))
        .build()
        .map_err(|_| ApiError::outside("Can't reach SchroDrive"))?
        .request(m, format!("{base}{path}"));
    if let Some(b) = body {
        req = req
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(b.to_string());
    }
    let res = signed(req, base).send().await.map_err(|e| {
        ApiError::outside(&if e.is_timeout() {
            "SchroDrive took too long to answer".to_string()
        } else {
            format!("Can't reach SchroDrive: {}", e.without_url())
        })
    })?;
    let st = res.status();
    let v: Value =
        serde_json::from_slice(&res.bytes().await.unwrap_or_default()).unwrap_or_default();
    if st.is_success() && v["ok"].as_bool() == Some(true) {
        return Ok(v);
    }
    let why = v["error"].as_str();
    Err(match (st.as_u16(), why) {
        (401, _) => ApiError::outside(NEEDS_KEY),
        (404, None) => ApiError::outside(&format!(
            "This needs SchroDrive {since} or newer. Update SchroDrive first"
        )),
        (404, Some(w)) => ApiError::not_found(w),
        (400..=499, Some(w)) => ApiError::bad_request(w),
        (_, Some(w)) => ApiError::outside(&format!("SchroDrive: {w}")),
        _ => ApiError::outside(&format!("SchroDrive answered {st}")),
    })
}

pub(crate) async fn base(state: &ApiState) -> Result<String, ApiError> {
    crate::requests::schrodrive_url(state.catalog.pool())
        .await?
        .ok_or_else(|| {
            ApiError::bad_request("Set SchroDrive as the download client under Requests first")
        })
}

fn hash_ok(h: &str) -> Result<&str, ApiError> {
    if h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(h)
    } else {
        Err(ApiError::not_found("no such torrent"))
    }
}

/// `GET /admin/torrents`: `{configured, enabled, status, torrents, trackers}`.
async fn list(State(state): State<ApiState>, _a: DiagAuthed) -> Result<Json<Value>, ApiError> {
    let Some(b) = crate::requests::schrodrive_url(state.catalog.pool()).await? else {
        return Ok(Json(json!({ "configured": false, "enabled": false })));
    };
    let mut v = camel(ask(&b, Method::GET, "", None).await?);
    v["configured"] = json!(true);
    if let Some(o) = v.as_object_mut() {
        o.remove("ok");
    }
    // Where files are on the server's disk is nothing the page shows
    for t in v["torrents"].as_array_mut().into_iter().flatten() {
        if let Some(o) = t.as_object_mut() {
            o.remove("files");
            o.remove("path");
        }
    }
    Ok(Json(v))
}

#[derive(Deserialize)]
struct Add {
    magnet: Option<String>,
    /// A .torrent file, base64.
    torrent: Option<String>,
}

async fn add(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<Add>,
) -> Result<Json<Value>, ApiError> {
    let body = match (b.torrent, b.magnet) {
        (Some(t), _) => json!({ "torrent": t }),
        (None, Some(m)) if m.trim().starts_with("magnet:") => json!({ "magnet": m.trim() }),
        _ => {
            return Err(ApiError::bad_request(
                "Paste a magnet link or choose a .torrent file",
            ))
        }
    };
    let v = ask(&base(&state).await?, Method::POST, "", Some(body)).await?;
    Ok(Json(json!({ "hash": v["hash"] })))
}

/// `POST /admin/torrents/{hash}/pause|resume`.
async fn act(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Path((hash, action)): Path<(String, String)>,
) -> Result<Json<Value>, ApiError> {
    if !matches!(action.as_str(), "pause" | "resume") {
        return Err(ApiError::not_found("unknown action"));
    }
    let path = format!("/{}/{action}", hash_ok(&hash)?);
    ask(&base(&state).await?, Method::POST, &path, Some(json!({}))).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
#[derive(Default)]
struct RemoveQ {
    /// Delete its files too.
    files: bool,
    /// Finish seeding what its private tracker asks for first.
    keep_owing: bool,
}

async fn remove(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Path(hash): Path<String>,
    Query(q): Query<RemoveQ>,
) -> Result<Json<Value>, ApiError> {
    let path = format!(
        "/{}?files={}&keep_owing={}",
        hash_ok(&hash)?,
        q.files,
        q.keep_owing
    );
    let v = ask(&base(&state).await?, Method::DELETE, &path, None).await?;
    Ok(Json(json!({ "removed": v["removed"] })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Limits {
    down_kbps: f64,
    up_kbps: f64,
}

/// `PUT /admin/torrent-limits`: speed limits in kB/s, 0 for none, until SchroDrive restarts.
async fn limits(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(l): Json<Limits>,
) -> Result<Json<Value>, ApiError> {
    if l.down_kbps < 0.0 || l.up_kbps < 0.0 {
        return Err(ApiError::bad_request("Limits can't be negative"));
    }
    let body = json!({ "down_kbps": l.down_kbps, "up_kbps": l.up_kbps });
    ask(&base(&state).await?, Method::PUT, "/limits", Some(body)).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Rules {
    name: String,
    ratio: Option<f64>,
    minutes: Option<f64>,
    #[serde(default)]
    both: bool,
    keep_ratio: Option<f64>,
    site_up: Option<f64>,
    site_down: Option<f64>,
}

/// `PUT /admin/torrent-trackers/{host}`: what a private tracker asks for. SchroDrive keeps to it.
async fn tracker(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Path(host): Path<String>,
    Json(r): Json<Rules>,
) -> Result<Json<Value>, ApiError> {
    if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-:".contains(&b))
        || host.starts_with('.')
    {
        return Err(ApiError::bad_request("That isn't a tracker's host name"));
    }
    let body = json!({
        "name": r.name, "ratio": r.ratio, "minutes": r.minutes, "both": r.both, "keep_ratio": r.keep_ratio,
        "site_up": r.site_up, "site_down": r.site_down,
    });
    ask(
        &base(&state).await?,
        Method::PUT,
        &format!("/trackers/{host}"),
        Some(body),
    )
    .await?;
    Ok(Json(json!({ "ok": true })))
}

/// Connecting can take a minute. Under the 100 seconds Cloudflare waits.
async fn ask_vpn(
    state: &ApiState,
    m: Method,
    path: &str,
    body: Option<Value>,
) -> Result<Value, ApiError> {
    let path = format!("/api/local-torrents/vpn{path}");
    schrodrive(&base(state).await?, m, &path, body, 95, "0.18").await
}

/// `GET /admin/torrent-vpn`: the VPN or proxy torrents go through. Never its keys.
async fn vpn(State(state): State<ApiState>, _a: DiagAuthed) -> Result<Json<Value>, ApiError> {
    let v = camel(ask_vpn(&state, Method::GET, "", None).await?);
    Ok(Json(json!({ "enabled": v["enabled"], "vpn": v["vpn"] })))
}

#[derive(Deserialize, Serialize)]
#[serde(default)]
#[derive(Default)]
struct Vpn {
    /// The text of a WireGuard or OpenVPN file.
    config: String,
    username: String,
    password: String,
    dns: Vec<String>,
    proxy: String,
}

/// `PUT /admin/torrent-vpn`: sets it. Torrents stop, and start again once it is connected.
async fn set_vpn(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<Vpn>,
) -> Result<Json<Value>, ApiError> {
    if b.config.trim().is_empty() && b.proxy.trim().is_empty() {
        return Err(ApiError::bad_request(
            "Choose your VPN's file, or fill in a proxy",
        ));
    }
    let v = ask_vpn(&state, Method::PUT, "", Some(json!(b))).await?;
    Ok(Json(camel(v["vpn"].clone())))
}

/// `DELETE /admin/torrent-vpn`: torrents use the normal connection again.
async fn drop_vpn(State(state): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let v = ask_vpn(&state, Method::DELETE, "", None).await?;
    Ok(Json(camel(v["vpn"].clone())))
}

/// `POST /admin/torrent-vpn/check`: the address torrents are seen with, and the normal one.
async fn check_vpn(
    State(state): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    let v = camel(ask_vpn(&state, Method::POST, "/check", Some(json!({}))).await?);
    Ok(Json(
        json!({ "hidden": v["hidden"], "inside": v["inside"], "outside": v["outside"] }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schrodrives_names_become_ours() {
        assert_eq!(
            camel(json!({ "down_bps": 1, "a": [{ "need_met": true, "site_up_now": null }] })),
            json!({ "downBps": 1, "a": [{ "needMet": true, "siteUpNow": null }] })
        );
        let choice = json!({ "options": { "size_desc": "Size" } });
        assert_eq!(camel(choice.clone()), choice);
    }

    #[test]
    fn only_a_hash_goes_into_the_address() {
        assert!(hash_ok(&"a1".repeat(20)).is_ok());
        assert!(hash_ok("../limits").is_err());
        assert!(hash_ok("").is_err());
    }
}
