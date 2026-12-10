//! Server info, branding, login, users, sessions, display preferences and the stubs clients probe.

use axum::body::{Body, Bytes};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};
use tachyon_catalog::UserId;
use tachyon_jellyfin_api::*;

use super::json_value;
use crate::auth::{device_header, token_of, Auth};
use crate::dto;
use crate::error::{JfError, JfResult};
use crate::ids;
use crate::params::Params;
use crate::store;
use crate::JfState;

fn host_address(st: &JfState, headers: &HeaderMap) -> String {
    if let Some(a) = &st.local_address {
        return a.clone();
    }
    headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .map(|h| format!("http://{h}"))
        .unwrap_or_default()
}

pub async fn info_public(State(st): State<JfState>, headers: HeaderMap) -> Json<PublicSystemInfo> {
    Json(PublicSystemInfo::new(
        &st.server_name,
        &st.version,
        &st.server_id,
        &host_address(&st, &headers),
    ))
}

pub async fn info(State(st): State<JfState>, headers: HeaderMap, _a: Auth) -> Json<Value> {
    Json(json!({
        "LocalAddress": host_address(&st, &headers),
        "ServerName": st.server_name,
        "Version": st.version,
        "ProductName": COMPAT_PRODUCT_NAME,
        "OperatingSystem": "",
        "Id": st.server_id,
        "StartupWizardCompleted": true,
        "OperatingSystemDisplayName": "",
        "PackageName": "tachyon",
        "HasPendingRestart": false,
        "IsShuttingDown": false,
        "SupportsLibraryMonitor": false,
        "WebSocketPortNumber": 0,
        "CompletedInstallations": [],
        "CanSelfRestart": false,
        "CanLaunchWebBrowser": false,
        "ProgramDataPath": "",
        "WebPath": "",
        "ItemsByNamePath": "",
        "CachePath": "",
        "LogPath": "",
        "InternalMetadataPath": "",
        "TranscodingTempPath": "",
        "HasUpdateAvailable": false,
        "EncoderLocation": "NotFound",
        "SystemArchitecture": "X64",
    }))
}

pub async fn ping(State(st): State<JfState>) -> Json<String> {
    Json(st.server_name.clone())
}

pub async fn branding() -> Json<BrandingOptionsDto> {
    Json(BrandingOptionsDto::default())
}

pub async fn css() -> Response {
    ([(header::CONTENT_TYPE, "text/css")], "").into_response()
}

pub async fn no_content() -> StatusCode {
    StatusCode::NO_CONTENT
}

pub async fn empty_array(_a: Auth) -> Json<Value> {
    Json(json!([]))
}

pub async fn empty_result(_a: Auth) -> Json<BaseItemDtoQueryResult> {
    Json(BaseItemDtoQueryResult::default())
}

pub async fn empty_result_item(_a: Auth, Path(_id): Path<String>) -> Json<BaseItemDtoQueryResult> {
    Json(BaseItemDtoQueryResult::default())
}

pub async fn item_filters(_a: Auth) -> Json<Value> {
    Json(json!({"Genres": [], "Tags": [], "OfficialRatings": [], "Years": []}))
}

pub async fn item_filters2(_a: Auth) -> Json<Value> {
    Json(json!({"Genres": [], "Tags": []}))
}

pub async fn theme_media(_a: Auth, Path(id): Path<String>) -> Json<Value> {
    let owner = id.parse::<Guid>().unwrap_or_default();
    let empty = json!({"Items": [], "TotalRecordCount": 0, "StartIndex": 0, "OwnerId": owner});
    Json(
        json!({"ThemeVideosResult": empty, "ThemeSongsResult": empty, "SoundtrackSongsResult": empty}),
    )
}

pub async fn sessions(_a: Auth) -> Json<Value> {
    Json(json!([]))
}

// ---- quick connect --------------------------------------------------------------------------

pub async fn quick_connect_enabled() -> Json<bool> {
    Json(false)
}

