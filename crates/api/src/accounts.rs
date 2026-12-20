//! Accounts: sign-in sessions that can be signed out, two-factor sign-in (TOTP), password rules
//! and the security log.
//!
//! Every sign-in creates a row in `auth_sessions`; the token it hands out names that row and is
//! only accepted while the row is live (not signed out, not expired, the account still there).
//! Checks are cached for a few seconds so a player fetching segments costs no database reads,
//! and a sign-out clears the cache at once.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::PgPool;

use crate::admin::{AdminAuthed, ClientInfo};
use crate::{auth, ApiError, ApiState, Authed};

/// How long a live (or dead) session check is trusted before asking the database again.
const CACHE_SECS: u64 = 10;
/// `last_seen_at` is written at most this often per session.
const TOUCH_SECS: u64 = 300;

// ---- sessions -------------------------------------------------------------------------------

pub struct SessionStore {
    pool: PgPool,
    /// sid -> (checked at, the user when live)
    cache: Mutex<HashMap<String, (Instant, Option<i64>)>>,
    touched: Mutex<HashMap<String, Instant>>,
}

/// What a new session is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionKind {
    Login,
    /// A Jellyfin app signing in.
    Jellyfin,
    /// The built-in health check.
    Service,
}

impl SessionKind {
    fn as_str(self) -> &'static str {
        match self {
            SessionKind::Login => "login",
            SessionKind::Jellyfin => "jellyfin",
            SessionKind::Service => "service",
        }
    }
}

impl SessionStore {
    pub fn new(pool: PgPool) -> Arc<Self> {
        Arc::new(Self {
            pool,
            cache: Mutex::new(HashMap::new()),
            touched: Mutex::new(HashMap::new()),
        })
    }

    /// Starts a session for `user`; returns its id and when it ends (unix seconds).
    pub async fn create(
        &self,
        user: i64,
        kind: SessionKind,
        client: &str,
        ip: Option<&str>,
        ttl_secs: i64,
    ) -> Result<(String, i64), sqlx::Error> {
        let sid = hex::encode(rand::random::<[u8; 16]>());
        let expires = Utc::now() + chrono::Duration::seconds(ttl_secs.max(60));
        sqlx::query("INSERT INTO auth_sessions (id, user_id, expires_at, client, ip, kind) VALUES ($1, $2, $3, $4, $5, $6)")
            .bind(&sid)
            .bind(user)
            .bind(expires)
            .bind(client.chars().take(120).collect::<String>())
            .bind(ip)
            .bind(kind.as_str())
            .execute(&self.pool)
            .await?;
        Ok((sid, expires.timestamp()))
    }

    /// The account of a live session (None: unknown, signed out, expired, or the account is gone).
    pub async fn live_user(&self, sid: &str) -> Option<i64> {
        if sid.len() != 32 || !sid.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        if let Some((at, user)) = self.cache.lock().unwrap().get(sid) {
            if at.elapsed() < Duration::from_secs(CACHE_SECS) {
                return *user;
            }
        }
        let user: Option<i64> = sqlx::query_scalar("SELECT user_id FROM auth_sessions WHERE id = $1 AND revoked_at IS NULL AND expires_at > now()")
            .bind(sid)
            .fetch_optional(&self.pool)
            .await
            .ok()
            .flatten();
        {
            let mut c = self.cache.lock().unwrap();
            if c.len() > 50_000 {
                c.clear();
            }
            c.insert(sid.to_owned(), (Instant::now(), user));
        }
        if user.is_some() {
            self.touch(sid);
        }
        user
    }

    fn touch(&self, sid: &str) {
        {
            let mut t = self.touched.lock().unwrap();
            if t.get(sid)
                .is_some_and(|at| at.elapsed() < Duration::from_secs(TOUCH_SECS))
            {
                return;
            }
            if t.len() > 50_000 {
                t.clear();
            }
            t.insert(sid.to_owned(), Instant::now());
        }
        let (pool, sid) = (self.pool.clone(), sid.to_owned());
        tokio::spawn(async move {
            let _ = sqlx::query("UPDATE auth_sessions SET last_seen_at = now() WHERE id = $1")
                .bind(sid)
                .execute(&pool)
                .await;
        });
    }

