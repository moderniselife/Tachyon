//! First-run setup, remote access and update notices: the admin routes added for the public
//! release. Everything here is admin-only except `GET /health`, which answers the reachability
//! test. See "Setup", "Remote access" and "Updates" in `docs/api.md`.

use std::net::IpAddr;
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use tachyon_source::SourceConfig;

use crate::admin::{saved_setting, AdminAuthed, ClientInfo};
use crate::admin_queries as aq;
use crate::remote;
use crate::update;
use crate::{ApiError, ApiState};

/// Sources added in the web app live here (a JSON array of source configs); the server adds them
/// to the ones in `tachyon.toml` when it starts.
pub const EXTRA_SOURCES: &str = "extra_sources";
/// Per-source overrides saved in the admin panel: `{ "<source>": { "max_connections": 8, ... } }`.
/// The server applies them over the config file's values at start and, for the request budget and
/// the other cheap ones, again whenever they are saved.
pub const SOURCE_OVERRIDES: &str = "source_overrides";
/// A TMDB key entered in the web app; the server uses it when `tmdb_api_key` is not in the config.
pub const TMDB_KEY: &str = "tmdb_api_key";

pub fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/setup", get(setup_status))
        .route("/setup/tmdb", post(set_tmdb))
        .route("/restart", post(restart))
        .route("/storage", get(storage))
        .route("/storage/move", post(storage_move).delete(storage_cancel))
        .route("/storage/previous", delete(storage_delete_previous))
        .route("/sources/test", post(test_new_source))
        .route("/sources", post(add_source))
        .route("/sources/:name", delete(remove_source))
        .route("/sources/:name/settings", axum::routing::put(edit_source))
        .route("/remote", get(remote_info))
        .route("/remote/nonce", post(remote_nonce))
        .route("/remote/check", post(remote_check))
        .route("/update", get(update_info))
}

/// `GET /health`, public.
pub fn public_router() -> Router<ApiState> {
    Router::new()
        .route("/health", get(health))
        .route("/server/notice", get(notice))
}

/// A restart that's about to happen (`restart-notice.json` beside the server, written by the
/// deploy script just before it restarts the server for an update): players poll this while
/// playing and tell the viewer, who then sees "Tachyon is restarting" and carries on afterwards.
/// `{"restartAt": <unix seconds> | null}`.
async fn notice(State(st): State<ApiState>) -> Json<serde_json::Value> {
    let now = chrono::Utc::now().timestamp();
    let mut restart_at = restart_at(std::path::Path::new("restart-notice.json"), now).await;
    // what the vote decided, for the apps' banner; an urgent fix is announced five minutes ahead
    let update = crate::updatepoll::notice_update(&st).await;
    if restart_at.is_none() {
        restart_at = update
            .as_ref()
            .filter(|u| u.get("state").and_then(serde_json::Value::as_str) == Some("urgent"))
            .and_then(|u| u.get("installAt").and_then(serde_json::Value::as_i64))
            .filter(|at| *at > now - 30);
    }
    Json(serde_json::json!({ "restartAt": restart_at, "update": update }))
}

/// The restart time in `file`, if it's still ahead (or only just passed) and the file is recent.
async fn restart_at(file: &std::path::Path, now: i64) -> Option<i64> {
    let raw = tokio::fs::read(file).await.ok()?;
    let v: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    let at = v.get("restartAt")?.as_i64()?;
    // a notice left behind by a deploy that didn't happen doesn't count for long
    (at > now - 30 && at < now + 600).then_some(at)
}

// ---- per-source tunables ------------------------------------------------------------------

/// The numbers a source can be tuned with. `None` = not set (the built-in behaviour).
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceTuning {
    pub max_connections: Option<usize>,
    pub requests_per_minute: Option<u32>,
    pub start_chunk_seconds: Option<f64>,
    pub slow_ms: Option<u32>,
    pub link_cache_secs: Option<u32>,
}

/// The tunable keys as stored (snake_case), with the camelCase name the API uses.
const TUNABLES: [(&str, &str); 5] = [
    ("max_connections", "maxConnections"),
    ("requests_per_minute", "requestsPerMinute"),
    ("start_chunk_seconds", "startChunkSeconds"),
    ("slow_ms", "slowMs"),
    ("link_cache_secs", "linkCacheSecs"),
];