/// Quick Connect is not implemented; this is what Jellyfin answers when it is turned off.
pub async fn quick_connect_denied() -> JfError {
    JfError::unauthorized("Quick connect is not active on this server")
}

// ---- login ----------------------------------------------------------------------------------

/// The account and profile a login name selects: `account` (first profile) or `account/profile`.
async fn find_login(st: &JfState, name: &str) -> JfResult<Option<(i64, String, Option<String>)>> {
    if let Some((id, hash)) = store::user_by_name(st.pool(), name).await? {
        return Ok(Some((id, hash, None)));
    }
    if let Some((account, profile)) = name.split_once('/') {
        if let Some((id, hash)) = store::user_by_name(st.pool(), account).await? {
            return Ok(Some((id, hash, Some(profile.trim().to_owned()))));
        }
    }
    Ok(None)
}

const DUMMY_HASH: &str =
    "$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

pub async fn authenticate_by_name(
    State(st): State<JfState>,
    peer: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    headers: HeaderMap,
    body: Bytes,
) -> JfResult<Json<AuthenticationResult>> {
    let v = json_value(&body);
    let username = v["Username"].as_str().unwrap_or("").trim().to_owned();
    let password = v["Pw"]
        .as_str()
        .or_else(|| v["Password"].as_str())
        .unwrap_or("")
        .to_owned();
    if username.is_empty() {
        return Err(JfError::bad_request("Username is required"));
    }
    // The same lock-out as `POST /api/v1/auth/login`, keyed by the real client address.
    let header = |n: &str| headers.get(n).and_then(|v| v.to_str().ok());
    let ip = tachyon_api::remote::client_ip(
        peer.map(|p| p.0.ip()),
        header("x-forwarded-for"),
        header("x-real-ip"),
        &st.remote.trusted_proxies,
    )
    .map(|i| i.to_string())
    .unwrap_or_else(|| "unknown".into());
    if let Err(wait) = st
        .login_limiter
        .check(&ip, &username, std::time::Instant::now())
    {
        return Err(JfError::too_many_requests(
            format!("Too many failed sign-ins; try again in {wait} seconds"),
            wait,
        ));
    }
    let wrong = || {
        st.login_limiter
            .failure(&ip, &username, std::time::Instant::now());
        JfError::unauthorized("Invalid username or password")
    };
    let Some((user, hash, profile_name)) = find_login(&st, &username).await? else {
        // Spend the time of a real check so names cannot be probed by timing.
        let _ = tachyon_api::auth::verify_password(&password, DUMMY_HASH);
        return Err(wrong());
    };
    // Two-factor accounts type the authenticator code straight after the password here.
    let two_factor = tachyon_api::accounts::two_factor_on(st.pool(), user).await?;
    let (password, code) = if two_factor {
        tachyon_api::accounts::split_appended_code(&password)
    } else {
        (password.as_str(), None)
    };
    if !tachyon_api::auth::verify_password(password, &hash) {
        return Err(wrong());
    }
    if two_factor
        && !tachyon_api::accounts::second_factor(st.pool(), user, code)
            .await
            .map_err(|_| JfError::unauthorized("Invalid username or password"))?
    {
        return Err(wrong());
    }
    st.login_limiter.success(&ip, &username);
    let mut profiles = store::profiles_of(st.pool(), user).await?;
    if profiles.is_empty() {
        // An account made without a profile still has to log in.
        let name: String = sqlx::query_scalar("SELECT name FROM users WHERE id = $1")
            .bind(user)
            .fetch_one(st.pool())
            .await?;
        let id = st.catalog.upsert_profile(UserId(user), &name).await?;
        profiles.push((id.0, name));
    }
    let (profile, pname) = match &profile_name {
        Some(want) => profiles
            .iter()
            .find(|(_, n)| n.eq_ignore_ascii_case(want))
            .cloned()
            .ok_or_else(|| JfError::unauthorized("Invalid username or password"))?,
        None => profiles[0].clone(),
    };
    let admin = store::profile_account(st.pool(), profile)
        .await?
        .is_some_and(|a| a.2);
    let client = header("x-emby-authorization")
        .or_else(|| header("user-agent"))
        .map(tachyon_api::admin::friendly_client)
        .unwrap_or_else(|| "Jellyfin app".into());
    let token = tachyon_api::accounts::session_token(
        &st.tokens,
        user,
        profile,
        tachyon_api::accounts::SessionKind::Jellyfin,
        &client,
        Some(&ip),
    )
    .await?;
    let user_dto = dto::user_dto(profile, &pname, admin, &st.server_id);
    let device = device_header(&headers);
    Ok(Json(AuthenticationResult {
        session_info: Some(dto::session_info(&user_dto, &device, &st.server_id)),
        user: Some(user_dto),
        access_token: Some(token),
        server_id: Some(st.server_id.clone()),
    }))
}