    /// Signs one session out. Returns the account it belonged to.
    pub async fn revoke(&self, sid: &str) -> Result<Option<i64>, sqlx::Error> {
        let user: Option<i64> = sqlx::query_scalar("UPDATE auth_sessions SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL RETURNING user_id")
            .bind(sid)
            .fetch_optional(&self.pool)
            .await?;
        self.cache
            .lock()
            .unwrap()
            .insert(sid.to_owned(), (Instant::now(), None));
        Ok(user)
    }

    /// Signs out every session of `user` except `keep`. Returns how many.
    pub async fn revoke_user(&self, user: i64, keep: Option<&str>) -> Result<u64, sqlx::Error> {
        let r = sqlx::query("UPDATE auth_sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL AND id IS DISTINCT FROM $2")
            .bind(user)
            .bind(keep)
            .execute(&self.pool)
            .await?;
        // Cheaper than tracking which cached sessions are this user's.
        self.cache
            .lock()
            .unwrap()
            .retain(|sid, (_, u)| *u != Some(user) || Some(sid.as_str()) == keep);
        Ok(r.rows_affected())
    }
}

/// Starts a session and returns a token for it.
pub async fn sign_in_token(
    st: &ApiState,
    user: i64,
    profile: i64,
    kind: SessionKind,
    ci: Option<&ClientInfo>,
) -> Result<String, ApiError> {
    Ok(session_token(
        &st.tokens,
        user,
        profile,
        kind,
        ci.map_or("", |c| c.client.as_str()),
        ci.and_then(|c| c.ip.as_deref()),
    )
    .await?)
}

/// Starts a session of `user` and returns a token for it (a token without one when sessions
/// are not set up: tests).
pub async fn session_token(
    tokens: &auth::Tokens,
    user: i64,
    profile: i64,
    kind: SessionKind,
    client: &str,
    ip: Option<&str>,
) -> Result<String, sqlx::Error> {
    match tokens.sessions() {
        Some(store) => {
            let (sid, expires) = store
                .create(user, kind, client, ip, tokens.ttl_secs())
                .await?;
            Ok(tokens.issue_session(user, profile, &sid, expires))
        }
        None => Ok(tokens.issue(user, profile, Utc::now().timestamp())),
    }
}

/// Jellyfin apps have no field for an authenticator code: an account with two-factor on signs
/// in there with the code typed straight after the password. Returns (password, code).
pub fn split_appended_code(pw: &str) -> (&str, Option<&str>) {
    let n = pw.len();
    if n > 6 && pw.is_char_boundary(n - 6) && pw[n - 6..].bytes().all(|b| b.is_ascii_digit()) {
        (&pw[..n - 6], Some(&pw[n - 6..]))
    } else {
        (pw, None)
    }
}

/// Whether two-factor sign-in is on for `user`.
pub async fn two_factor_on(pool: &PgPool, user: i64) -> Result<bool, sqlx::Error> {
    Ok(
        sqlx::query_scalar::<_, bool>("SELECT totp_enabled FROM users WHERE id = $1")
            .bind(user)
            .fetch_optional(pool)
            .await?
            .unwrap_or(false),
    )
}

/// A token for another profile of the same sign-in (a profile switch keeps the session).
pub fn switch_token(st: &ApiState, a: &Authed, profile: i64) -> String {
    match (&a.session, a.expires) {
        (Some(sid), expires) => st.tokens.issue_session(a.user, profile, sid, expires),
        (None, _) => st.tokens.issue(a.user, profile, Utc::now().timestamp()),
    }
}

// ---- password rules ---------------------------------------------------------------------

/// The shortest password accepted.
pub const MIN_PASSWORD: usize = 10;
const MAX_PASSWORD: usize = 256;