impl SourceTuning {
    /// Reads a stored object (snake_case keys, as in a source config or an override).
    pub fn from_stored(v: &Value) -> Self {
        let u = |k: &str| v.get(k).and_then(Value::as_u64);
        Self {
            max_connections: u("max_connections").map(|n| n as usize),
            requests_per_minute: u("requests_per_minute").map(|n| n as u32),
            start_chunk_seconds: v.get("start_chunk_seconds").and_then(Value::as_f64),
            slow_ms: u("slow_ms").map(|n| n as u32),
            link_cache_secs: u("link_cache_secs").map(|n| n as u32),
        }
    }

    pub fn of_config(c: &SourceConfig) -> Self {
        Self {
            max_connections: Some(c.max_connections),
            requests_per_minute: c.requests_per_minute,
            start_chunk_seconds: c.start_chunk_seconds,
            slow_ms: c.slow_ms,
            link_cache_secs: c.link_cache_secs,
        }
    }

    /// `self` with every value the override sets replacing it.
    pub fn over(&self, o: &SourceTuning) -> Self {
        Self {
            max_connections: o.max_connections.or(self.max_connections),
            requests_per_minute: o.requests_per_minute.or(self.requests_per_minute),
            start_chunk_seconds: o.start_chunk_seconds.or(self.start_chunk_seconds),
            slow_ms: o.slow_ms.or(self.slow_ms),
            link_cache_secs: o.link_cache_secs.or(self.link_cache_secs),
        }
    }
}

/// Puts the saved overrides for one source over its config (used at start).
pub fn apply_source_overrides(cfg: &mut SourceConfig, overrides: &Value) {
    let Some(o) = overrides.get(&cfg.name) else {
        return;
    };
    let o = SourceTuning::from_stored(o);
    if let Some(n) = o.max_connections {
        cfg.max_connections = n.max(1);
    }
    cfg.requests_per_minute = o.requests_per_minute.or(cfg.requests_per_minute);
    cfg.start_chunk_seconds = o.start_chunk_seconds.or(cfg.start_chunk_seconds);
    cfg.slow_ms = o.slow_ms.or(cfg.slow_ms);
    cfg.link_cache_secs = o.link_cache_secs.or(cfg.link_cache_secs);
}

/// Checks one tunable's value; the message names the field the way the form does.
fn check_tunable(key: &str, v: &Value) -> Result<Value, ApiError> {
    let bad = |m: &str| ApiError::bad_request(m);
    let whole = |lo: u64, hi: u64, what: &str| -> Result<Value, ApiError> {
        match v.as_f64() {
            Some(n) if n.fract() == 0.0 && n >= lo as f64 && n <= hi as f64 => Ok(json!(n as u64)),
            _ => Err(bad(&format!(
                "{what} must be a whole number from {lo} to {hi}"
            ))),
        }
    };
    match key {
        "max_connections" => whole(1, 256, "maxConnections"),
        "requests_per_minute" => whole(1, 100_000, "requestsPerMinute"),
        "slow_ms" => whole(100, 600_000, "slowMs"),
        "link_cache_secs" => whole(0, 604_800, "linkCacheSecs"),
        _ => match v.as_f64() {
            Some(n) if n.is_finite() && (0.0..=600.0).contains(&n) => Ok(json!(n)),
            _ => Err(bad("startChunkSeconds must be a number from 0 to 600")),
        },
    }
}

/// The overrides saved so far, as an object keyed by source name.
pub async fn source_overrides(catalog: &tachyon_catalog::Catalog) -> Value {
    saved_setting(catalog, SOURCE_OVERRIDES)
        .await
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}

