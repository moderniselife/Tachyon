//! Email on an account and signing in by email, against a real Postgres (`TACHYON_TEST_DATABASE_URL`;
//! skipped with a note when unset or unreachable): the address counts only after its link is opened,
//! sign-in links work once, expire, and say nothing about which addresses have accounts.

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::accounts::SessionStore;
use tachyon_api::emailauth::Mailer;
use tachyon_api::remote::RemoteConfig;
use tachyon_api::{auth::Tokens, router, ApiState, MediaHooks};
use tachyon_catalog::*;
use tower::ServiceExt;

static N: AtomicU32 = AtomicU32::new(0);

struct Hooks;
impl MediaHooks for Hooks {
    fn is_ready(&self, _source: &str, _path: &str) -> bool {
        false
    }
}

/// Keeps what would have been sent: (to, subject, text).
#[derive(Default)]
struct Outbox(std::sync::Mutex<Vec<(String, String, String)>>);

#[async_trait::async_trait]
impl Mailer for Outbox {
    async fn send(&self, to: &str, subject: &str, text: &str) -> std::result::Result<(), String> {
        self.0
            .lock()
            .unwrap()
            .push((to.into(), subject.into(), text.into()));
        Ok(())
    }
}

struct T {
    state: ApiState,
    mail: Arc<Outbox>,
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
}

/// Requests from this address are the relay's (they carry its header).
const RELAY_IP: &str = "198.51.100.200";
const PW: &str = "correct horse battery";

impl T {
    async fn new() -> Option<Self> {
        Self::with_config_url(Some("https://tachyon.example.org")).await
    }

    /// `config_url` is the public_url in the config file (None: not set there).
    async fn with_config_url(config_url: Option<&str>) -> Option<Self> {
        let url = match std::env::var("TACHYON_TEST_DATABASE_URL") {
            Ok(u) if !u.is_empty() => u,
            _ => {
                eprintln!("SKIP: TACHYON_TEST_DATABASE_URL not set");
                return None;
            }
        };
        let opts = PgConnectOptions::from_str(&url).unwrap();
        let admin = match PgPoolOptions::new()
            .max_connections(2)
            .connect_with(opts.clone())
            .await
        {
            Ok(p) => p,
            Err(e) => {
                eprintln!("SKIP: {e}");
                return None;
            }
        };
        let name = format!(
            "tachyon_email_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        );
        sqlx::query(&format!("CREATE DATABASE {name}"))
            .execute(&admin)
            .await
            .unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(8)
            .connect_with(opts.database(&name))
            .await
            .unwrap();
        let cat = Catalog::from_pool(pool);
        cat.migrate().await.unwrap();
        let tokens = Tokens::new(b"test-key".to_vec(), 3600)
            .with_sessions(SessionStore::new(cat.pool().clone()));
        let mail = Arc::new(Outbox::default());
        let state = ApiState::new(cat.clone(), tokens.clone(), Arc::new(Hooks))
            .with_remote(RemoteConfig {
                public_url: config_url.map(str::to_owned),
                ..Default::default()
            })
            .with_mailer(mail.clone());
        Some(Self {
            state: state.clone(),
            mail,
            app: Router::new().nest("/api/v1", router(state)),
            cat,
            admin,
            name,
        })
    }

    async fn finish(self) {
        self.cat.pool().close().await;
        let _ = sqlx::query(&format!(
            "DROP DATABASE IF EXISTS {} WITH (FORCE)",
            self.name
        ))
        .execute(&self.admin)
        .await;
    }

    async fn call(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        self.call_from(method, path, token, body, "203.0.113.9")
            .await
    }

    async fn call_from(
        &self,
        method: &str,
        path: &str,
        token: Option<&str>,
        body: Option<Value>,
        ip: &str,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        req = req.header("x-forwarded-for", ip);
        if ip == RELAY_IP {
            req = req.header("x-tachyon-relay", "1");
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            if bytes.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice(&bytes).unwrap_or(Value::Null)
            },
        )
    }

