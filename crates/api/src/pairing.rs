//! A phone signs in the TV. The TV's sign-in screen asks for a short code (`POST /auth/pair/start`)
//! and shows it, with a QR code that holds the server's address and the code. A phone that is
//! already signed in scans it (or the code is typed), asks the server who the TV is
//! (`GET /auth/pair/{code}/info`) and, on a yes, approves it (`POST /auth/pair`). The server then
//! makes a NEW session for the TV, with the TV's own name and address, so it shows under the
//! person's devices and can be signed out from there. The phone's own token is never handed on.
//! The TV picks the session up by asking (`GET /auth/pair/{code}` with its secret), once.
//!
//! The server relays the answer, so it works whether or not the phone and the TV can see each other
//! (the TV already knows the server: it found it on the network, or was given its address).
//! Codes live in memory for ten minutes: a restart just means asking for a new one.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::admin::ClientInfo;
use crate::dto::LoginResponse;
use crate::error::ApiError;
use crate::{ApiState, Authed};

/// How long a code works.
const LIFETIME: Duration = Duration::from_secs(600);
/// Codes waiting at once, and from one address.
const MAX_WAITING: usize = 500;
const MAX_PER_IP: usize = 10;

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/auth/pair/start", post(start))
        .route("/auth/pair", post(approve))
        .route("/auth/pair/:code", get(poll))
        .route("/auth/pair/:code/info", get(info))
}

/// Six letters and digits nobody mixes up when reading them out (no 0/O, 1/I/L).
fn make_code() -> String {
    const A: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    (0..6)
        .map(|_| A[rand::random::<usize>() % A.len()] as char)
        .collect()
}

fn make_secret() -> String {
    (0..32)
        .map(|_| format!("{:x}", rand::random::<u8>() % 16))
        .collect()
}

/// What a person typed or a QR code held, as a code: letters and digits, upper case.
pub(crate) fn norm(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_uppercase()
}

struct Entry {
    secret: String,
    client: ClientInfo,
    expires: Instant,
    approved: Option<LoginResponse>,
}

/// The codes waiting for a phone, and the answers waiting for a TV.
#[derive(Default)]
pub(crate) struct Pairings {
    inner: Mutex<HashMap<String, Entry>>,
}

/// What `take` found.
#[derive(Debug, PartialEq)]
pub(crate) enum Taken {
    Pending,
    Gone,
    Approved(String),
}

impl Pairings {
    fn forget_old(m: &mut HashMap<String, Entry>, now: Instant) {
        m.retain(|_, e| e.expires > now);
    }

    /// A new code for a TV; `None` when too many are waiting (from this address or in all).
    pub(crate) fn start(&self, client: ClientInfo, now: Instant) -> Option<(String, String)> {
        let mut m = self.inner.lock().expect("pairing lock");
        Self::forget_old(&mut m, now);
        let ip = client.ip.clone();
        if m.len() >= MAX_WAITING
            || (ip.is_some() && m.values().filter(|e| e.client.ip == ip).count() >= MAX_PER_IP)
        {
            return None;
        }
        let mut code = make_code();
        while m.contains_key(&code) {
            code = make_code();
        }
        let secret = make_secret();
        m.insert(
            code.clone(),
            Entry {
                secret: secret.clone(),
                client,
                expires: now + LIFETIME,
                approved: None,
            },
        );
        Some((code, secret))
    }

    /// The name of the TV behind a code that still waits for a phone.
    pub(crate) fn waiting(&self, code: &str, now: Instant) -> Option<String> {
        let mut m = self.inner.lock().expect("pairing lock");
        Self::forget_old(&mut m, now);
        m.get(&norm(code))
            .filter(|e| e.approved.is_none())
            .map(|e| e.client.client.clone())
    }

    /// Who the new session is for (the TV's own name and address), when the code still waits.
    pub(crate) fn client_of(&self, code: &str, now: Instant) -> Option<ClientInfo> {
        let mut m = self.inner.lock().expect("pairing lock");
        Self::forget_old(&mut m, now);
        m.get(&norm(code))
            .filter(|e| e.approved.is_none())
            .map(|e| e.client.clone())
    }