/// `PUT /admin/sources/:name/settings`: change a source's tunables. A number sets an override,
/// `null` goes back to the config file's value, a missing key is left alone. Sources added in
/// the web app can also change `baseUrl`, `user` and `password` (the password is write-only: it
/// is never sent back; `null` removes it). The request budget, start chunk, slow threshold and
/// link cache apply at once; connections and the address after a restart.
async fn edit_source(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(name): Path<String>,
    Json(b): Json<Map<String, Value>>,
) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    if !aq::source_names(pool).await?.contains(&name) {
        return Err(ApiError::not_found("no such source"));
    }
    let mut all = source_overrides(&st.catalog).await;
    let mut mine = all
        .get(&name)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut restart: Vec<&str> = Vec::new();
    let mut extra: Option<(Vec<Value>, usize)> = None;
    let mut web_changed = false;
    for (k, v) in &b {
        if let Some((stored, camel)) = TUNABLES.iter().find(|t| t.1 == k) {
            if v.is_null() {
                mine.remove(*stored);
            } else {
                mine.insert((*stored).into(), check_tunable(stored, v)?);
            }
            if *stored == "max_connections" {
                restart.push(camel);
            }
            continue;
        }
        if !matches!(k.as_str(), "baseUrl" | "user" | "password") {
            return Err(ApiError::bad_request(&format!(
                "{k} is not a setting a source has"
            )));
        }
        // Address and credentials: only for sources added in the web app.
        if extra.is_none() {
            let list = extra_sources(&st).await;
            let at = list
                .iter()
                .position(|s| s.get("name").and_then(Value::as_str) == Some(&name));
            let Some(at) = at else {
                return Err(ApiError::bad_request(&format!(
                    "{k} of a source from tachyon.toml is edited in the file"
                )));
            };
            extra = Some((list, at));
        }
        let (list, at) = extra.as_mut().expect("set above");
        let entry = list[*at]
            .as_object_mut()
            .ok_or_else(|| ApiError::internal("stored source is not an object"))?;
        if entry.get("kind").and_then(Value::as_str) != Some("http") {
            return Err(ApiError::bad_request(&format!(
                "{k} only applies to web sources; a local source has a folder"
            )));
        }
        match (k.as_str(), v) {
            ("baseUrl", Value::String(u)) => {
                let u = u.trim();
                if !(u.starts_with("http://") || u.starts_with("https://")) || u.len() < 9 {
                    return Err(ApiError::bad_request(
                        "baseUrl: must start with http:// or https://",
                    ));
                }
                entry.insert("base_url".into(), json!(u));
            }
            ("user", Value::String(u)) => {
                if u.trim().is_empty() {
                    entry.remove("user");
                } else {
                    entry.insert("user".into(), json!(u.trim()));
                }
            }
            ("user", Value::Null) | ("password", Value::Null) => {
                entry.remove(k.as_str());
            }
            ("password", Value::String(p)) if !p.is_empty() => {
                entry.insert("password".into(), json!(p));
            }
            _ => {
                return Err(ApiError::bad_request(&format!(
                    "{k}: send text (a password cannot be empty; send null to remove it)"
                )))
            }
        }
        web_changed = true;
    }
    if let Some((list, at)) = &extra {
        if web_changed {
            serde_json::from_value::<SourceConfig>(list[*at].clone())
                .map_err(|e| ApiError::bad_request(&e.to_string()))?;
            aq::set_setting(pool, EXTRA_SOURCES, &Value::Array(list.clone())).await?;
            if let Some(u) = list[*at].get("base_url") {
                st.catalog
                    .upsert_source(
                        &name,
                        tachyon_catalog::SourceKind::Http,
                        &json!({ "base_url": u }),
                    )
                    .await?;
            }
            restart.extend(
                ["baseUrl", "user", "password"]
                    .into_iter()
                    .filter(|k| b.contains_key(*k)),
            );
        }
    }
    if mine.is_empty() {
        all.as_object_mut().expect("object").remove(&name);
    } else {
        all[&name] = Value::Object(mine.clone());
    }
    aq::set_setting(pool, SOURCE_OVERRIDES, &all).await?;
    // Live: what the file says, then the overrides over it.
    let file = st
        .admin
        .hooks
        .source_info(&name)
        .map(|i| i.file_tuning)
        .unwrap_or_default();
    let now = file.over(&SourceTuning::from_stored(&Value::Object(mine)));
    let live = st.admin.hooks.apply_source_tuning(&name, &now);
    let mut restart: Vec<&str> = restart;
    if !live {
        restart.extend(
            TUNABLES
                .iter()
                .filter(|t| t.0 != "max_connections" && b.contains_key(t.1))
                .map(|t| t.1),
        );
    }
    restart.dedup();
    Ok(Json(
        json!({ "saved": true, "appliedNow": live, "restartRequired": restart, "canRestart": st.admin.hooks.can_restart() }),
    ))
}

// ---- effective settings -------------------------------------------------------------------

impl ApiState {
    /// The public URL: the one saved in the admin panel, else the config file's.
    pub async fn public_url(&self) -> Option<String> {
        let saved = saved_setting(&self.catalog, "public_url").await;
        let saved = saved
            .as_ref()
            .and_then(Value::as_str)
            .map(|s| s.trim().trim_end_matches('/'))
            .filter(|s| !s.is_empty());
        saved
            .map(str::to_owned)
            .or_else(|| self.remote.public_url.clone())
    }

    /// Bitrate cap for clients outside the local network (0 = none): the saved setting, else the config file's.
    pub async fn remote_max_bitrate_kbps(&self) -> u32 {
        match saved_setting(&self.catalog, "remote_max_bitrate_kbps")
            .await
            .and_then(|v| v.as_u64())
        {
            Some(v) => v.min(u64::from(u32::MAX)) as u32,
            None => self.remote.remote_max_bitrate_kbps,
        }
    }