async fn user_of(st: &JfState, profile: i64) -> JfResult<UserDto> {
    let (name, _user, admin) = store::profile_account(st.pool(), profile)
        .await?
        .ok_or_else(|| JfError::unauthorized("user no longer exists"))?;
    Ok(dto::user_dto(profile, &name, admin, &st.server_id))
}

pub async fn me(State(st): State<JfState>, a: Auth) -> JfResult<Json<UserDto>> {
    Ok(Json(user_of(&st, a.profile).await?))
}

/// A Jellyfin user is a Tachyon profile: any profile of the caller's account can be fetched.
pub async fn user_by_id(
    State(st): State<JfState>,
    a: Auth,
    Path(uid): Path<String>,
) -> JfResult<Json<UserDto>> {
    let profile = ids::parse_profile(&uid).ok_or_else(|| JfError::not_found("no such user"))?;
    if profile != a.profile && !store::profile_belongs(st.pool(), profile, a.user).await? {
        return Err(JfError::not_found("no such user"));
    }
    Ok(Json(user_of(&st, profile).await?))
}

/// The login-screen picker. Empty on purpose: profiles belong to accounts with passwords, and
/// listing them to anonymous callers would leak names. Apps then ask for a username.
pub async fn users_public() -> Json<Vec<UserDto>> {
    Json(Vec::new())
}

/// `GET /Users` (admin screens): the caller's own profiles.
pub async fn users(State(st): State<JfState>, a: Auth) -> JfResult<Json<Vec<UserDto>>> {
    let admin = store::profile_account(st.pool(), a.profile)
        .await?
        .is_some_and(|x| x.2);
    let profiles = store::profiles_of(st.pool(), a.user).await?;
    Ok(Json(
        profiles
            .into_iter()
            .map(|(id, n)| dto::user_dto(id, &n, admin, &st.server_id))
            .collect(),
    ))
}

// ---- display preferences --------------------------------------------------------------------

fn default_prefs(id: &str, client: &str) -> Value {
    json!({
        "Id": id,
        "SortBy": "SortName",
        "RememberIndexing": false,
        "PrimaryImageHeight": 250,
        "PrimaryImageWidth": 250,
        "CustomPrefs": {},
        "ScrollDirection": "Horizontal",
        "ShowBackdrop": true,
        "RememberSorting": false,
        "SortOrder": "Ascending",
        "ShowSidebar": false,
        "Client": client,
    })
}

fn prefs_key(a: &Auth, id: &str, p: &Params) -> String {
    format!(
        "{}/{}/{}",
        a.profile,
        id.to_ascii_lowercase(),
        p.get("client").unwrap_or("").to_ascii_lowercase()
    )
}

pub async fn display_prefs(
    State(st): State<JfState>,
    a: Auth,
    Path(id): Path<String>,
    p: Params,
) -> Json<Value> {
    let stored = st
        .prefs
        .lock()
        .expect("prefs lock")
        .get(&prefs_key(&a, &id, &p))
        .cloned();
    Json(stored.unwrap_or_else(|| default_prefs(&id, p.get("client").unwrap_or(""))))
}