    /// Hands the TV its sign-in. False when the code ran out or was already approved.
    pub(crate) fn approve(&self, code: &str, login: LoginResponse, now: Instant) -> bool {
        let mut m = self.inner.lock().expect("pairing lock");
        Self::forget_old(&mut m, now);
        match m.get_mut(&norm(code)) {
            Some(e) if e.approved.is_none() => {
                e.approved = Some(login);
                true
            }
            _ => false,
        }
    }

    /// The TV asking. The answer is given once; a wrong secret is the same as no such code.
    pub(crate) fn take(
        &self,
        code: &str,
        secret: &str,
        now: Instant,
    ) -> (Taken, Option<LoginResponse>) {
        let mut m = self.inner.lock().expect("pairing lock");
        Self::forget_old(&mut m, now);
        let code = norm(code);
        match m.get(&code) {
            Some(e) if e.secret == secret => {
                if e.approved.is_some() {
                    let e = m.remove(&code).expect("just seen");
                    (Taken::Approved(code), e.approved)
                } else {
                    (Taken::Pending, None)
                }
            }
            _ => (Taken::Gone, None),
        }
    }
}

static PAIRINGS: LazyLock<Pairings> = LazyLock::new(Pairings::default);

/// The TV asks for a code. Anyone may (the TV isn't signed in), so the number waiting is capped.
async fn start(ci: ClientInfo) -> Result<Json<Value>, ApiError> {
    let (code, secret) = PAIRINGS.start(ci, Instant::now()).ok_or_else(|| {
        ApiError::too_many_requests(
            "too many sign-in codes waiting; try again in a few minutes",
            60,
        )
    })?;
    Ok(Json(
        json!({ "code": code, "secret": secret, "expiresIn": LIFETIME.as_secs() }),
    ))
}

#[derive(Deserialize)]
struct Secret {
    secret: String,
}

/// The TV asking whether a phone has said yes.
async fn poll(Path(code): Path<String>, Query(q): Query<Secret>) -> Result<Json<Value>, ApiError> {
    match PAIRINGS.take(&code, &q.secret, Instant::now()) {
        (Taken::Approved(_), Some(login)) => {
            Ok(Json(json!({ "status": "approved", "login": login })))
        }
        (Taken::Pending, _) => Ok(Json(json!({ "status": "pending" }))),
        _ => Err(ApiError::not_found("this code ran out; ask for a new one")),
    }
}

/// The phone asking who is behind a code, before asking the person.
async fn info(
    State(st): State<ApiState>,
    ci: ClientInfo,
    _a: Authed,
    Path(code): Path<String>,
) -> Result<Json<Value>, ApiError> {
    guard(&st, &ci)?;
    match PAIRINGS.waiting(&code, Instant::now()) {
        Some(device) => Ok(Json(json!({ "valid": true, "device": device }))),
        None => {
            fail(&st, &ci);
            Err(ApiError::not_found(
                "this code ran out or is wrong; check it on the TV",
            ))
        }
    }
}

#[derive(Deserialize)]
struct Approve {
    code: String,
}

/// A signed-in phone says yes: the TV gets a session of its own.
async fn approve(
    State(st): State<ApiState>,
    ci: ClientInfo,
    a: Authed,
    Json(b): Json<Approve>,
) -> Result<Json<Value>, ApiError> {
    guard(&st, &ci)?;
    let now = Instant::now();
    let Some(tv) = PAIRINGS.client_of(&b.code, now) else {
        fail(&st, &ci);
        return Err(ApiError::not_found(
            "this code ran out or is wrong; check it on the TV",
        ));
    };
    // A session made for the TV (its name, its address) on the profile the phone is using, never the phone's own token.
    let login = crate::issue_login_for(&st, a.user, Some(a.profile.0), Some(&tv)).await?;
    if !PAIRINGS.approve(&b.code, login, now) {
        return Err(ApiError::conflict("someone already answered this code"));
    }
    crate::accounts::log_event(
        st.catalog.pool(),
        Some(a.user),
        None,
        "paired_device",
        Some(&ci),
        Some(&tv.client),
    )
    .await;
    Ok(Json(json!({ "ok": true, "device": tv.client })))
}