    async fn update_enabled(&self) -> bool {
        self.remote.update_check
            && saved_setting(&self.catalog, "update_check_enabled")
                .await
                .and_then(|v| v.as_bool())
                .unwrap_or(true)
    }
}

// ---- sources and the rest of first-run setup ----------------------------------------------

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct SourceIn {
    name: String,
    /// `local` or `http`.
    kind: String,
    base_url: String,
    root: String,
    user: String,
    password: String,
    max_connections: Option<usize>,
}

fn valid_name(n: &str) -> bool {
    let b = n.as_bytes();
    !b.is_empty()
        && b.len() <= 40
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-' || *c == b'_')
}

/// Checks a submitted source and turns it into the stored form (snake_case config keys).
fn check_source(b: &SourceIn, need_name: bool) -> Result<Value, ApiError> {
    let name = b.name.trim();
    if need_name && !valid_name(name) {
        return Err(ApiError::bad_request("name: use lowercase letters, digits, - and _ (40 characters at most, starting with a letter or digit)"));
    }
    let mut m = Map::new();
    m.insert(
        "name".into(),
        json!(if name.is_empty() { "test" } else { name }),
    );
    match b.kind.as_str() {
        "local" => {
            let root = b.root.trim();
            if !root.starts_with('/') {
                return Err(ApiError::bad_request(
                    "root: give the absolute path of the folder, for example /mnt/media",
                ));
            }
            m.insert("kind".into(), json!("local"));
            m.insert("root".into(), json!(root));
        }
        "http" => {
            let url = b.base_url.trim();
            if !(url.starts_with("http://") || url.starts_with("https://")) || url.len() < 9 {
                return Err(ApiError::bad_request(
                    "baseUrl: must start with http:// or https://",
                ));
            }
            m.insert("kind".into(), json!("http"));
            m.insert("base_url".into(), json!(url));
            if !b.user.is_empty() {
                m.insert("user".into(), json!(b.user));
            }
            if !b.password.is_empty() {
                m.insert("password".into(), json!(b.password));
            }
        }
        _ => return Err(ApiError::bad_request("kind must be local or http")),
    }
    if let Some(n) = b.max_connections {
        if !(1..=256).contains(&n) {
            return Err(ApiError::bad_request(
                "maxConnections must be between 1 and 256",
            ));
        }
        m.insert("max_connections".into(), json!(n));
    }
    let v = Value::Object(m);
    serde_json::from_value::<SourceConfig>(v.clone())
        .map_err(|e| ApiError::bad_request(&e.to_string()))?;
    Ok(v)
}

async fn extra_sources(st: &ApiState) -> Vec<Value> {
    saved_setting(&st.catalog, EXTRA_SOURCES)
        .await
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}

/// `POST /admin/sources/test`: try a source without saving it.
async fn test_new_source(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<SourceIn>,
) -> Result<Json<Value>, ApiError> {
    let cfg: SourceConfig = serde_json::from_value(check_source(&b, false)?)
        .map_err(|e| ApiError::bad_request(&e.to_string()))?;
    let p = st
        .admin
        .hooks
        .probe_config(&cfg)
        .await
        .ok_or_else(|| ApiError::unavailable("this server cannot test sources"))?;
    Ok(Json(
        serde_json::to_value(p).map_err(|e| ApiError::internal(&e.to_string()))?,
    ))
}

/// `POST /admin/sources`: add a source. It is stored and registered in the catalog at once (so
/// libraries can use it), and starts serving after the next restart.
async fn add_source(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<SourceIn>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let stored = check_source(&b, true)?;
    let name = b.name.trim().to_owned();
    let pool = st.catalog.pool();
    if aq::source_names(pool).await?.contains(&name) {
        return Err(ApiError::conflict("a source with that name already exists"));
    }
    let cfg: SourceConfig = serde_json::from_value(stored.clone())
        .map_err(|e| ApiError::bad_request(&e.to_string()))?;
    let (kind, public) = match cfg.kind {
        tachyon_source::SourceKind::Http => (
            tachyon_catalog::SourceKind::Http,
            json!({ "base_url": cfg.base_url }),
        ),
        tachyon_source::SourceKind::Local => (
            tachyon_catalog::SourceKind::Local,
            json!({ "root": cfg.root }),
        ),
    };
    st.catalog.upsert_source(&name, kind, &public).await?;
    let mut all = extra_sources(&st).await;
    all.push(stored);
    aq::set_setting(pool, EXTRA_SOURCES, &Value::Array(all)).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "name": name, "kind": b.kind, "restartRequired": true })),
    ))
}

