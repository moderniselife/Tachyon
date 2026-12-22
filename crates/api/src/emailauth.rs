//! Email on an account, and signing in by email.
//!
//! A person (or an admin) adds an address; the server mails a link to it and only uses the address
//! once that link is opened. Passwords stay optional: an account can be made without one (its hash
//! is `!`, which no password matches). With the `email_signin_enabled` setting on, anyone can ask
//! for a sign-in link by typing a confirmed address; the link works once and for 15 minutes.
//!
//! Links hold a random token; only its SHA-256 is stored (`email_tokens`). What the server answers
//! never depends on whether an address has an account, so addresses can't be probed. Sending goes
//! through the sign-in relay when this server has one (the relay mails the link, see `relay`), else through
//! [`Mailer`]; until a real one is plugged in (`ApiState::with_mailer`), [`LogMailer`] sends nothing and only
//! notes that it would have.

use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::accounts::{log_event, sha256_hex};
use crate::admin::{AdminAuthed, ClientInfo};
use crate::dto::LoginResponse;
use crate::error::ApiError;
use crate::{issue_login, ApiState, Authed};

/// How long a sign-in link works, and a confirmation link.
const SIGN_IN_MINUTES: i64 = 15;
const CONFIRM_HOURS: i64 = 24;
/// Confirmation mails one account may ask for in an hour.
const CONFIRMS_PER_HOUR: i64 = 5;

/// Sends the mail. `to` is the address, `text` the plain-text body (it holds the link).
#[async_trait]
pub trait Mailer: Send + Sync {
    async fn send(&self, to: &str, subject: &str, text: &str) -> Result<(), String>;
}

/// The stand-in until real sending is set up: sends nothing, and says so in the log without the
/// address or the link.
pub struct LogMailer;

#[async_trait]
impl Mailer for LogMailer {
    async fn send(&self, _to: &str, subject: &str, _text: &str) -> Result<(), String> {
        tracing::warn!(%subject, "email sending is not set up: nothing was sent");
        Ok(())
    }
}

pub(crate) fn default_mailer() -> Arc<dyn Mailer> {
    Arc::new(LogMailer)
}

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route(
            "/me/email",
            get(my_email).put(set_my_email).delete(clear_my_email),
        )
        .route(
            "/admin/users/:id/email",
            get(users_email)
                .put(set_users_email)
                .delete(clear_users_email),
        )
        .route("/auth/email", get(status))
        .route("/auth/email/confirm", post(confirm))
        .route("/auth/email/link", post(send_link))
        .route("/auth/email/redeem", post(redeem))
}

/// An address as it is compared: trimmed and lower case. Checked loosely (one `@`, a dot after
/// it, no spaces); the link in the mail is the real proof.
pub fn normalise(email: &str) -> Result<String, ApiError> {
    let e = email.trim().to_lowercase();
    let ok = e.len() <= 254
        && !e.contains(char::is_whitespace)
        && e.split_once('@').is_some_and(|(l, d)| {
            !l.is_empty()
                && d.contains('.')
                && !d.starts_with('.')
                && !d.ends_with('.')
                && !d.contains('@')
        });
    if ok {
        Ok(e)
    } else {
        Err(ApiError::bad_request(
            "that does not look like an email address",
        ))
    }
}

fn new_token() -> String {
    (0..32)
        .map(|_| format!("{:02x}", rand::random::<u8>()))
        .collect()
}

async fn enabled(st: &ApiState) -> bool {
    crate::admin::setting(&st.catalog, "email_signin_enabled")
        .await
        .as_bool()
        .unwrap_or(false)
}

/// The address the links in the mail start with: the public URL saved in the admin panel, else the config file's.
async fn link_base(st: &ApiState) -> Option<String> {
    st.public_url()
        .await
        .map(|u| u.trim_end_matches('/').to_owned())
        .filter(|u| !u.is_empty())
}