/// Kept in memory only (they are layout preferences; a restart resets them to defaults).
pub async fn set_display_prefs(
    State(st): State<JfState>,
    a: Auth,
    Path(id): Path<String>,
    p: Params,
    body: Bytes,
) -> StatusCode {
    // Raw, not pascalized: `CustomPrefs` keys (`homesection0`) are case-sensitive client data.
    let mut v: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    if v.is_object() {
        v["Id"] = json!(id);
        st.prefs
            .lock()
            .expect("prefs lock")
            .insert(prefs_key(&a, &id, &p), v);
    }
    StatusCode::NO_CONTENT
}

// ---- bitrate test ---------------------------------------------------------------------------

/// `size` random bytes (Swiftfin measures its "Auto" bitrate with this). Capped at 100 MB like Jellyfin.
pub async fn bitrate_test(_a: Auth, p: Params) -> Response {
    const MAX: u64 = 100_000_000;
    let size = p.i64("size").unwrap_or(102_400).clamp(1, MAX as i64) as u64;
    let block: Bytes = Bytes::from(
        (0..65_536)
            .map(|_| rand::random::<u8>())
            .collect::<Vec<u8>>(),
    );
    let stream = futures::stream::unfold(size, move |left| {
        let block = block.clone();
        async move {
            if left == 0 {
                return None;
            }
            let n = left.min(block.len() as u64) as usize;
            Some((
                Ok::<_, std::convert::Infallible>(block.slice(..n)),
                left - n as u64,
            ))
        }
    });
    Response::builder()
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::CONTENT_LENGTH, size)
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from_stream(stream))
        .expect("static headers")
}

// ---- websocket ------------------------------------------------------------------------------

pub fn socket_message(kind: &str, data: Option<Value>) -> String {
    match data {
        Some(d) => json!({"MessageType": kind, "Data": d}).to_string(),
        None => json!({"MessageType": kind}).to_string(),
    }
}

/// `/socket`: accepted and kept alive so apps that open it after login do not error or
/// reconnect in a loop. No events are pushed (remote control and live refresh are not implemented).
pub async fn socket(
    State(st): State<JfState>,
    headers: HeaderMap,
    p: Params,
    ws: WebSocketUpgrade,
) -> Response {
    let ok = match token_of(&headers, &p) {
        Some(t) => st
            .tokens
            .verify_live(&t, chrono::Utc::now().timestamp())
            .await
            .is_some_and(|c| c.user >= 0),
        None => false,
    };
    if !ok {
        return JfError::unauthorized("invalid or missing access token").into_response();
    }
    ws.on_upgrade(keep_alive)
}

async fn keep_alive(mut socket: WebSocket) {
    // Tell the client to send KeepAlive every 60 s, like Jellyfin does on connect.
    if socket
        .send(Message::Text(socket_message(
            "ForceKeepAlive",
            Some(json!(60)),
        )))
        .await
        .is_err()
    {
        return;
    }
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(30));
    tick.tick().await;
    loop {
        tokio::select! {
            _ = tick.tick() => {
                if socket.send(Message::Text(socket_message("KeepAlive", None))).await.is_err() {
                    return;
                }
            }
            msg = socket.recv() => match msg {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                Some(Ok(_)) => {}
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_messages() {
        assert_eq!(
            socket_message("ForceKeepAlive", Some(json!(60))),
            r#"{"Data":60,"MessageType":"ForceKeepAlive"}"#
        );
        assert_eq!(
            socket_message("KeepAlive", None),
            r#"{"MessageType":"KeepAlive"}"#
        );
    }

    #[test]
    fn default_display_preferences_have_the_required_keys() {
        let v = default_prefs("usersettings", "emby");
        for k in [
            "Id",
            "RememberIndexing",
            "PrimaryImageHeight",
            "PrimaryImageWidth",
            "CustomPrefs",
            "ScrollDirection",
            "ShowBackdrop",
            "RememberSorting",
            "SortOrder",
            "ShowSidebar",
        ] {
            assert!(v.get(k).is_some(), "{k}");
        }
    }
}