/// Adds a local folder as a source the same way `POST /admin/sources` does (for the copy-to-local
/// destination): stored, registered in the catalog, serving after the next restart. An existing
/// local source of that name with the same folder is accepted as it is.
pub(crate) async fn add_local_root(st: &ApiState, name: &str, root: &str) -> Result<(), ApiError> {
    let b = SourceIn {
        name: name.into(),
        kind: "local".into(),
        root: root.into(),
        ..Default::default()
    };
    let stored = check_source(&b, true)?;
    let pool = st.catalog.pool();
    if aq::source_names(pool).await?.iter().any(|n| n == name) {
        let have: Option<String> = sqlx::query_scalar(
            "SELECT config->>'root' FROM sources WHERE name = $1 AND kind = 'local'",
        )
        .bind(name)
        .fetch_optional(pool)
        .await?
        .flatten();
        return if have.as_deref().map(|r| r.trim_end_matches('/'))
            == Some(root.trim().trim_end_matches('/'))
        {
            Ok(())
        } else {
            Err(ApiError::conflict(
                "a source with that name already exists; choose it as the destination instead",
            ))
        };
    }
    st.catalog
        .upsert_source(
            name,
            tachyon_catalog::SourceKind::Local,
            &json!({ "root": root.trim() }),
        )
        .await?;
    let mut all = extra_sources(st).await;
    all.push(stored);
    aq::set_setting(pool, EXTRA_SOURCES, &Value::Array(all)).await?;
    Ok(())
}