/// Passwords seen in every leak; refused whatever their length.
const COMMON: &[&str] = &[
    "1234567890",
    "12345678910",
    "123456789a",
    "1234567890a",
    "0123456789",
    "1q2w3e4r5t",
    "1qaz2wsx3edc",
    "qwertyuiop",
    "qwertyuiop1",
    "password12",
    "password123",
    "password1234",
    "passw0rd123",
    "iloveyou12",
    "iloveyou123",
    "abcdefghij",
    "abc1234567",
    "a123456789",
    "qwerty1234",
    "qwerty12345",
    "asdfghjkl1",
    "zxcvbnm123",
    "letmein123",
    "welcome123",
    "welcome1234",
    "football12",
    "football123",
    "baseball12",
    "princess12",
    "sunshine12",
    "monkey1234",
    "dragon1234",
    "superman12",
    "trustno1234",
    "starwars12",
    "11111111111",
    "1111111111",
    "0000000000",
    "aaaaaaaaaa",
    "changeme123",
    "administrator",
    "admin12345",
    "admin123456",
    "tachyon123",
    "tachyon1234",
    "plexplex123",
    "netflix123",
    "password!1",
    "Password123",
    "Password1!",
    "Passw0rd!1",
];

/// Why `password` (for account `username`) is not acceptable, or Ok.
pub fn check_password(password: &str, username: &str) -> Result<(), ApiError> {
    let n = password.chars().count();
    if n < MIN_PASSWORD {
        return Err(ApiError::bad_request(&format!(
            "password must be at least {MIN_PASSWORD} characters"
        )));
    }
    if n > MAX_PASSWORD {
        return Err(ApiError::bad_request(&format!(
            "password must be at most {MAX_PASSWORD} characters"
        )));
    }
    let lower = password.to_lowercase();
    if COMMON.iter().any(|c| c.to_lowercase() == lower) {
        return Err(ApiError::bad_request(
            "that password is one of the most common ones; pick another",
        ));
    }
    if lower
        .chars()
        .collect::<std::collections::HashSet<_>>()
        .len()
        < 4
    {
        return Err(ApiError::bad_request(
            "that password is too repetitive; pick another",
        ));
    }
    let user = username.trim().to_lowercase();
    if !user.is_empty() && lower.contains(&user) && user.chars().count() >= 4 {
        return Err(ApiError::bad_request(
            "the password must not contain the username",
        ));
    }
    Ok(())
}

// ---- two-factor (TOTP, RFC 6238: SHA-1, 6 digits, 30 seconds) ---------------------------------

const STEP_SECS: i64 = 30;

/// A new secret: 20 random bytes, base32.
pub fn new_totp_secret() -> String {
    data_encoding::BASE32_NOPAD.encode(&rand::random::<[u8; 20]>())
}

/// The code for time step `step` of `secret`.
pub fn totp_code(secret: &str, step: i64) -> Option<String> {
    let key = data_encoding::BASE32_NOPAD
        .decode(secret.trim_end_matches('=').to_ascii_uppercase().as_bytes())
        .ok()?;
    let mut mac = Hmac::<sha1::Sha1>::new_from_slice(&key).ok()?;
    mac.update(&(step as u64).to_be_bytes());
    let h = mac.finalize().into_bytes();
    let off = (h[19] & 0x0f) as usize;
    let bin = u32::from_be_bytes([h[off] & 0x7f, h[off + 1], h[off + 2], h[off + 3]]);
    Some(format!("{:06}", bin % 1_000_000))
}

/// The time step a code matches (this one, or one either side for clock drift), when it is
/// newer than `last` (a code is good once).
pub fn totp_check(secret: &str, code: &str, now: i64, last: Option<i64>) -> Option<i64> {
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let step = now.div_euclid(STEP_SECS);
    [step - 1, step, step + 1]
        .into_iter()
        .filter(|s| last.is_none_or(|l| *s > l))
        .find(|s| totp_code(secret, *s).is_some_and(|c| constant_eq(&c, &code)))
}