async fn server_name(st: &ApiState) -> String {
    crate::admin::setting(&st.catalog, "server_name")
        .await
        .as_str()
        .unwrap_or("Tachyon")
        .to_owned()
}

/// Makes a token of `kind` for `email` and returns the token itself (only its hash is kept).
async fn make_token(
    st: &ApiState,
    user: i64,
    kind: &str,
    email: &str,
    minutes: i64,
) -> Result<String, ApiError> {
    let token = new_token();
    sqlx::query("INSERT INTO email_tokens (user_id, kind, email, token_hash, expires_at) VALUES ($1, $2, $3, $4, now() + make_interval(mins => $5::int))")
        .bind(user)
        .bind(kind)
        .bind(email)
        .bind(sha256_hex(&token))
        .bind(minutes as i32)
        .execute(st.catalog.pool())
        .await?;
    Ok(token)
}

/// Asks `email` to confirm itself for `user`.
pub(crate) async fn ask_to_confirm(st: &ApiState, user: i64, email: &str) -> Result<(), ApiError> {
    start_confirm(st, user, email).await
}

async fn start_confirm(st: &ApiState, user: i64, email: &str) -> Result<(), ApiError> {
    let email = normalise(email)?;
    let base = link_base(st).await.ok_or_else(|| {
        ApiError::unavailable("set this server's public address (public_url) before adding emails: the link in the mail needs it")
    })?;
    let recent: i64 = sqlx::query_scalar("SELECT count(*) FROM email_tokens WHERE user_id = $1 AND kind = 'confirm' AND created_at > now() - interval '1 hour'")
        .bind(user)
        .fetch_one(st.catalog.pool())
        .await?;
    if recent >= CONFIRMS_PER_HOUR {
        return Err(ApiError::too_many_requests(
            "too many confirmation emails; try again in an hour",
            3600,
        ));
    }
    // an older, unused confirmation for this account no longer works
    sqlx::query("UPDATE email_tokens SET used_at = now() WHERE user_id = $1 AND kind = 'confirm' AND used_at IS NULL")
        .bind(user)
        .execute(st.catalog.pool())
        .await?;
    let token = make_token(st, user, "confirm", &email, CONFIRM_HOURS * 60).await?;
    let name = server_name(st).await;
    let text = format!(
        "Someone asked to use this address to sign in to {name}.\n\nTo confirm it, open:\n{base}/confirm-email?token={token}\n\nThe link works once, for {CONFIRM_HOURS} hours. If this was not you, ignore this email.\n"
    );
    st.mailer
        .send(&email, &format!("Confirm your email for {name}"), &text)
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, "sending the confirmation email failed");
            ApiError::unavailable("the email could not be sent; try again later")
        })
}

async fn email_json(st: &ApiState, user: i64) -> Result<Value, ApiError> {
    let row: Option<(Option<String>, bool)> =
        sqlx::query_as("SELECT email, email_confirmed_at IS NOT NULL FROM users WHERE id = $1")
            .bind(user)
            .fetch_optional(st.catalog.pool())
            .await?;
    let (email, confirmed) = row.unwrap_or((None, false));
    let pending: Option<String> = sqlx::query_scalar("SELECT email FROM email_tokens WHERE user_id = $1 AND kind = 'confirm' AND used_at IS NULL AND expires_at > now() ORDER BY id DESC LIMIT 1")
        .bind(user)
        .fetch_optional(st.catalog.pool())
        .await?;
    Ok(json!({
        "email": email,
        "confirmed": confirmed,
        "pending": pending,
        "signInEnabled": enabled(st).await,
    }))
}

async fn my_email(State(st): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    Ok(Json(email_json(&st, a.user).await?))
}