/// `DELETE /admin/sources/:name`: forget a source added in the web app (config-file sources are
/// removed by editing the file). Its catalog entry and files stay; it stops loading at the next start.
async fn remove_source(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
    let all = extra_sources(&st).await;
    let keep: Vec<Value> = all
        .iter()
        .filter(|s| s.get("name").and_then(Value::as_str) != Some(&name))
        .cloned()
        .collect();
    if keep.len() == all.len() {
        return Err(ApiError::not_found("no source with that name was added in the web app (sources from tachyon.toml are edited in the file)"));
    }
    aq::set_setting(st.catalog.pool(), EXTRA_SOURCES, &Value::Array(keep)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /admin/setup`: what first-run setup has so far.
async fn setup_status(
    State(st): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let extra: Vec<String> = extra_sources(&st)
        .await
        .iter()
        .filter_map(|s| s.get("name").and_then(Value::as_str).map(str::to_owned))
        .collect();
    let inactive: Vec<&String> = extra
        .iter()
        .filter(|n| st.admin.hooks.source_info(n).is_none())
        .collect();
    let tmdb_saved: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("SELECT updated_at FROM settings WHERE key = $1")
            .bind(TMDB_KEY)
            .fetch_optional(pool)
            .await?;
    let tmdb_pending = tmdb_saved.is_some_and(|t| t > st.admin.started_at);
    Ok(Json(json!({
        "sources": aq::source_names(pool).await?,
        "addedInWebApp": extra,
        "libraries": aq::libraries(pool).await?.len(),
        "tmdb": { "configured": tmdb_saved.is_some(), "pendingRestart": tmdb_pending },
        "restartRequired": !inactive.is_empty() || tmdb_pending,
        "canRestart": st.admin.hooks.can_restart(),
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TmdbIn {
    api_key: String,
}

/// `POST /admin/setup/tmdb`: check a TMDB API key (a v3 key or a v4 read token) and store it; empty clears it.
async fn set_tmdb(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<TmdbIn>,
) -> Result<Json<Value>, ApiError> {
    let key = b.api_key.trim();
    if key.is_empty() {
        sqlx::query("DELETE FROM settings WHERE key = $1")
            .bind(TMDB_KEY)
            .execute(st.catalog.pool())
            .await?;
        return Ok(Json(
            json!({ "configured": false, "restartRequired": true }),
        ));
    }
    if key.len() > 400 || key.chars().any(|c| c.is_whitespace()) {
        return Err(ApiError::bad_request(
            "that does not look like a TMDB API key",
        ));
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| ApiError::internal(&e.to_string()))?;
    let req = client.get("https://api.themoviedb.org/3/configuration");
    let req = if key.len() > 60 {
        req.bearer_auth(key)
    } else {
        req.query(&[("api_key", key)])
    };
    let verified = match req.send().await {
        Ok(r) if r.status().as_u16() == 401 => {
            return Err(ApiError::bad_request("TMDB rejected that key"))
        }
        Ok(r) if r.status().is_success() => true,
        // TMDB down or unreachable from here: keep the key, say it was not checked
        _ => false,
    };
    aq::set_setting(st.catalog.pool(), TMDB_KEY, &json!(key)).await?;
    Ok(Json(
        json!({ "configured": true, "verified": verified, "restartRequired": true }),
    ))
}

/// `POST /admin/restart`: the server exits cleanly and its supervisor (systemd, Docker) starts it again.
async fn restart(State(st): State<ApiState>, _a: AdminAuthed) -> Result<StatusCode, ApiError> {
    st.admin
        .hooks
        .restart()
        .map_err(|e| ApiError::conflict(&e))?;
    Ok(StatusCode::ACCEPTED)
}

// ---- data folder ----------------------------------------------------------------------------

fn data_move(st: &ApiState) -> Result<std::sync::Arc<crate::datamove::DataMove>, ApiError> {
    st.admin.hooks.data_move().ok_or_else(|| {
        ApiError::conflict("Moving the data folder is not available on this server.")
    })
}

async fn storage(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    Ok(Json(data_move(&st)?.overview().await))
}

#[derive(Deserialize)]
struct MoveBody {
    to: String,
}

async fn storage_move(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<MoveBody>,
) -> Result<Json<crate::datamove::Status>, ApiError> {
    let m = data_move(&st)?;
    let to = b.to;
    let started = tokio::task::spawn_blocking(move || m.start(&to))
        .await
        .map_err(|e| ApiError::conflict(&e.to_string()))?;
    started.map(Json).map_err(|e| ApiError::bad_request(&e))
}

async fn storage_cancel(
    State(st): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<crate::datamove::Status>, ApiError> {
    Ok(Json(data_move(&st)?.cancel()))
}

async fn storage_delete_previous(
    State(st): State<ApiState>,
    _a: AdminAuthed,
) -> Result<StatusCode, ApiError> {
    data_move(&st)?
        .delete_previous()
        .await
        .map_err(|e| ApiError::conflict(&e))?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- remote access ------------------------------------------------------------------------

fn host_of(headers: &HeaderMap) -> String {
    headers
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_owned()
}

fn public_host(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let host = rest.split('/').next()?;
    (!host.is_empty()).then(|| host.to_owned())
}

/// `GET /admin/remote`: addresses, this request's view of the network, advice and proxy snippets.
async fn remote_info(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    ci: ClientInfo,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let listen = st
        .admin
        .hooks
        .listen()
        .unwrap_or_else(|| "0.0.0.0:8790".into());
    let port = listen
        .rsplit(':')
        .next()
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(8790);
    let mut lan = Vec::new();
    if let Some(ip) = remote::primary_lan_ip() {
        lan.push(match ip {
            IpAddr::V4(v4) => format!("http://{v4}:{port}"),
            IpAddr::V6(v6) => format!("http://[{v6}]:{port}"),
        });
    }
    lan.push(format!("http://localhost:{port}"));
    let public = st.public_url().await;
    let cap = st.remote_max_bitrate_kbps().await;
    let from_proxy = headers.contains_key("x-forwarded-for") || headers.contains_key("x-real-ip");
    let peer_trusted = ci
        .peer
        .is_none_or(|p| st.remote.trusted_proxies.iter().any(|c| c.contains(&p)));

    let mut warnings = Vec::new();
    let mut warn =
        |level: &str, text: String| warnings.push(json!({ "level": level, "text": text }));
    match &public {
        None => warn("info", "No public URL is set. Set public_url (below or in tachyon.toml) once the server is reachable from outside, so invite links and the app use it.".into()),
        Some(u) if u.starts_with("http://") && !public_host(u).is_some_and(|h| h.starts_with("localhost") || h.starts_with("127.")) => {
            warn("warning", "The public URL is plain http. Passwords and tokens cross the internet unencrypted; put it behind HTTPS (see the proxy snippets).".into())
        }
        _ => {}
    }
    if from_proxy && !peer_trusted {
        warn("warning", format!("This request carried X-Forwarded-For, but it came from {} which is not in trusted_proxies, so the header was ignored and every client looks like that proxy. Add its address to trusted_proxies in tachyon.toml.", ci.peer.map(|p| p.to_string()).unwrap_or_default()));
    }
    if public.is_some() && !from_proxy && ci.peer.is_some_and(|p| remote::is_lan(&p)) && !ci.lan {
        warn("info", "Open this page through the public URL to confirm the reverse proxy passes the client address.".into());
    }
    if public.is_some() && cap == 0 {
        warn("info", "Remote clients are not limited. Set remote_max_bitrate_kbps to cap what people outside your network can pull.".into());
    }
    let upstream = format!("127.0.0.1:{port}");
    let host = public
        .as_deref()
        .and_then(public_host)
        .unwrap_or_else(|| "tachyon.example.com".into());
    Ok(Json(json!({
        "listen": listen,
        "lanUrls": lan,
        "publicUrl": public,
        "publicUrlSource": if saved_setting(&st.catalog, "public_url").await.and_then(|v| v.as_str().map(|s| !s.trim().is_empty())).unwrap_or(false) { "setting" } else if st.remote.public_url.is_some() { "config" } else { "none" },
        "trustedProxies": st.remote.trusted_proxies.iter().map(|c| c.to_string()).collect::<Vec<_>>(),
        "remoteMaxBitrateKbps": cap,
        "you": { "ip": ci.ip, "lan": ci.lan, "viaTrustedProxy": from_proxy && peer_trusted, "host": host_of(&headers) },
        "warnings": warnings,
        "snippets": remote::snippets(&host, &upstream),
        "healthPath": "/api/v1/health",
    })))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct NonceIn {
    /// Test this URL instead of the saved one (before saving it).
    public_url: Option<String>,
}

/// `POST /admin/remote/nonce`: a nonce for the browser to send to `<publicUrl>/api/v1/health?nonce=...`.
async fn remote_nonce(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    body: Option<Json<NonceIn>>,
) -> Result<Json<Value>, ApiError> {
    let url = match body
        .and_then(|b| b.0.public_url)
        .map(|u| u.trim().trim_end_matches('/').to_owned())
        .filter(|u| !u.is_empty())
    {
        Some(u) => u,
        None => st
            .public_url()
            .await
            .ok_or_else(|| ApiError::bad_request("set a public URL first"))?,
    };
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(ApiError::bad_request(
            "the public URL must start with http:// or https://",
        ));
    }
    let nonce = st.nonces.issue(Instant::now());
    Ok(Json(
        json!({ "nonce": nonce, "url": format!("{url}/api/v1/health?nonce={nonce}"), "expiresInSecs": 600 }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CheckIn {
    nonce: String,
    /// The browser fetched the URL and read `{"ok":true,"nonce":...}` back.
    ok: bool,
    #[serde(default)]
    error: Option<String>,
}

/// `POST /admin/remote/check`: the browser reports how its fetch went; the server adds whether
/// the request really arrived here.
async fn remote_check(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<CheckIn>,
) -> Result<Json<Value>, ApiError> {
    let arrival = st.nonces.arrival(&b.nonce, Instant::now());
    let (reachable, message) = match (&arrival, b.ok) {
        (Some(_), true) => (true, "Reachable: the public URL answered, and the request arrived at this server."),
        (Some(_), false) => (false, "The request reached this server, but your browser could not read the answer. Usually the page is https and the public URL is http (mixed content), or a proxy strips the response's CORS header."),
        (None, true) => (false, "Something answered at the public URL, but not this server. Check that the address points here (and not at another machine or a router page)."),
        (None, false) => (false, "The public URL did not answer. Check DNS, the router's port forward or tunnel, the firewall and the reverse proxy."),
    };
    Ok(Json(json!({
        "reachable": reachable,
        "arrived": arrival.is_some(),
        "arrivedVia": arrival.as_ref().map(|a| &a.0),
        "arrivedFrom": arrival.as_ref().map(|a| &a.1),
        "message": message,
        "browserError": b.error,
        "note": arrival.as_ref().filter(|a| a.1.parse::<IpAddr>().is_ok_and(|ip| remote::is_lan(&ip))).map(|_| "This browser is on your local network, so the test may not take the same road as people outside. For a definitive answer, run it from a phone on mobile data."),
    })))
}

#[derive(Deserialize)]
struct HealthQuery {
    nonce: Option<String>,
}

/// `GET /health`, public: the reachability test's target. Echoes a nonce this server issued.
async fn health(
    State(st): State<ApiState>,
    ci: ClientInfo,
    headers: HeaderMap,
    Query(q): Query<HealthQuery>,
) -> Response {
    let host = host_of(&headers);
    let from = ci.ip.clone().unwrap_or_default();
    let nonce = q
        .nonce
        .filter(|n| n.len() <= 64 && st.nonces.seen(n, &host, &from, Instant::now()));
    (
        [
            (
                header::ACCESS_CONTROL_ALLOW_ORIGIN,
                HeaderValue::from_static("*"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        Json(json!({ "ok": true, "nonce": nonce })),
    )
        .into_response()
}

// ---- updates ------------------------------------------------------------------------------

/// `GET /admin/update`: the running version and the latest release.
async fn update_info(State(st): State<ApiState>, _a: AdminAuthed) -> Json<Value> {
    let current = env!("CARGO_PKG_VERSION");
    let method = update::install_method();
    if !st.update_enabled().await {
        return Json(json!({
            "enabled": false, "current": current, "latest": null, "updateAvailable": false, "url": null, "notes": null, "checkedAt": null, "error": null,
            "install": update::upgrade_command(method),
        }));
    }
    let (latest, checked_at, error) = st.updates.status().await;
    let available = latest
        .as_ref()
        .is_some_and(|l| update::is_newer(&l.version, current));
    Json(json!({
        "enabled": true,
        "current": current,
        "latest": latest.as_ref().map(|l| &l.version),
        "updateAvailable": available,
        "url": latest.as_ref().map(|l| &l.url),
        "notes": latest.as_ref().map(|l| &l.notes),
        "checkedAt": checked_at,
        "error": error,
        "install": update::upgrade_command(method),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_names() {
        for ok in ["nas", "seedbox-a", "a_1", "9lives"] {
            assert!(valid_name(ok), "{ok}");
        }
        for bad in ["", "Nas", "-x", "a b", "a/b", "a.b", &"x".repeat(41)] {
            assert!(!valid_name(bad), "{bad}");
        }
    }

    #[test]
    fn sources_are_checked() {
        let local = |root: &str| SourceIn {
            name: "nas".into(),
            kind: "local".into(),
            root: root.into(),
            ..Default::default()
        };
        assert!(check_source(&local("/mnt/media"), true).is_ok());
        assert!(
            check_source(&local("mnt/media"), true).is_err(),
            "relative roots are refused"
        );
        let http = |url: &str| SourceIn {
            name: "dav".into(),
            kind: "http".into(),
            base_url: url.into(),
            user: "u".into(),
            password: "p".into(),
            ..Default::default()
        };
        let v = check_source(&http("https://dav.example.com/dav"), true).unwrap();
        assert_eq!(
            (
                v["base_url"].as_str(),
                v["user"].as_str(),
                v["kind"].as_str()
            ),
            (Some("https://dav.example.com/dav"), Some("u"), Some("http"))
        );
        assert!(check_source(&http("ftp://x"), true).is_err());
        assert!(check_source(
            &SourceIn {
                kind: "smb".into(),
                ..Default::default()
            },
            false
        )
        .is_err());
        assert!(check_source(
            &SourceIn {
                name: "Bad Name".into(),
                ..local("/x")
            },
            true
        )
        .is_err());
        assert!(check_source(
            &SourceIn {
                max_connections: Some(0),
                ..local("/x")
            },
            true
        )
        .is_err());
        assert!(
            check_source(
                &SourceIn {
                    name: String::new(),
                    ..local("/x")
                },
                false
            )
            .is_ok(),
            "a test needs no name"
        );
    }

    #[test]
    fn hosts() {
        assert_eq!(
            public_host("https://tachyon.example.com/x"),
            Some("tachyon.example.com".into())
        );
        assert_eq!(
            public_host("http://1.2.3.4:8790"),
            Some("1.2.3.4:8790".into())
        );
        assert_eq!(public_host("nonsense"), None);
    }
}

#[cfg(test)]
mod notice_tests {
    use super::restart_at;

    #[tokio::test]
    async fn a_restart_notice_counts_only_around_its_time() {
        let dir = std::env::temp_dir().join(format!("tachyon-notice-{}", std::process::id()));
        tokio::fs::create_dir_all(&dir).await.unwrap();
        let f = dir.join("restart-notice.json");
        assert_eq!(restart_at(&f, 1000).await, None);
        tokio::fs::write(&f, br#"{"restartAt": 1030}"#)
            .await
            .unwrap();
        assert_eq!(restart_at(&f, 1000).await, Some(1030));
        assert_eq!(restart_at(&f, 1050).await, Some(1030));
        assert_eq!(restart_at(&f, 2000).await, None);
        tokio::fs::write(&f, b"nonsense").await.unwrap();
        assert_eq!(restart_at(&f, 1000).await, None);
        let _ = tokio::fs::remove_dir_all(&dir).await;
    }
}