    async fn setup(&self) -> String {
        let (s, v) = self
            .call(
                "POST",
                "/auth/setup",
                None,
                Some(json!({"username": "joe", "password": PW})),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["token"].as_str().unwrap().to_owned()
    }

    async fn login(&self, user: &str, pw: &str, code: Option<&str>) -> (StatusCode, Value) {
        let mut body = json!({"username": user, "password": pw});
        if let Some(c) = code {
            body["code"] = json!(c);
        }
        self.call("POST", "/auth/login", None, Some(body)).await
    }

    async fn make_user(&self, admin: &str, name: &str) -> (String, String) {
        let (s, v) = self
            .call(
                "POST",
                "/admin/users",
                Some(admin),
                Some(json!({"name": name, "password": PW})),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        let id = v["id"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| v["id"].to_string());
        let (s, v) = self.login(name, PW, None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        (id, v["token"].as_str().unwrap().to_owned())
    }
}

impl T {
    /// The last mail's link token, and how many were sent.
    fn last_token(&self) -> (String, usize) {
        let m = self.mail.0.lock().unwrap();
        let text = &m.last().expect("a mail was sent").2;
        let at = text.find("token=").expect("a link") + 6;
        (
            text[at..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric())
                .collect(),
            m.len(),
        )
    }

    async fn turn_on(&self, admin: &str) {
        let (s, v) = self
            .call(
                "PUT",
                "/admin/settings",
                Some(admin),
                Some(json!({ "email_signin_enabled": true })),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }

    /// Adds `email` to the signed-in person and opens the link in the mail.
    async fn add_email(&self, token: &str, email: &str) {
        let (s, v) = self
            .call(
                "PUT",
                "/me/email",
                Some(token),
                Some(json!({ "email": email })),
            )
            .await;
        assert_eq!(s, StatusCode::ACCEPTED, "{v}");
        let (tok, _) = self.last_token();
        let (s, v) = self
            .call(
                "POST",
                "/auth/email/confirm",
                None,
                Some(json!({ "token": tok })),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
}

#[tokio::test]
async fn an_address_counts_only_after_its_link_is_opened_and_only_once() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    let (s, v) = t
        .call(
            "PUT",
            "/me/email",
            Some(&admin),
            Some(json!({ "email": "not an address" })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let (s, v) = t
        .call(
            "PUT",
            "/me/email",
            Some(&admin),
            Some(json!({ "email": " Joe@Example.com " })),
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    assert_eq!(v["pending"], "joe@example.com");
    assert_eq!(v["confirmed"], false);
    assert!(v["email"].is_null());
    let (token, sent) = t.last_token();
    assert_eq!(sent, 1);
    assert_eq!(t.mail.0.lock().unwrap()[0].0, "joe@example.com");
    // the database keeps a hash, never the link's token
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM email_tokens WHERE token_hash = $1")
        .bind(&token)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(stored, 0);
    // a wrong token does nothing
    let (s, _) = t
        .call(
            "POST",
            "/auth/email/confirm",
            None,
            Some(json!({ "token": "nope" })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = t
        .call(
            "POST",
            "/auth/email/confirm",
            None,
            Some(json!({ "token": token })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (_, v) = t.call("GET", "/me/email", Some(&admin), None).await;
    assert_eq!(v["email"], "joe@example.com");
    assert_eq!(v["confirmed"], true);
    // the link works once
    let (s, _) = t
        .call(
            "POST",
            "/auth/email/confirm",
            None,
            Some(json!({ "token": token })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // another account cannot take the same address
    let (_, amy) = t.make_user(&admin, "amy").await;
    let (s, _) = t
        .call(
            "PUT",
            "/me/email",
            Some(&amy),
            Some(json!({ "email": "JOE@example.com" })),
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let (tok, _) = t.last_token();
    let (s, _) = t
        .call(
            "POST",
            "/auth/email/confirm",
            None,
            Some(json!({ "token": tok })),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    t.finish().await;
}

#[tokio::test]
async fn a_sign_in_link_works_once_and_gives_a_session_of_its_own() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    t.add_email(&admin, "joe@example.com").await;
    // off by default: the same answer, and nothing is sent
    let before = t.mail.0.lock().unwrap().len();
    let (s, v) = t
        .call(
            "POST",
            "/auth/email/link",
            None,
            Some(json!({ "email": "joe@example.com" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(t.mail.0.lock().unwrap().len(), before);
    let (_, v) = t.call("GET", "/auth/email", None, None).await;
    assert_eq!(v["enabled"], false);
    t.turn_on(&admin).await;
    let (_, v) = t.call("GET", "/auth/email", None, None).await;
    assert_eq!(v["enabled"], true);

    let (s, ask_known) = t
        .call(
            "POST",
            "/auth/email/link",
            None,
            Some(json!({ "email": "Joe@Example.com" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (token, sent) = t.last_token();
    assert_eq!(sent, before + 1);
    // an address nobody has gets the very same answer, and no mail
    let (s, ask_unknown) = t
        .call(
            "POST",
            "/auth/email/link",
            None,
            Some(json!({ "email": "nobody@example.com" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(ask_known, ask_unknown);
    assert_eq!(t.mail.0.lock().unwrap().len(), before + 1);

    let (s, v) = t
        .call(
            "POST",
            "/auth/email/redeem",
            None,
            Some(json!({ "token": token })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let new_token = v["token"].as_str().unwrap().to_owned();
    assert_ne!(new_token, admin);
    let (s, _) = t.call("GET", "/me/email", Some(&new_token), None).await;
    assert_eq!(s, StatusCode::OK);
    // once only
    let (s, _) = t
        .call(
            "POST",
            "/auth/email/redeem",
            None,
            Some(json!({ "token": token })),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // it shows as a sign-in that can be ended, like any other
    let (_, v) = t.call("GET", "/account/sessions", Some(&admin), None).await;
    assert!(v["items"].as_array().map_or(0, |a| a.len()) >= 2, "{v}");
    t.finish().await;
}

#[tokio::test]
async fn a_link_asked_for_by_a_tv_carries_its_code() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    t.add_email(&admin, "joe@example.com").await;
    t.turn_on(&admin).await;
    let (s, _) = t
        .call(
            "POST",
            "/auth/email/link",
            None,
            Some(json!({ "email": "joe@example.com", "pairCode": "ab2-c3d" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let text = t.mail.0.lock().unwrap().last().unwrap().2.clone();
    assert!(text.contains("&pair=AB2C3D"), "{text}");
    // anything that is not a code is left out of the link
    let (s, _) = t
        .call_from(
            "POST",
            "/auth/email/link",
            None,
            Some(json!({ "email": "joe@example.com", "pairCode": "x&y=<script>" })),
            "198.51.100.8",
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let text = t.mail.0.lock().unwrap().last().unwrap().2.clone();
    assert!(!text.contains("pair="), "{text}");
    t.finish().await;
}

#[tokio::test]
async fn an_old_or_replaced_link_does_not_work() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    t.add_email(&admin, "joe@example.com").await;
    t.turn_on(&admin).await;
    let ask = |ip: &'static str| {
        t.call_from(
            "POST",
            "/auth/email/link",
            None,
            Some(json!({ "email": "joe@example.com" })),
            ip,
        )
    };
    ask("198.51.100.1").await;
    let (first, _) = t.last_token();
    ask("198.51.100.2").await;
    let (second, _) = t.last_token();
    assert_ne!(first, second);
    // only the newest works
    let (s, _) = t
        .call(
            "POST",
            "/auth/email/redeem",
            None,
            Some(json!({ "token": first })),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // and not after 15 minutes
    sqlx::query(
        "UPDATE email_tokens SET expires_at = now() - interval '1 second' WHERE kind = 'sign_in'",
    )
    .execute(t.cat.pool())
    .await
    .unwrap();
    let (s, _) = t
        .call(
            "POST",
            "/auth/email/redeem",
            None,
            Some(json!({ "token": second })),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    t.finish().await;
}

#[tokio::test]
async fn an_account_with_no_password_signs_in_by_email_only() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    t.turn_on(&admin).await;
    let (s, v) = t
        .call(
            "POST",
            "/admin/users",
            Some(&admin),
            Some(json!({ "name": "kim", "email": "kim@example.com" })),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    // not usable until its link is opened
    let (tok, _) = t.last_token();
    let (s, _) = t
        .call(
            "POST",
            "/auth/email/link",
            None,
            Some(json!({ "email": "kim@example.com" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        t.last_token().1,
        1,
        "no sign-in mail before the address is confirmed"
    );
    let (s, _) = t
        .call(
            "POST",
            "/auth/email/confirm",
            None,
            Some(json!({ "token": tok })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    // no password matches
    assert_eq!(t.login("kim", "", None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(t.login("kim", "!", None).await.0, StatusCode::UNAUTHORIZED);
    t.call(
        "POST",
        "/auth/email/link",
        None,
        Some(json!({ "email": "kim@example.com" })),
    )
    .await;
    let (tok, n) = t.last_token();
    assert_eq!(n, 2);
    let (s, v) = t
        .call(
            "POST",
            "/auth/email/redeem",
            None,
            Some(json!({ "token": tok })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["user"]["name"], "kim");
    // taking the only way in away is refused
    let (s, _) = t
        .call("DELETE", "/me/email", v["token"].as_str(), None)
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    t.finish().await;
}

#[tokio::test]
async fn an_admin_can_change_or_remove_an_email() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    let (id, amy) = t.make_user(&admin, "amy").await;
    t.add_email(&amy, "amy@example.com").await;
    let (s, _) = t
        .call(
            "PUT",
            &format!("/admin/users/{id}/email"),
            Some(&amy),
            Some(json!({ "email": "x@example.com" })),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = t
        .call(
            "PUT",
            &format!("/admin/users/{id}/email"),
            Some(&admin),
            Some(json!({ "email": "amy2@example.com" })),
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    let (s, v) = t
        .call(
            "GET",
            &format!("/admin/users/{id}/email"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["email"], "amy@example.com");
    // still the old one until the new link is opened
    assert_eq!(v["email"], "amy@example.com");
    assert_eq!(v["pending"], "amy2@example.com");
    let (s, _) = t
        .call(
            "DELETE",
            &format!("/admin/users/{id}/email"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, v) = t.call("GET", "/me/email", Some(&amy), None).await;
    assert!(v["email"].is_null());
    assert!(v["pending"].is_null());
    t.finish().await;
}

#[tokio::test]
async fn asking_for_links_over_and_over_is_slowed_down() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    t.add_email(&admin, "joe@example.com").await;
    t.turn_on(&admin).await;
    let mut limited = false;
    for _ in 0..40 {
        let (s, _) = t
            .call(
                "POST",
                "/auth/email/link",
                None,
                Some(json!({ "email": "joe@example.com" })),
            )
            .await;
        if s == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
    }
    assert!(limited, "no limit after 40 asks from one address");
    // and no more than a handful of mails ever went out
    assert!(t.mail.0.lock().unwrap().len() <= 1 + 5);
    t.finish().await;
}

// ---- the sign-in relay (crates/api/src/relay.rs), against a relay that only writes down what it is sent ----

type Seen = Arc<std::sync::Mutex<Vec<(String, Value)>>>;

/// A stand-in relay on this machine: checks every call's signature the way the real one does (the key it names, over
/// "<time>.<body>") and keeps (path, body). `fail` makes it answer 500.
async fn mock_relay(fail: Arc<std::sync::atomic::AtomicBool>) -> (String, Seen) {
    use axum::extract::State as St;
    use axum::http::HeaderMap;
    let seen: Seen = Default::default();
    async fn handle(
        St((seen, fail)): St<(Seen, Arc<std::sync::atomic::AtomicBool>)>,
        uri: axum::http::Uri,
        h: HeaderMap,
        body: String,
    ) -> StatusCode {
        use base64::Engine;
        if fail.load(Ordering::SeqCst) {
            return StatusCode::INTERNAL_SERVER_ERROR;
        }
        let b64 = base64::engine::general_purpose::STANDARD;
        let get = |n: &str| h.get(n).unwrap().to_str().unwrap().to_owned();
        let (pk, sig, time) = (
            b64.decode(get("x-relay-key")).unwrap(),
            b64.decode(get("x-relay-sig")).unwrap(),
            get("x-relay-time"),
        );
        let ok = ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, &pk)
            .verify(format!("{time}.{body}").as_bytes(), &sig)
            .is_ok();
        if !ok {
            return StatusCode::UNAUTHORIZED;
        }
        seen.lock()
            .unwrap()
            .push((uri.path().to_owned(), serde_json::from_str(&body).unwrap()));
        StatusCode::OK
    }
    let app = Router::new()
        .route("/v1/register", axum::routing::post(handle))
        .route("/v1/unregister", axum::routing::post(handle))
        .route("/v1/deliver", axum::routing::post(handle))
        .with_state((seen.clone(), fail));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, seen)
}

async fn until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..100 {
        if f() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("never happened: {what}");
}

fn calls(seen: &Seen) -> Vec<(String, String)> {
    seen.lock()
        .unwrap()
        .iter()
        .map(|(p, b)| (p.clone(), b["email"].as_str().unwrap().to_owned()))
        .collect()
}

impl T {
    async fn point_at(&self, admin: &str, relay: &str) {
        let (s, v) = self
            .call(
                "PUT",
                "/admin/settings",
                Some(admin),
                Some(json!({ "email_relay_url": relay })),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
}

#[tokio::test]
async fn emails_are_told_to_the_relay_as_they_are_confirmed_changed_and_removed() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    let (url, seen) = mock_relay(Default::default()).await;
    // an address confirmed before the relay was set is registered when the first sync runs
    t.add_email(&admin, "joe@example.com").await;
    t.point_at(&admin, &url).await;
    assert_eq!(tachyon_api::relay::sync(&t.state).await.unwrap(), 1);
    assert_eq!(
        calls(&seen),
        vec![("/v1/register".to_string(), "joe@example.com".to_string())]
    );
    assert_eq!(
        seen.lock().unwrap()[0].1["server"],
        "https://tachyon.example.org"
    );
    // its name goes along, for the confirmation email the relay sends to the owner
    assert_eq!(seen.lock().unwrap()[0].1["name"], "Tachyon");
    let (_, v) = t.call("GET", "/auth/email", None, None).await;
    assert_eq!(v["relayUrl"], Value::Null, "email sign-in is still off");
    t.turn_on(&admin).await;
    let (_, v) = t.call("GET", "/auth/email", None, None).await;
    assert_eq!(v["relayUrl"], url);

    // a new confirmed address is registered at once; the one it replaces is removed
    t.add_email(&admin, "joe2@example.com").await;
    until("register joe2", || {
        calls(&seen).contains(&("/v1/register".into(), "joe2@example.com".into()))
    })
    .await;
    until("unregister joe", || {
        calls(&seen).contains(&("/v1/unregister".into(), "joe@example.com".into()))
    })
    .await;
    // an admin or the person removing it
    let (s, _) = t.call("DELETE", "/me/email", Some(&admin), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    until("unregister joe2", || {
        calls(&seen).contains(&("/v1/unregister".into(), "joe2@example.com".into()))
    })
    .await;
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM relay_removals")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(left, 0);
    t.finish().await;
}

#[tokio::test]
async fn a_removal_the_relay_missed_is_sent_later_and_turning_it_off_removes_everything() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    let fail = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (url, seen) = mock_relay(fail.clone()).await;
    t.add_email(&admin, "joe@example.com").await;
    let (_, amy) = t.make_user(&admin, "amy").await;
    t.add_email(&amy, "amy@example.com").await;
    t.point_at(&admin, &url).await;
    assert_eq!(tachyon_api::relay::sync(&t.state).await.unwrap(), 2);

    // the relay is down when amy's address goes: it stays on the list to tell it
    fail.store(true, Ordering::SeqCst);
    let (s, _) = t.call("DELETE", "/me/email", Some(&amy), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let queued: Vec<String> = sqlx::query_scalar("SELECT email FROM relay_removals")
        .fetch_all(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(queued, vec!["amy@example.com".to_string()]);
    fail.store(false, Ordering::SeqCst);
    tachyon_api::relay::sync(&t.state).await.unwrap();
    assert!(calls(&seen).contains(&("/v1/unregister".into(), "amy@example.com".into())));
    let queued: i64 = sqlx::query_scalar("SELECT count(*) FROM relay_removals")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(queued, 0);

    // cleared: everything still confirmed is taken off the relay, and it is no longer offered to the apps
    seen.lock().unwrap().clear();
    t.turn_on(&admin).await;
    t.point_at(&admin, "").await;
    tachyon_api::relay::sync(&t.state).await.unwrap();
    assert_eq!(
        calls(&seen),
        vec![("/v1/unregister".to_string(), "joe@example.com".to_string())]
    );
    let reg: Option<String> = sqlx::query_scalar("SELECT registered_url FROM relay_key")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(reg, None);
    let (_, v) = t.call("GET", "/auth/email", None, None).await;
    assert_eq!(v["relayUrl"], Value::Null);
    // the key is made once and never shown
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM relay_key")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(n, 1);
    let (_, all) = t.call("GET", "/admin/settings", Some(&admin), None).await;
    assert!(!all.to_string().contains("seed"));
    t.finish().await;
}

#[tokio::test]
async fn asks_passed_on_by_the_relay_do_not_lock_each_other_out() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    t.turn_on(&admin).await;
    // twelve different people ask through the relay, which is one address to this server
    for i in 0..12 {
        let (s, _) = t
            .call_from(
                "POST",
                "/auth/email/link",
                None,
                Some(json!({ "email": format!("p{i}@example.com") })),
                RELAY_IP,
            )
            .await;
        assert_eq!(s, StatusCode::OK, "ask {i}");
    }
    // while one person asking over and over through it is still slowed
    let mut limited = false;
    for _ in 0..40 {
        let (s, _) = t
            .call_from(
                "POST",
                "/auth/email/link",
                None,
                Some(json!({ "email": "same@example.com" })),
                RELAY_IP,
            )
            .await;
        if s == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
    }
    assert!(limited);
    t.finish().await;
}

#[tokio::test]
async fn the_public_address_saved_in_the_admin_panel_is_used_for_links_and_the_relay() {
    // nothing in the config file: the address only exists as an admin setting
    let Some(t) = T::with_config_url(None).await else {
        return;
    };
    let admin = t.setup().await;
    let (s, _) = t
        .call(
            "PUT",
            "/me/email",
            Some(&admin),
            Some(json!({ "email": "joe@example.com" })),
        )
        .await;
    assert_eq!(
        s,
        StatusCode::SERVICE_UNAVAILABLE,
        "no address anywhere yet"
    );
    let (s, v) = t
        .call(
            "PUT",
            "/admin/settings",
            Some(&admin),
            Some(json!({ "public_url": "https://admin.example.org/" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    t.add_email(&admin, "joe@example.com").await;
    let sent = t.mail.0.lock().unwrap().last().unwrap().2.clone();
    assert!(
        sent.contains("https://admin.example.org/confirm-email?token="),
        "{sent}"
    );
    t.turn_on(&admin).await;
    let (s, _) = t
        .call(
            "POST",
            "/auth/email/link",
            None,
            Some(json!({ "email": "joe@example.com" })),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let sent = t.mail.0.lock().unwrap().last().unwrap().2.clone();
    assert!(
        sent.contains("https://admin.example.org/email-sign-in?token="),
        "{sent}"
    );
    // and the server registers itself with the relay under that address
    let (url, seen) = mock_relay(Default::default()).await;
    t.point_at(&admin, &url).await;
    assert_eq!(tachyon_api::relay::sync(&t.state).await.unwrap(), 1);
    assert_eq!(
        seen.lock().unwrap()[0].1["server"],
        "https://admin.example.org"
    );
    t.finish().await;
}

#[tokio::test]
async fn with_a_relay_the_relay_sends_the_sign_in_link_and_the_server_does_not() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    t.turn_on(&admin).await;
    t.add_email(&admin, "joe@example.com").await;
    let (url, seen) = mock_relay(Default::default()).await;
    t.point_at(&admin, &url).await;
    // not registered with the relay yet: this server's own sender is still used
    let ask = || {
        t.call_from(
            "POST",
            "/auth/email/link",
            None,
            Some(json!({ "email": "joe@example.com", "pairCode": "ab2c3d" })),
            RELAY_IP,
        )
    };
    let before = t.mail.0.lock().unwrap().len();
    let (s, _) = ask().await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(t.mail.0.lock().unwrap().len(), before + 1);

    assert_eq!(tachyon_api::relay::sync(&t.state).await.unwrap(), 1);
    let before = t.mail.0.lock().unwrap().len();
    let (s, v) = ask().await;
    assert_eq!(s, StatusCode::OK);
    // the answer carries no link: only the relay gets it, signed
    assert_eq!(v["ok"], true);
    assert!(!v.to_string().contains("token"), "{v}");
    until("the relay is handed the link", || {
        seen.lock().unwrap().iter().any(|(p, _)| p == "/v1/deliver")
    })
    .await;
    assert_eq!(
        t.mail.0.lock().unwrap().len(),
        before,
        "the server sent nothing itself"
    );
    let sent: Vec<Value> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|(p, _)| p == "/v1/deliver")
        .map(|(_, b)| b.clone())
        .collect();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["email"], "joe@example.com");
    assert_eq!(sent[0]["server"], "https://tachyon.example.org");
    assert_eq!(sent[0]["name"], "Tachyon");
    let link = sent[0]["link"].as_str().unwrap();
    assert!(
        link.starts_with("https://tachyon.example.org/email-sign-in?token="),
        "{link}"
    );
    assert!(link.ends_with("&pair=AB2C3D"), "{link}");
    // and the link works
    let tok: String = link["https://tachyon.example.org/email-sign-in?token=".len()..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    let (s, v) = t
        .call(
            "POST",
            "/auth/email/redeem",
            None,
            Some(json!({ "token": tok })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    t.finish().await;
}