pub(crate) fn constant_eq(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

pub(crate) fn sha256_hex(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

/// Ten one-time recovery codes ("abcd-efgh-ijkl") and their hashes.
fn new_recovery_codes() -> (Vec<String>, Vec<String>) {
    const A: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let codes: Vec<String> = (0..10)
        .map(|_| {
            let raw: String = (0..12)
                .map(|_| A[rand::random::<usize>() % A.len()] as char)
                .collect();
            format!("{}-{}-{}", &raw[0..4], &raw[4..8], &raw[8..12])
        })
        .collect();
    let hashes = codes.iter().map(|c| sha256_hex(c)).collect();
    (codes, hashes)
}

/// The second step of a sign-in for an account with two-factor on: Ok when `code` is a current
/// authenticator code or an unused recovery code (which is then spent).
pub async fn second_factor(pool: &PgPool, user: i64, code: Option<&str>) -> Result<bool, ApiError> {
    let row: Option<(bool, Option<String>, Value, Option<i64>)> = sqlx::query_as(
        "SELECT totp_enabled, totp_secret, totp_recovery, totp_last_step FROM users WHERE id = $1",
    )
    .bind(user)
    .fetch_optional(pool)
    .await?;
    let Some((true, Some(secret), recovery, last)) = row else {
        return Ok(true);
    };
    let Some(code) = code.map(str::trim).filter(|c| !c.is_empty()) else {
        return Ok(false);
    };
    if let Some(step) = totp_check(&secret, code, Utc::now().timestamp(), last) {
        // the same code can't be used twice, even by a parallel request
        let r = sqlx::query("UPDATE users SET totp_last_step = $2 WHERE id = $1 AND (totp_last_step IS NULL OR totp_last_step < $2)").bind(user).bind(step).execute(pool).await?;
        return Ok(r.rows_affected() == 1);
    }
    let h = sha256_hex(&code.to_lowercase());
    let left: Vec<String> = serde_json::from_value(recovery).unwrap_or_default();
    if !left.iter().any(|x| constant_eq(x, &h)) {
        return Ok(false);
    }
    let rest: Vec<&String> = left.iter().filter(|x| **x != h).collect();
    let r =
        sqlx::query("UPDATE users SET totp_recovery = $2 WHERE id = $1 AND totp_recovery @> $3")
            .bind(user)
            .bind(json!(rest))
            .bind(json!([h]))
            .execute(pool)
            .await?;
    Ok(r.rows_affected() == 1)
}

// ---- the security log -------------------------------------------------------------------

/// Records a security event (sign-ins, failures, password and two-factor changes).
pub async fn log_event(
    pool: &PgPool,
    user: Option<i64>,
    username: Option<&str>,
    event: &str,
    ci: Option<&ClientInfo>,
    detail: Option<&str>,
) {
    let r = sqlx::query("INSERT INTO auth_events (user_id, username, event, ip, client, detail) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(user)
        .bind(username.map(|u| u.chars().take(64).collect::<String>()))
        .bind(event)
        .bind(ci.and_then(|c| c.ip.clone()))
        .bind(ci.map(|c| c.client.chars().take(120).collect::<String>()))
        .bind(detail)
        .execute(pool)
        .await;
    if let Err(e) = r {
        tracing::warn!("security log: {e}");
    }
    // keep it bounded
    if rand::random::<u8>() == 0 {
        let _ = sqlx::query("DELETE FROM auth_events WHERE at < now() - interval '180 days'")
            .execute(pool)
            .await;
    }
}

// ---- routes ---------------------------------------------------------------------------------

/// `/account/*` (signed in) and the admin's session and security-log routes (nested at /admin).
pub fn router() -> Router<ApiState> {
    Router::new()
        .route("/account/sessions", get(my_sessions))
        .route("/account/sessions/others", delete(sign_out_others))
        .route("/account/sessions/:id", delete(sign_out_one))
        .route("/account/sign-out", post(sign_out))
        .route("/account/password", post(change_password))
        .route(
            "/account/two-factor",
            get(two_factor_state).delete(two_factor_off),
        )
        .route("/account/two-factor/setup", post(two_factor_setup))
        .route("/account/two-factor/enable", post(two_factor_enable))
}

pub fn admin_router() -> Router<ApiState> {
    Router::new()
        .route(
            "/users/:id/sessions",
            get(user_sessions).delete(sign_out_user),
        )
        .route("/security-log", get(security_log))
}

/// id, created, last seen, expires, client, ip, kind
type SessionRow = (
    String,
    DateTime<Utc>,
    DateTime<Utc>,
    DateTime<Utc>,
    String,
    Option<String>,
    String,
);
/// at, user, username, event, ip, client, detail
type EventRow = (
    DateTime<Utc>,
    Option<i64>,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn store(st: &ApiState) -> Result<&Arc<SessionStore>, ApiError> {
    st.tokens
        .sessions()
        .ok_or_else(|| ApiError::unavailable("sessions are not set up on this server"))
}

async fn sessions_of(
    pool: &PgPool,
    user: i64,
    current: Option<&str>,
) -> Result<Vec<Value>, ApiError> {
    let rows: Vec<SessionRow> = sqlx::query_as(
        "SELECT id, created_at, last_seen_at, expires_at, client, ip, kind FROM auth_sessions
         WHERE user_id = $1 AND revoked_at IS NULL AND expires_at > now() AND kind <> 'service'
         ORDER BY last_seen_at DESC LIMIT 200",
    )
    .bind(user)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, created, seen, expires, client, ip, kind)| {
            json!({ "id": id, "createdAt": created, "lastSeenAt": seen, "expiresAt": expires, "client": client, "ip": ip, "kind": kind, "current": Some(id.as_str()) == current })
        })
        .collect())
}

async fn my_sessions(State(st): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        json!({ "items": sessions_of(st.catalog.pool(), a.user, a.session.as_deref()).await? }),
    ))
}