/// Codes are short, so guessing them is slowed like sign-in is.
fn guard(st: &ApiState, ci: &ClientInfo) -> Result<(), ApiError> {
    let ip = ci.ip.clone().unwrap_or_else(|| "unknown".into());
    st.login_limiter()
        .check(&format!("pair:{ip}"), "pair", Instant::now())
        .map_err(|wait| {
            ApiError::too_many_requests(
                &format!("too many wrong codes; try again in {wait} seconds"),
                wait,
            )
        })
}

fn fail(st: &ApiState, ci: &ClientInfo) {
    let ip = ci.ip.clone().unwrap_or_else(|| "unknown".into());
    st.login_limiter()
        .failure(&format!("pair:{ip}"), "pair", Instant::now());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tv(ip: &str) -> ClientInfo {
        ClientInfo {
            client: "Apple TV".into(),
            ip: Some(ip.into()),
            ..Default::default()
        }
    }

    fn login() -> LoginResponse {
        serde_json::from_value(json!({
            "token": "t",
            "user": { "id": "1", "name": "a", "admin": false },
            "profiles": []
        }))
        .expect("login")
    }

    #[test]
    fn codes_are_six_unambiguous_characters_and_typing_them_loosely_works() {
        for _ in 0..50 {
            let c = make_code();
            assert_eq!(c.len(), 6);
            assert!(c
                .bytes()
                .all(|b| b"ABCDEFGHJKMNPQRSTUVWXYZ23456789".contains(&b)));
        }
        assert_eq!(norm(" ab-c d2 "), "ABCD2");
    }

    #[test]
    fn a_tv_waits_a_phone_says_yes_and_the_tv_gets_the_answer_once() {
        let p = Pairings::default();
        let now = Instant::now();
        let (code, secret) = p.start(tv("10.0.0.5"), now).expect("code");
        assert_eq!(p.take(&code, &secret, now).0, Taken::Pending);
        assert_eq!(
            p.waiting(&code.to_lowercase(), now).as_deref(),
            Some("Apple TV")
        );
        assert_eq!(
            p.client_of(&code, now).and_then(|c| c.ip).as_deref(),
            Some("10.0.0.5")
        );
        assert!(p.approve(&code, login(), now));
        // answered: no second yes, and no longer "waiting"
        assert!(!p.approve(&code, login(), now));
        assert!(p.waiting(&code, now).is_none());
        let (t, l) = p.take(&code, &secret, now);
        assert!(matches!(t, Taken::Approved(_)));
        assert_eq!(l.expect("login").token, "t");
        // given once
        assert_eq!(p.take(&code, &secret, now).0, Taken::Gone);
    }

    #[test]
    fn a_wrong_secret_learns_nothing_and_old_codes_are_forgotten() {
        let p = Pairings::default();
        let now = Instant::now();
        let (code, secret) = p.start(tv("10.0.0.5"), now).expect("code");
        assert!(p.approve(&code, login(), now));
        assert_eq!(p.take(&code, "nope", now).0, Taken::Gone);
        // still there for the real TV
        let later = now + LIFETIME + Duration::from_secs(1);
        assert_eq!(p.take(&code, &secret, later).0, Taken::Gone);
        assert!(p.waiting(&code, later).is_none());
        assert!(!p.approve(&code, login(), later));
    }

    #[test]
    fn one_address_cannot_fill_the_table() {
        let p = Pairings::default();
        let now = Instant::now();
        for _ in 0..MAX_PER_IP {
            assert!(p.start(tv("10.0.0.5"), now).is_some());
        }
        assert!(p.start(tv("10.0.0.5"), now).is_none());
        assert!(p.start(tv("10.0.0.6"), now).is_some());
        // codes that ran out free the room
        assert!(p
            .start(tv("10.0.0.5"), now + LIFETIME + Duration::from_secs(1))
            .is_some());
    }
}