#[derive(Deserialize)]
struct EmailBody {
    email: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinkBody {
    email: String,
    /// A TV's sign-in code: opening the link also signs that TV in (the page approves it).
    #[serde(default)]
    pair_code: Option<String>,
}

async fn set_my_email(
    State(st): State<ApiState>,
    a: Authed,
    Json(b): Json<EmailBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    start_confirm(&st, a.user, &b.email).await?;
    Ok((StatusCode::ACCEPTED, Json(email_json(&st, a.user).await?)))
}

async fn clear(st: &ApiState, user: i64) -> Result<(), ApiError> {
    let old: Option<String> = sqlx::query_scalar(
        "SELECT lower(email) FROM users WHERE id = $1 AND email_confirmed_at IS NOT NULL",
    )
    .bind(user)
    .fetch_optional(st.catalog.pool())
    .await?
    .flatten();
    sqlx::query("UPDATE users SET email = NULL, email_confirmed_at = NULL WHERE id = $1")
        .bind(user)
        .execute(st.catalog.pool())
        .await?;
    sqlx::query("UPDATE email_tokens SET used_at = now() WHERE user_id = $1 AND used_at IS NULL")
        .bind(user)
        .execute(st.catalog.pool())
        .await?;
    if let Some(old) = old {
        crate::relay::removed(st, &old).await;
    }
    Ok(())
}

async fn clear_my_email(State(st): State<ApiState>, a: Authed) -> Result<StatusCode, ApiError> {
    // someone with no password can't take away the only way they sign in
    let hash: Option<String> = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1")
        .bind(a.user)
        .fetch_optional(st.catalog.pool())
        .await?;
    if hash.as_deref() == Some("!") {
        return Err(ApiError::conflict("this account has no password: set one before removing the email, or you could not sign in"));
    }
    clear(&st, a.user).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn users_email(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    exists(&st, id).await?;
    Ok(Json(email_json(&st, id).await?))
}

async fn set_users_email(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<i64>,
    Json(b): Json<EmailBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    exists(&st, id).await?;
    start_confirm(&st, id, &b.email).await?;
    Ok((StatusCode::ACCEPTED, Json(email_json(&st, id).await?)))
}

async fn clear_users_email(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    exists(&st, id).await?;
    clear(&st, id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn exists(st: &ApiState, id: i64) -> Result<(), ApiError> {
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM users WHERE id = $1")
        .bind(id)
        .fetch_one(st.catalog.pool())
        .await?;
    if n == 0 {
        return Err(ApiError::not_found("no such user"));
    }
    Ok(())
}

/// Public: is email sign-in on? (The apps show "Email me a sign-in link" only when it is.)
async fn status(State(st): State<ApiState>) -> Json<Value> {
    // relayUrl: where a TV's QR code can send a phone to type an email (only once this server is registered there)
    let relay = if enabled(&st).await {
        crate::relay::public_url(&st).await
    } else {
        None
    };
    Json(json!({ "enabled": enabled(&st).await, "relayUrl": relay }))
}

#[derive(Deserialize)]
struct TokenBody {
    token: String,
    #[serde(default)]
    code: Option<String>,
}

/// Public: the link in the confirmation mail. The address is the account's from now on.
async fn confirm(
    State(st): State<ApiState>,
    ci: ClientInfo,
    Json(b): Json<TokenBody>,
) -> Result<Json<Value>, ApiError> {
    limit(&st, &ci, "email-confirm")?;
    let row: Option<(i64, String)> = sqlx::query_as("UPDATE email_tokens SET used_at = now() WHERE token_hash = $1 AND kind = 'confirm' AND used_at IS NULL AND expires_at > now() RETURNING user_id, email")
        .bind(sha256_hex(b.token.trim()))
        .fetch_optional(st.catalog.pool())
        .await?;
    let Some((user, email)) = row else {
        strike(&st, &ci, "email-confirm");
        return Err(ApiError::bad_request(
            "this link has already been used or has expired: ask for a new one",
        ));
    };
    let old: Option<String> = sqlx::query_scalar(
        "SELECT lower(email) FROM users WHERE id = $1 AND email_confirmed_at IS NOT NULL",
    )
    .bind(user)
    .fetch_optional(st.catalog.pool())
    .await?
    .flatten();
    sqlx::query("UPDATE users SET email = $2, email_confirmed_at = now() WHERE id = $1")
        .bind(user)
        .bind(&email)
        .execute(st.catalog.pool())
        .await
        .map_err(|e| match &e {
            sqlx::Error::Database(d) if d.is_unique_violation() => {
                ApiError::conflict("another account already uses that address")
            }
            _ => e.into(),
        })?;
    if let Some(old) = old.filter(|o| *o != email) {
        crate::relay::removed(&st, &old).await;
    }
    crate::relay::registered(&st, &email).await;
    log_event(
        st.catalog.pool(),
        Some(user),
        None,
        "email_confirmed",
        Some(&ci),
        None,
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

fn limit(st: &ApiState, ci: &ClientInfo, what: &str) -> Result<(), ApiError> {
    let ip = ci.ip.clone().unwrap_or_else(|| "unknown".into());
    st.login_limiter()
        .check(&format!("{what}:{ip}"), what, Instant::now())
        .map_err(|wait| {
            ApiError::too_many_requests(
                &format!("too many tries; try again in {wait} seconds"),
                wait,
            )
        })
}

fn strike(st: &ApiState, ci: &ClientInfo, what: &str) {
    let ip = ci.ip.clone().unwrap_or_else(|| "unknown".into());
    st.login_limiter()
        .failure(&format!("{what}:{ip}"), what, Instant::now());
}

/// Public: "email me a sign-in link". The answer is the same whether or not the address has an
/// account, and whether or not email sign-in is on, so nothing can be learned from it.
async fn send_link(
    State(st): State<ApiState>,
    ci: ClientInfo,
    headers: axum::http::HeaderMap,
    Json(b): Json<LinkBody>,
) -> Result<Json<Value>, ApiError> {
    let same = || {
        Json(
            json!({ "ok": true, "message": "If that email has an account, a link is on its way." }),
        )
    };
    let email = normalise(&b.email)?;
    // Asks the relay passes on all come from the relay's address, which the relay already limits per person: count them
    // per email here instead, or one busy hour would lock everyone out. (The header can be faked; then the per-email
    // limits below still hold, and nothing is sent to an address that has no confirmed account.)
    let ci = if headers.contains_key("x-tachyon-relay") {
        ClientInfo {
            ip: Some(format!("relay:{}", sha256_hex(&email))),
            ..ci
        }
    } else {
        ci
    };
    // every ask counts, per address and per email, so this can't be used to fill an inbox
    limit(&st, &ci, "email-link")?;
    strike(&st, &ci, "email-link");
    let ip = ci.ip.clone().unwrap_or_else(|| "unknown".into());
    let per_email = format!("email-to:{}", sha256_hex(&email));
    if let Err(wait) = st.login_limiter().check(&ip, &per_email, Instant::now()) {
        let _ = wait;
        return Ok(same());
    }
    st.login_limiter().failure(&ip, &per_email, Instant::now());
    let recent: i64 = sqlx::query_scalar("SELECT count(*) FROM email_tokens WHERE email = $1 AND kind = 'sign_in' AND created_at > now() - interval '1 hour'")
        .bind(&email)
        .fetch_one(st.catalog.pool())
        .await?;
    if !enabled(&st).await || recent >= 5 {
        return Ok(same());
    }
    let user: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM users WHERE lower(email) = $1 AND email_confirmed_at IS NOT NULL",
    )
    .bind(&email)
    .fetch_optional(st.catalog.pool())
    .await?;
    let (Some(user), Some(base)) = (user, link_base(&st).await) else {
        return Ok(same());
    };
    // only the newest link works
    sqlx::query("UPDATE email_tokens SET used_at = now() WHERE user_id = $1 AND kind = 'sign_in' AND used_at IS NULL")
        .bind(user)
        .execute(st.catalog.pool())
        .await?;
    let token = make_token(&st, user, "sign_in", &email, SIGN_IN_MINUTES).await?;
    let name = server_name(&st).await;
    let pair = b
        .pair_code
        .as_deref()
        .map(crate::pairing::norm)
        .filter(|c| c.len() == 6)
        .map(|c| format!("&pair={c}"))
        .unwrap_or_default();
    let link = format!("{base}/email-sign-in?token={token}{pair}");
    let text = format!(
        "Open this link to sign in to {name}:\n{link}\n\nIt works once, for {SIGN_IN_MINUTES} minutes. If you did not ask for it, ignore this email: nobody can sign in without it.\n"
    );
    log_event(
        st.catalog.pool(),
        Some(user),
        None,
        "email_link_sent",
        Some(&ci),
        None,
    )
    .await;
    // With a relay the relay sends it (in the background, so how long it takes says nothing about the address);
    // without one, this server's own sender does.
    if crate::relay::in_use(&st).await {
        let (st, to) = (st.clone(), email.clone());
        tokio::spawn(async move {
            if let Err(e) = crate::relay::deliver(&st, &to, &name, &link).await {
                tracing::warn!(error = %e, "handing the sign-in link to the relay failed");
            }
        });
    } else if let Err(e) = st
        .mailer
        .send(&email, &format!("Sign in to {name}"), &text)
        .await
    {
        // the same answer either way, or a failure would tell the asker the address exists
        tracing::warn!(error = %e, "sending the sign-in email failed");
    }
    Ok(same())
}

/// Public: the link in the sign-in mail. Single use; an account with two-factor still needs its code.
async fn redeem(
    State(st): State<ApiState>,
    ci: ClientInfo,
    Json(b): Json<TokenBody>,
) -> Result<Json<LoginResponse>, ApiError> {
    limit(&st, &ci, "email-redeem")?;
    let hash = sha256_hex(b.token.trim());
    let pool = st.catalog.pool();
    let row: Option<(i64,)> = sqlx::query_as("SELECT user_id FROM email_tokens WHERE token_hash = $1 AND kind = 'sign_in' AND used_at IS NULL AND expires_at > now()")
        .bind(&hash)
        .fetch_optional(pool)
        .await?;
    let Some((user,)) = row else {
        strike(&st, &ci, "email-redeem");
        return Err(ApiError::unauthorized(
            "this link has already been used or has expired: ask for a new one",
        ));
    };
    // two-factor first, without using the link up: a missing code is not a failure
    if !crate::accounts::second_factor(pool, user, b.code.as_deref()).await? {
        if b.code.as_deref().is_some_and(|x| !x.trim().is_empty()) {
            strike(&st, &ci, "email-redeem");
            return Err(ApiError::unauthorized("that code is not right"));
        }
        return Err(ApiError::two_factor_required());
    }
    // used up exactly once, even by two requests at the same moment
    let used = sqlx::query("UPDATE email_tokens SET used_at = now() WHERE token_hash = $1 AND used_at IS NULL AND expires_at > now()")
        .bind(&hash)
        .execute(pool)
        .await?;
    if used.rows_affected() != 1 {
        return Err(ApiError::unauthorized(
            "this link has already been used or has expired: ask for a new one",
        ));
    }
    log_event(pool, Some(user), None, "sign_in_email", Some(&ci), None).await;
    Ok(Json(issue_login(&st, user, Some(&ci)).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_compared_trimmed_and_lower_case() {
        assert_eq!(normalise("  Amy@Example.COM ").unwrap(), "amy@example.com");
    }

    #[test]
    fn things_that_are_not_addresses_are_refused() {
        for bad in [
            "",
            "amy",
            "amy@",
            "@example.com",
            "amy@example",
            "a b@example.com",
            "a@@example.com",
            "a@.com",
        ] {
            assert!(normalise(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn tokens_are_long_and_different() {
        let (a, b) = (new_token(), new_token());
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
    }
}