async fn sign_out_one(
    State(st): State<ApiState>,
    a: Authed,
    ci: ClientInfo,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let owner: Option<i64> = sqlx::query_scalar("SELECT user_id FROM auth_sessions WHERE id = $1")
        .bind(&id)
        .fetch_optional(st.catalog.pool())
        .await?;
    if owner != Some(a.user) {
        return Err(ApiError::not_found("no such session"));
    }
    store(&st)?.revoke(&id).await?;
    log_event(
        st.catalog.pool(),
        Some(a.user),
        None,
        "signed_out_device",
        Some(&ci),
        None,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

async fn sign_out_others(
    State(st): State<ApiState>,
    a: Authed,
    ci: ClientInfo,
) -> Result<Json<Value>, ApiError> {
    let n = store(&st)?
        .revoke_user(a.user, a.session.as_deref())
        .await?;
    log_event(
        st.catalog.pool(),
        Some(a.user),
        None,
        "signed_out_others",
        Some(&ci),
        Some(&format!("{n} sessions")),
    )
    .await;
    Ok(Json(json!({ "signedOut": n })))
}

async fn sign_out(
    State(st): State<ApiState>,
    a: Authed,
    ci: ClientInfo,
) -> Result<StatusCode, ApiError> {
    if let (Some(s), Some(sid)) = (st.tokens.sessions(), a.session.as_deref()) {
        s.revoke(sid).await?;
    }
    log_event(
        st.catalog.pool(),
        Some(a.user),
        None,
        "signed_out",
        Some(&ci),
        None,
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PasswordChange {
    current: String,
    new: String,
}

async fn change_password(
    State(st): State<ApiState>,
    a: Authed,
    ci: ClientInfo,
    Json(b): Json<PasswordChange>,
) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let (name, hash): (String, String) =
        sqlx::query_as("SELECT name, password_hash FROM users WHERE id = $1")
            .bind(a.user)
            .fetch_one(pool)
            .await?;
    let key = format!("password:{}", a.user);
    if let Err(wait) = st.login_limiter.check(&key, &name, Instant::now()) {
        return Err(ApiError::too_many_requests(
            &format!("too many wrong passwords; try again in {wait} seconds"),
            wait,
        ));
    }
    if !auth::verify_password(&b.current, &hash) {
        st.login_limiter.failure(&key, &name, Instant::now());
        log_event(
            pool,
            Some(a.user),
            Some(&name),
            "password_change_failed",
            Some(&ci),
            None,
        )
        .await;
        return Err(ApiError::forbidden("the current password is wrong"));
    }
    st.login_limiter.success(&key, &name);
    check_password(&b.new, &name)?;
    let new_hash = auth::hash_password(&b.new).map_err(|e| ApiError::internal(&e.to_string()))?;
    sqlx::query("UPDATE users SET password_hash = $2, password_changed_at = now() WHERE id = $1")
        .bind(a.user)
        .bind(new_hash)
        .execute(pool)
        .await?;
    // everyone who had the old password is out; this device stays
    let n = match st.tokens.sessions() {
        Some(s) => s.revoke_user(a.user, a.session.as_deref()).await?,
        None => 0,
    };
    log_event(
        pool,
        Some(a.user),
        Some(&name),
        "password_changed",
        Some(&ci),
        Some(&format!("{n} other sessions signed out")),
    )
    .await;
    Ok(Json(json!({ "signedOut": n })))
}

async fn two_factor_state(State(st): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    let (on, codes): (bool, Value) =
        sqlx::query_as("SELECT totp_enabled, totp_recovery FROM users WHERE id = $1")
            .bind(a.user)
            .fetch_one(st.catalog.pool())
            .await?;
    Ok(Json(
        json!({ "enabled": on, "recoveryCodesLeft": codes.as_array().map_or(0, |c| c.len()) }),
    ))
}

#[derive(Deserialize)]
struct PasswordOnly {
    password: String,
}

/// Checks the account password (for changes that need it), with the sign-in lockout.
async fn confirm_password(st: &ApiState, user: i64, password: &str) -> Result<String, ApiError> {
    let (name, hash): (String, String) =
        sqlx::query_as("SELECT name, password_hash FROM users WHERE id = $1")
            .bind(user)
            .fetch_one(st.catalog.pool())
            .await?;
    let key = format!("password:{user}");
    if let Err(wait) = st.login_limiter.check(&key, &name, Instant::now()) {
        return Err(ApiError::too_many_requests(
            &format!("too many wrong passwords; try again in {wait} seconds"),
            wait,
        ));
    }
    if !auth::verify_password(password, &hash) {
        st.login_limiter.failure(&key, &name, Instant::now());
        return Err(ApiError::forbidden("the password is wrong"));
    }
    st.login_limiter.success(&key, &name);
    Ok(name)
}

/// Starts setting up two-factor: a new secret (not active until a code from it is confirmed).
async fn two_factor_setup(
    State(st): State<ApiState>,
    a: Authed,
    Json(b): Json<PasswordOnly>,
) -> Result<Json<Value>, ApiError> {
    let name = confirm_password(&st, a.user, &b.password).await?;
    let on: bool = sqlx::query_scalar("SELECT totp_enabled FROM users WHERE id = $1")
        .bind(a.user)
        .fetch_one(st.catalog.pool())
        .await?;
    if on {
        return Err(ApiError::conflict(
            "two-factor sign-in is already on; turn it off first to set up a new authenticator",
        ));
    }
    let secret = new_totp_secret();
    sqlx::query("UPDATE users SET totp_secret = $2 WHERE id = $1")
        .bind(a.user)
        .bind(&secret)
        .execute(st.catalog.pool())
        .await?;
    let issuer = "Tachyon";
    let label = percent_encoding::utf8_percent_encode(
        &format!("{issuer}:{name}"),
        percent_encoding::NON_ALPHANUMERIC,
    )
    .to_string();
    Ok(Json(
        json!({ "secret": secret, "otpauthUrl": format!("otpauth://totp/{label}?secret={secret}&issuer={issuer}&algorithm=SHA1&digits=6&period=30") }),
    ))
}

#[derive(Deserialize)]
struct CodeBody {
    code: String,
}

/// Confirms the authenticator with a code from it; two-factor is on from now. Returns the
/// recovery codes (shown once).
async fn two_factor_enable(
    State(st): State<ApiState>,
    a: Authed,
    ci: ClientInfo,
    Json(b): Json<CodeBody>,
) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let (on, secret): (bool, Option<String>) =
        sqlx::query_as("SELECT totp_enabled, totp_secret FROM users WHERE id = $1")
            .bind(a.user)
            .fetch_one(pool)
            .await?;
    if on {
        return Err(ApiError::conflict("two-factor sign-in is already on"));
    }
    let secret = secret.ok_or_else(|| ApiError::bad_request("start the setup first"))?;
    let Some(step) = totp_check(&secret, &b.code, Utc::now().timestamp(), None) else {
        return Err(ApiError::bad_request(
            "that code is not right; check the authenticator's clock and try the next code",
        ));
    };
    let (codes, hashes) = new_recovery_codes();
    sqlx::query("UPDATE users SET totp_enabled = true, totp_last_step = $2, totp_recovery = $3 WHERE id = $1").bind(a.user).bind(step).bind(json!(hashes)).execute(pool).await?;
    log_event(pool, Some(a.user), None, "two_factor_on", Some(&ci), None).await;
    Ok(Json(json!({ "recoveryCodes": codes })))
}

#[derive(Deserialize)]
struct TwoFactorOff {
    password: String,
    code: String,
}

async fn two_factor_off(
    State(st): State<ApiState>,
    a: Authed,
    ci: ClientInfo,
    Json(b): Json<TwoFactorOff>,
) -> Result<StatusCode, ApiError> {
    confirm_password(&st, a.user, &b.password).await?;
    let pool = st.catalog.pool();
    if !second_factor(pool, a.user, Some(&b.code)).await? {
        return Err(ApiError::forbidden("that code is not right"));
    }
    sqlx::query("UPDATE users SET totp_enabled = false, totp_secret = NULL, totp_recovery = '[]'::jsonb, totp_last_step = NULL WHERE id = $1").bind(a.user).execute(pool).await?;
    log_event(pool, Some(a.user), None, "two_factor_off", Some(&ci), None).await;
    Ok(StatusCode::NO_CONTENT)
}

async fn user_sessions(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        json!({ "items": sessions_of(st.catalog.pool(), id, None).await? }),
    ))
}

async fn sign_out_user(
    State(st): State<ApiState>,
    a: AdminAuthed,
    ci: ClientInfo,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let keep = if id == a.0.user {
        a.0.session.clone()
    } else {
        None
    };
    let n = store(&st)?.revoke_user(id, keep.as_deref()).await?;
    log_event(
        st.catalog.pool(),
        Some(id),
        None,
        "signed_out_by_admin",
        Some(&ci),
        Some(&format!("{n} sessions, by user {}", a.0.user)),
    )
    .await;
    Ok(Json(json!({ "signedOut": n })))
}

async fn security_log(
    State(st): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    let rows: Vec<EventRow> =
        sqlx::query_as("SELECT e.at, e.user_id, COALESCE(e.username, u.name), e.event, e.ip, e.client, e.detail FROM auth_events e LEFT JOIN users u ON u.id = e.user_id ORDER BY e.at DESC LIMIT 500").fetch_all(st.catalog.pool()).await?;
    Ok(Json(json!({
        "items": rows.into_iter().map(|(at, user, name, event, ip, client, detail)| json!({ "at": at, "userId": user.map(|u| u.to_string()), "username": name, "event": event, "ip": ip, "client": client, "detail": detail })).collect::<Vec<_>>()
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totp_matches_the_rfc_6238_vectors() {
        // RFC 6238 appendix B, SHA-1, secret "12345678901234567890"
        let secret = data_encoding::BASE32_NOPAD.encode(b"12345678901234567890");
        for (t, want) in [
            (59, "287082"),
            (1111111109, "081804"),
            (1111111111, "050471"),
            (1234567890, "005924"),
            (2000000000, "279037"),
        ] {
            assert_eq!(totp_code(&secret, t / 30).unwrap(), want, "t={t}");
        }
    }

    #[test]
    fn a_code_is_good_once_and_only_near_its_time() {
        let secret = new_totp_secret();
        let now = 1_800_000_000;
        let code = totp_code(&secret, now / 30).unwrap();
        let step = totp_check(&secret, &code, now, None).expect("current code");
        assert_eq!(
            totp_check(&secret, &code, now, Some(step)),
            None,
            "replayed"
        );
        assert!(
            totp_check(&secret, &code, now + 30, None).is_some(),
            "one step of drift"
        );
        assert_eq!(totp_check(&secret, &code, now + 120, None), None, "too old");
        assert_eq!(totp_check(&secret, "12345", now, None), None);
        assert_eq!(totp_check(&secret, "abcdef", now, None), None);
    }

    #[test]
    fn password_rules() {
        assert!(check_password("short", "joe").is_err());
        assert!(check_password("password123", "joe").is_err(), "common");
        assert!(check_password("aaaaaaaaaaaa", "joe").is_err(), "repetitive");
        assert!(
            check_password("joseph-rocks-2026", "joseph").is_err(),
            "contains the name"
        );
        assert!(check_password(&"x".repeat(300), "joe").is_err(), "too long");
        assert!(check_password("correct horse battery", "joe").is_ok());
    }

    #[test]
    fn recovery_codes_are_distinct_and_hashed() {
        let (codes, hashes) = new_recovery_codes();
        assert_eq!(codes.len(), 10);
        assert_eq!(
            codes.iter().collect::<std::collections::HashSet<_>>().len(),
            10
        );
        assert!(codes.iter().all(|c| c.len() == 14));
        assert_eq!(hashes[0], sha256_hex(&codes[0]));
    }
}
