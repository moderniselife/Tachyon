//! Accounts and sign-in security on the v1 routes, against a real Postgres
//! (`TACHYON_TEST_DATABASE_URL`; skipped with a note when unset or unreachable): sessions that can
//! be signed out, password changes, two-factor sign-in, first-run setup, invites, and that
//! internal errors and other people's things stay out of reach.

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::accounts::{totp_code, SessionStore};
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

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    tokens: Tokens,
}

const PW: &str = "correct horse battery";

impl T {
    async fn new() -> Option<Self> {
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
            "tachyon_accounts_{}_{}",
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
        let state = ApiState::new(cat.clone(), tokens.clone(), Arc::new(Hooks));
        Some(Self {
            app: Router::new().nest("/api/v1", router(state)),
            cat,
            admin,
            name,
            tokens,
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

#[tokio::test]
async fn a_signed_out_session_stops_working_at_once() {
    let Some(t) = T::new().await else { return };
    let first = t.setup().await;
    let (_, v) = t.login("joe", PW, None).await;
    let second = v["token"].as_str().unwrap().to_owned();
    assert_eq!(
        t.call("GET", "/auth/me", Some(&second), None).await.0,
        StatusCode::OK
    );

    // two sessions are listed, the caller's marked current
    let (s, v) = t.call("GET", "/account/sessions", Some(&first), None).await;
    assert_eq!(s, StatusCode::OK);
    let items = v["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items.iter().filter(|i| i["current"] == true).count(), 1);

    // signing the second out from the first ends it immediately
    let other = items.iter().find(|i| i["current"] == false).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/account/sessions/{other}"),
            Some(&first),
            None
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        t.call("GET", "/auth/me", Some(&second), None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        t.call("GET", "/auth/me", Some(&first), None).await.0,
        StatusCode::OK
    );

    // and signing out the current one ends it too
    assert_eq!(
        t.call("POST", "/account/sign-out", Some(&first), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        t.call("GET", "/auth/me", Some(&first), None).await.0,
        StatusCode::UNAUTHORIZED
    );
    t.finish().await;
}

#[tokio::test]
async fn tokens_without_a_session_and_forged_ones_are_refused() {
    let Some(t) = T::new().await else { return };
    let tok = t.setup().await;
    let user: i64 = sqlx::query_scalar("SELECT id FROM users WHERE name = 'joe'")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    // a correctly signed token from before sessions
    let legacy = t.tokens.issue(user, 1, chrono::Utc::now().timestamp());
    assert_eq!(
        t.call("GET", "/auth/me", Some(&legacy), None).await.0,
        StatusCode::UNAUTHORIZED
    );
    // a correctly signed token naming a session that doesn't exist
    let made_up = t.tokens.issue_session(
        user,
        1,
        &"0".repeat(32),
        chrono::Utc::now().timestamp() + 600,
    );
    assert_eq!(
        t.call("GET", "/auth/me", Some(&made_up), None).await.0,
        StatusCode::UNAUTHORIZED
    );
    // a stream token opens no API route
    let stream = t.tokens.issue_stream(chrono::Utc::now().timestamp(), 600);
    assert_eq!(
        t.call("GET", "/auth/me", Some(&stream), None).await.0,
        StatusCode::UNAUTHORIZED
    );
    // someone else's session id in your own token: the session belongs to another account
    let (_, v) = t.call("GET", "/account/sessions", Some(&tok), None).await;
    let sid = v["items"][0]["id"].as_str().unwrap().to_owned();
    let swapped = t
        .tokens
        .issue_session(user + 1, 1, &sid, chrono::Utc::now().timestamp() + 600);
    assert_eq!(
        t.call("GET", "/auth/me", Some(&swapped), None).await.0,
        StatusCode::UNAUTHORIZED
    );
    t.finish().await;
}

#[tokio::test]
async fn changing_the_password_signs_out_everyone_else() {
    let Some(t) = T::new().await else { return };
    let here = t.setup().await;
    let (_, v) = t.login("joe", PW, None).await;
    let elsewhere = v["token"].as_str().unwrap().to_owned();

    // wrong current password, weak new password: refused
    let (s, _) = t
        .call(
            "POST",
            "/account/password",
            Some(&here),
            Some(json!({"current": "nope nope nope", "new": "a much better phrase"})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = t
        .call(
            "POST",
            "/account/password",
            Some(&here),
            Some(json!({"current": PW, "new": "password123"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (s, v) = t
        .call(
            "POST",
            "/account/password",
            Some(&here),
            Some(json!({"current": PW, "new": "a much better phrase"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["signedOut"], 1);
    assert_eq!(
        t.call("GET", "/auth/me", Some(&elsewhere), None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        t.call("GET", "/auth/me", Some(&here), None).await.0,
        StatusCode::OK
    );
    assert_eq!(t.login("joe", PW, None).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(
        t.login("joe", "a much better phrase", None).await.0,
        StatusCode::OK
    );
    t.finish().await;
}

#[tokio::test]
async fn an_admin_password_reset_and_sign_out_end_the_users_sessions() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    let (id, amy) = t.make_user(&admin, "amy").await;
    assert_eq!(
        t.call("GET", "/auth/me", Some(&amy), None).await.0,
        StatusCode::OK
    );
    let (s, v) = t
        .call(
            "DELETE",
            &format!("/admin/users/{id}/sessions"),
            Some(&admin),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        t.call("GET", "/auth/me", Some(&amy), None).await.0,
        StatusCode::UNAUTHORIZED
    );

    let (_, v) = t.login("amy", PW, None).await;
    let amy = v["token"].as_str().unwrap().to_owned();
    assert_eq!(
        t.call(
            "POST",
            &format!("/admin/users/{id}/password"),
            Some(&admin),
            Some(json!({"password": "brand new phrase here"}))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        t.call("GET", "/auth/me", Some(&amy), None).await.0,
        StatusCode::UNAUTHORIZED
    );

    // users can't sign each other out, or list each other's sessions
    let (_, v) = t.login("amy", "brand new phrase here", None).await;
    let amy = v["token"].as_str().unwrap().to_owned();
    let (_, v) = t.call("GET", "/account/sessions", Some(&admin), None).await;
    let admins_session = v["items"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/account/sessions/{admins_session}"),
            Some(&amy),
            None
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.call("GET", "/auth/me", Some(&admin), None).await.0,
        StatusCode::OK
    );
    assert_eq!(
        t.call("GET", "/admin/users/1/sessions", Some(&amy), None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        t.call("GET", "/admin/security-log", Some(&amy), None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let (s, v) = t
        .call("GET", "/admin/security-log", Some(&admin), None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["event"] == "password_reset_by_admin"));
    t.finish().await;
}

#[tokio::test]
async fn two_factor_sign_in() {
    let Some(t) = T::new().await else { return };
    let tok = t.setup().await;
    // setup needs the password
    assert_eq!(
        t.call(
            "POST",
            "/account/two-factor/setup",
            Some(&tok),
            Some(json!({"password": "wrong wrong wrong"}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (s, v) = t
        .call(
            "POST",
            "/account/two-factor/setup",
            Some(&tok),
            Some(json!({"password": PW})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let secret = v["secret"].as_str().unwrap().to_owned();
    assert!(v["otpauthUrl"]
        .as_str()
        .unwrap()
        .starts_with("otpauth://totp/Tachyon%3Ajoe?secret="));
    // not on until confirmed: a password alone still signs in
    assert_eq!(t.login("joe", PW, None).await.0, StatusCode::OK);
    assert_eq!(
        t.call(
            "POST",
            "/account/two-factor/enable",
            Some(&tok),
            Some(json!({"code": "000000"}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let step = chrono::Utc::now().timestamp() / 30;
    let (s, v) = t
        .call(
            "POST",
            "/account/two-factor/enable",
            Some(&tok),
            Some(json!({"code": totp_code(&secret, step).unwrap()})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let recovery: Vec<String> = serde_json::from_value(v["recoveryCodes"].clone()).unwrap();
    assert_eq!(recovery.len(), 10);

    // now the password alone asks for the code
    let (s, v) = t.login("joe", PW, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(v["error"]["code"], "two_factor_required");
    assert_eq!(
        t.login("joe", PW, Some("123456")).await.0,
        StatusCode::UNAUTHORIZED
    );
    // the code used to enable can't be used again; the next one works once
    assert_eq!(
        t.login("joe", PW, Some(&totp_code(&secret, step).unwrap()))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let next = totp_code(&secret, step + 1).unwrap();
    assert_eq!(t.login("joe", PW, Some(&next)).await.0, StatusCode::OK);
    assert_eq!(
        t.login("joe", PW, Some(&next)).await.0,
        StatusCode::UNAUTHORIZED,
        "replayed"
    );
    // a recovery code works once
    assert_eq!(
        t.login("joe", PW, Some(&recovery[0])).await.0,
        StatusCode::OK
    );
    assert_eq!(
        t.login("joe", PW, Some(&recovery[0])).await.0,
        StatusCode::UNAUTHORIZED
    );
    // the wrong password with a right code: still refused (and the code isn't spent)
    assert_eq!(
        t.login("joe", "not the password", Some(&recovery[1]))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        t.login("joe", PW, Some(&recovery[1])).await.0,
        StatusCode::OK
    );
    let (_, v) = t.call("GET", "/account/two-factor", Some(&tok), None).await;
    assert_eq!(v["enabled"], true);
    assert_eq!(v["recoveryCodesLeft"], 8);
    t.finish().await;
}

#[tokio::test]
async fn setup_happens_once_even_when_raced() {
    let Some(t) = T::new().await else { return };
    let a = t.call(
        "POST",
        "/auth/setup",
        None,
        Some(json!({"username": "first", "password": PW})),
    );
    let b = t.call(
        "POST",
        "/auth/setup",
        None,
        Some(json!({"username": "second", "password": PW})),
    );
    let ((sa, _), (sb, _)) = tokio::join!(a, b);
    assert_eq!(
        [sa, sb].iter().filter(|s| **s == StatusCode::OK).count(),
        1,
        "{sa} {sb}"
    );
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(
        t.call(
            "POST",
            "/auth/setup",
            None,
            Some(json!({"username": "third", "password": PW}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    t.finish().await;
}

#[tokio::test]
async fn weak_passwords_are_refused_everywhere() {
    let Some(t) = T::new().await else { return };
    assert_eq!(
        t.call(
            "POST",
            "/auth/setup",
            None,
            Some(json!({"username": "joe", "password": "short"}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let admin = t.setup().await;
    assert_eq!(
        t.call(
            "POST",
            "/admin/users",
            Some(&admin),
            Some(json!({"name": "amy", "password": "password123"}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        t.call(
            "POST",
            "/admin/users",
            Some(&admin),
            Some(json!({"name": "bobby", "password": "bobby-is-great"}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    t.finish().await;
}

#[tokio::test]
async fn guessing_invite_codes_is_slowed_down() {
    let Some(t) = T::new().await else { return };
    let _ = t.setup().await;
    let mut limited = false;
    for i in 0..12 {
        let (s, _) = t
            .call_from(
                "GET",
                &format!("/auth/invite/NOPE{i:012}"),
                None,
                None,
                "198.51.100.7",
            )
            .await;
        if s == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
        assert_eq!(s, StatusCode::NOT_FOUND);
    }
    assert!(limited, "repeated wrong invite codes should be locked out");
    t.finish().await;
}

#[tokio::test]
async fn unexpected_errors_do_not_reveal_their_details() {
    let Some(t) = T::new().await else { return };
    let tok = t.setup().await;
    // break the database under a route: the answer must not quote the database
    sqlx::query("ALTER TABLE auth_sessions RENAME TO auth_sessions_gone")
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (s, v) = t.call("GET", "/account/sessions", Some(&tok), None).await;
    // the token's own check now fails closed
    assert_eq!(s, StatusCode::UNAUTHORIZED, "{v}");
    sqlx::query("ALTER TABLE auth_sessions_gone RENAME TO auth_sessions")
        .execute(t.cat.pool())
        .await
        .unwrap();
    sqlx::query("ALTER TABLE auth_events RENAME TO auth_events_gone")
        .execute(t.cat.pool())
        .await
        .unwrap();
    // logging failures are tolerated, but a route reading the table fails without details
    let (_, v) = t.login("joe", PW, None).await;
    let tok = v["token"].as_str().unwrap().to_owned();
    let (s, v) = t.call("GET", "/admin/security-log", Some(&tok), None).await;
    assert_eq!(s, StatusCode::INTERNAL_SERVER_ERROR);
    let text = v.to_string();
    assert!(
        !text.contains("auth_events") && !text.contains("relation"),
        "{text}"
    );
    t.finish().await;
}

/// Every route of the API (as the fuzzer knows them), without a token: nothing but the few public
/// ones may answer with content; and with a non-admin's token, no admin route may.
#[tokio::test]
async fn no_route_opens_without_a_token_and_admin_routes_stay_admin_only() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    let (_, user) = t.make_user(&admin, "amy").await;
    let routes: Vec<(String, String, String)> =
        serde_json::from_str(include_str!("data/routes.json")).unwrap();
    // Public by design: first-run check, invite checks, the sign-in posters, server status for apps, artwork, and
    // media fetched by URL capability (HLS sessions, subtitles), which other origins load.
    let public = |p: &str| {
        p.starts_with("/auth/setup")
            || p.starts_with("/auth/invite/")
            || p.starts_with("/auth/login")
            || p.starts_with("/auth/backdrop")
            || p == "/auth/pair/start"
            || p == "/auth/email"
            || p == "/auth/email/link"
            || p == "/status"
            || p == "/health"
            || p.starts_with("/art/")
            || p.starts_with("/hls/")
            || p.starts_with("/subtitles/")
            || p.starts_with("/public/")
            || p.starts_with("/ai/subtitles/")
            || p.starts_with("/plex-remote/hls/")
            || p.starts_with("/youtube/hls/")
            || p.starts_with("/system/")
            || p.starts_with("/server")
    };
    let fill = |p: &str| {
        p.split('/')
            .map(|seg| {
                if seg.starts_with(':') || seg.starts_with('*') {
                    "1"
                } else {
                    seg
                }
            })
            .collect::<Vec<_>>()
            .join("/")
    };
    let mut opened = vec![];
    let mut admin_leaks = vec![];
    let mut checked = 0;
    for (method, path, file) in &routes {
        let prefixes: &[&str] = if file == "livetv.rs" && !path.starts_with("/admin") {
            &["/livetv", ""]
        } else {
            &[""]
        };
        for pre in prefixes {
            let p = format!("{pre}{}", fill(path));
            let body = if method == "GET" || method == "DELETE" {
                None
            } else {
                Some(json!({}))
            };
            let (s, v) = t.call(method, &p, None, body.clone()).await;
            if v["error"]["message"] == "no such route" {
                continue;
            }
            checked += 1;
            if s.is_success() && !public(&p) {
                opened.push(format!("{method} {p} -> {s}"));
            }
            if p.starts_with("/admin/") {
                let (s, _) = t.call(method, &p, Some(&user), body).await;
                if s.is_success()
                    || (s != StatusCode::FORBIDDEN
                        && s != StatusCode::NOT_FOUND
                        && s != StatusCode::UNAUTHORIZED
                        && s != StatusCode::METHOD_NOT_ALLOWED)
                {
                    admin_leaks.push(format!("{method} {p} -> {s}"));
                }
            }
        }
    }
    assert!(
        checked > 300,
        "only {checked} routes were reachable to check"
    );
    assert!(
        opened.is_empty(),
        "routes answering without a token:\n{}",
        opened.join("\n")
    );
    assert!(
        admin_leaks.is_empty(),
        "admin routes not refused to a non-admin:\n{}",
        admin_leaks.join("\n")
    );
    t.finish().await;
}

/// One person's things are not another's: someone else's playlist, music playlist or
/// notification can't be read, changed or deleted by guessing its id.
#[tokio::test]
async fn other_peoples_things_cannot_be_reached_by_id() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    let (_, amy) = t.make_user(&admin, "amy").await;
    let (_, ben) = t.make_user(&admin, "ben").await;
    let (s, v) = t
        .call(
            "POST",
            "/playlists",
            Some(&amy),
            Some(json!({"name": "Amy's"})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let pid = v["id"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| v["id"].to_string());
    for (m, body) in [
        ("GET", None),
        ("PATCH", Some(json!({"name": "mine now"}))),
        ("DELETE", None),
    ] {
        let (s, _) = t
            .call(m, &format!("/playlists/{pid}"), Some(&ben), body)
            .await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{m} on someone else's playlist");
    }
    let (s, _) = t
        .call(
            "POST",
            &format!("/playlists/{pid}/items"),
            Some(&ben),
            Some(json!({"titleIds": []})),
        )
        .await;
    assert!(
        s == StatusCode::NOT_FOUND || s == StatusCode::BAD_REQUEST,
        "adding to someone else's playlist: {s}"
    );
    let (s, v) = t
        .call("GET", &format!("/playlists/{pid}"), Some(&amy), None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["name"], "Amy's");

    let (s, v) = t
        .call(
            "POST",
            "/music/playlists",
            Some(&amy),
            Some(json!({"name": "Amy's mix"})),
        )
        .await;
    if s.is_success() {
        let mid = v["id"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| v["id"].to_string());
        for m in ["GET", "DELETE"] {
            let (s, _) = t
                .call(m, &format!("/music/playlists/{mid}"), Some(&ben), None)
                .await;
            assert_eq!(
                s,
                StatusCode::NOT_FOUND,
                "{m} on someone else's music playlist"
            );
        }
    }
    // Sessions: Ben can't sign Amy out.
    let (_, v) = t.call("GET", "/account/sessions", Some(&amy), None).await;
    let sid = v["items"][0]["id"].as_str().unwrap().to_owned();
    let (s, _) = t
        .call(
            "DELETE",
            &format!("/account/sessions/{sid}"),
            Some(&ben),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = t.call("GET", "/auth/me", Some(&amy), None).await;
    assert_eq!(s, StatusCode::OK, "Amy is still signed in");
    t.finish().await;
}

/// Anyone adds profiles to their own account (the "Who's watching?" picker); a rating-limited
/// profile can't, names are checked, and an account has at most 12.
#[tokio::test]
async fn people_add_their_own_profiles() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    let (_, _) = t.make_user(&admin, "amy").await;
    let (_, v) = t.login("amy", PW, None).await;
    let amy = v["token"].as_str().unwrap().to_owned();
    let (s, v) = t
        .call(
            "POST",
            "/profiles",
            Some(&amy),
            Some(json!({"name": "  Kids  "})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let names: Vec<&str> = v["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["name"].as_str())
        .collect();
    assert!(names.contains(&"Kids"), "{v}");
    assert_eq!(names.len(), 2);
    // a kids profile, limited from the start
    let (s, v) = t
        .call(
            "POST",
            "/profiles",
            Some(&amy),
            Some(json!({"name": "Little", "maxRating": "PG"})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let little = v["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Little")
        .unwrap();
    assert_eq!(little["maxRating"], "PG", "{v}");
    let (s, _) = t
        .call(
            "POST",
            "/profiles",
            Some(&amy),
            Some(json!({"name": "Odd", "maxRating": "banana"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    sqlx::query("DELETE FROM profiles WHERE name = 'Little'")
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (s, _) = t
        .call(
            "POST",
            "/profiles",
            Some(&amy),
            Some(json!({"name": "Kids"})),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = t
        .call("POST", "/profiles", Some(&amy), Some(json!({"name": " "})))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = t
        .call("POST", "/profiles", None, Some(json!({"name": "X"})))
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    for i in 0..10 {
        let (s, v) = t
            .call(
                "POST",
                "/profiles",
                Some(&amy),
                Some(json!({"name": format!("P{i}")})),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
    }
    let (s, v) = t
        .call(
            "POST",
            "/profiles",
            Some(&amy),
            Some(json!({"name": "One too many"})),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    // from a rating-limited profile: no
    sqlx::query("UPDATE profiles SET max_rating = 'PG' WHERE user_id = (SELECT id FROM users WHERE name = 'amy')")
        .execute(t.cat.pool())
        .await
        .unwrap();
    sqlx::query("DELETE FROM profiles WHERE name LIKE 'P%' AND user_id = (SELECT id FROM users WHERE name = 'amy')")
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (s, v) = t
        .call(
            "POST",
            "/profiles",
            Some(&amy),
            Some(json!({"name": "Grown-up"})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    t.finish().await;
}

/// A profile's colour and icon: every profile starts with a colour derived from its id (no step for
/// existing ones), a pick is kept and shown, only the offered ones are accepted, a name alone leaves
/// the look as it was, and a profile with a rating limit can't dress the others.
#[tokio::test]
async fn people_pick_a_colour_and_icon_for_their_profiles() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    let (_, _) = t.make_user(&admin, "amy").await;
    let (_, _) = t.make_user(&admin, "ben").await;
    let (_, v) = t.login("amy", PW, None).await;
    let amy = v["token"].as_str().unwrap().to_owned();
    let first = v["profiles"][0]["id"].as_str().unwrap().to_owned();
    // a profile made before there were colours: nothing stored, a colour from its id anyway
    let stored: Option<String> = sqlx::query_scalar("SELECT color FROM profiles WHERE id = $1")
        .bind(first.parse::<i64>().unwrap())
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert!(stored.is_none(), "nothing was written for it");
    let colour = v["profiles"][0]["color"].as_str().unwrap();
    assert!(colour.starts_with('#') && colour.len() == 7, "{v}");
    assert!(
        v["profiles"][0].get("icon").is_none(),
        "the first letter until it picks"
    );
    let (_, v) = t
        .call(
            "POST",
            "/profiles",
            Some(&amy),
            Some(json!({"name": "Kids", "maxRating": "PG"})),
        )
        .await;
    let kids = v["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Kids")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // pick
    let (s, v) = t
        .call(
            "PATCH",
            &format!("/profiles/{first}"),
            Some(&amy),
            Some(json!({"color": "#F472B6", "icon": "\u{1F43C}"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["profiles"][0]["color"], "#F472B6");
    assert_eq!(v["profiles"][0]["icon"], "\u{1F43C}");
    assert_eq!(v["profiles"][0]["name"], "amy", "the name is as it was");
    let (_, me) = t.call("GET", "/auth/me", Some(&amy), None).await;
    assert_eq!(me["profiles"][0]["color"], "#F472B6", "kept: {me}");
    // a name alone leaves the look
    let (_, v) = t
        .call(
            "PATCH",
            &format!("/profiles/{first}"),
            Some(&amy),
            Some(json!({"name": "Amy"})),
        )
        .await;
    assert_eq!(v["profiles"][0]["name"], "Amy");
    assert_eq!(v["profiles"][0]["color"], "#F472B6");
    assert_eq!(v["profiles"][0]["icon"], "\u{1F43C}");
    // only what is offered; nothing to change is an error
    for bad in [json!({"color": "#123456"}), json!({"icon": "x"}), json!({})] {
        let (s, _) = t
            .call(
                "PATCH",
                &format!("/profiles/{first}"),
                Some(&amy),
                Some(bad),
            )
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }
    // an empty icon goes back to the letter
    let (_, v) = t
        .call(
            "PATCH",
            &format!("/profiles/{first}"),
            Some(&amy),
            Some(json!({"icon": ""})),
        )
        .await;
    assert!(v["profiles"][0].get("icon").is_none(), "{v}");
    assert_eq!(v["profiles"][0]["color"], "#F472B6");
    // someone else's profile, and a limited profile dressing another one
    let (_, v) = t.login("ben", PW, None).await;
    let ben_first = v["profiles"][0]["id"].as_str().unwrap().to_owned();
    let (s, _) = t
        .call(
            "PATCH",
            &format!("/profiles/{ben_first}"),
            Some(&amy),
            Some(json!({"color": "#5EEAD4"})),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, sw) = t
        .call(
            "POST",
            "/auth/profile",
            Some(&amy),
            Some(json!({"profileId": kids})),
        )
        .await;
    let kid_token = sw["token"].as_str().unwrap().to_owned();
    let (s, _) = t
        .call(
            "PATCH",
            &format!("/profiles/{first}"),
            Some(&kid_token),
            Some(json!({"color": "#5EEAD4"})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = t
        .call(
            "PATCH",
            &format!("/profiles/{kids}"),
            Some(&kid_token),
            Some(json!({"color": "#5EEAD4"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // every id gets one of the eight until it picks
    let (_, v) = t.call("GET", "/auth/me", Some(&amy), None).await;
    assert!(v["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .all(|p| p["color"].is_string()));
    t.finish().await;
}

/// A profile can be renamed by its own account, the first (named after the sign-in) included, and
/// that never changes the sign-in name. Names are checked, and one account can't repeat a name.
#[tokio::test]
async fn people_rename_their_own_profiles() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    let (_, _) = t.make_user(&admin, "amy").await;
    let (_, _) = t.make_user(&admin, "ben").await;
    let (_, v) = t.login("amy", PW, None).await;
    let amy = v["token"].as_str().unwrap().to_owned();
    let first = v["profiles"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(
        v["profiles"][0]["name"], "amy",
        "named after the sign-in: {v}"
    );
    let (_, v) = t
        .call(
            "POST",
            "/profiles",
            Some(&amy),
            Some(json!({"name": "Kids", "maxRating": "PG"})),
        )
        .await;
    let kids = v["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Kids")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // the first profile, named after the account
    let (s, v) = t
        .call(
            "PATCH",
            &format!("/profiles/{first}"),
            Some(&amy),
            Some(json!({"name": "  Amy S  "})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let names: Vec<&str> = v["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["name"].as_str())
        .collect();
    assert!(
        names.contains(&"Amy S") && names.contains(&"Kids") && !names.contains(&"amy"),
        "{v}"
    );
    let (_, me) = t.call("GET", "/auth/me", Some(&amy), None).await;
    assert_eq!(
        me["user"]["name"], "amy",
        "the sign-in name is untouched: {me}"
    );
    let (s, _) = t.login("amy", PW, None).await;
    assert_eq!(s, StatusCode::OK, "still signs in as amy");
    // checked names, and no repeats within the account
    for bad in ["   ".to_string(), "x".repeat(41)] {
        let (s, _) = t
            .call(
                "PATCH",
                &format!("/profiles/{first}"),
                Some(&amy),
                Some(json!({"name": bad})),
            )
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }
    let (s, _) = t
        .call(
            "PATCH",
            &format!("/profiles/{kids}"),
            Some(&amy),
            Some(json!({"name": "Amy S"})),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    // someone else's profile is not found, whoever asks
    let (_, v) = t.login("ben", PW, None).await;
    let ben = v["token"].as_str().unwrap().to_owned();
    let (s, _) = t
        .call(
            "PATCH",
            &format!("/profiles/{first}"),
            Some(&ben),
            Some(json!({"name": "Mine now"})),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let stored: String = sqlx::query_scalar("SELECT name FROM profiles WHERE id = $1")
        .bind(first.parse::<i64>().unwrap())
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(stored, "Amy S");
    t.finish().await;
}

/// The account picks the profile its apps open in; a rating-limited profile can't pick.
#[tokio::test]
async fn the_default_profile() {
    let Some(t) = T::new().await else { return };
    let admin = t.setup().await;
    let (_, _) = t.make_user(&admin, "amy").await;
    let (_, v) = t.login("amy", PW, None).await;
    let amy = v["token"].as_str().unwrap().to_owned();
    assert!(
        v["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["isDefault"] == false),
        "{v}"
    );
    let (_, v) = t
        .call(
            "POST",
            "/profiles",
            Some(&amy),
            Some(json!({"name": "Kids", "maxRating": "PG"})),
        )
        .await;
    let kids = v["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Kids")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (s, v) = t
        .call(
            "PUT",
            &format!("/profiles/{kids}/default"),
            Some(&amy),
            Some(json!({"default": true})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let def: Vec<&str> = v["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["isDefault"] == true)
        .filter_map(|p| p["name"].as_str())
        .collect();
    assert_eq!(def, vec!["Kids"]);
    let (_, me) = t.call("GET", "/auth/me", Some(&amy), None).await;
    assert!(me["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["name"] == "Kids" && p["isDefault"] == true));
    // from the kids profile: not allowed
    let (_, sw) = t
        .call(
            "POST",
            "/auth/profile",
            Some(&amy),
            Some(json!({"profileId": kids})),
        )
        .await;
    let kid_tok = sw["token"].as_str().unwrap().to_owned();
    let (s, _) = t
        .call(
            "PUT",
            &format!("/profiles/{kids}/default"),
            Some(&kid_tok),
            Some(json!({"default": false})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    // someone else's profile: not found
    let (_, _) = t.make_user(&admin, "bob").await;
    let (_, b) = t.login("bob", PW, None).await;
    let bob = b["token"].as_str().unwrap().to_owned();
    let (s, _) = t
        .call(
            "PUT",
            &format!("/profiles/{kids}/default"),
            Some(&bob),
            Some(json!({"default": true})),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // off again
    let (_, v) = t
        .call(
            "PUT",
            &format!("/profiles/{kids}/default"),
            Some(&amy),
            Some(json!({"default": false})),
        )
        .await;
    assert!(
        v["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["isDefault"] == false),
        "{v}"
    );
    t.finish().await;
}
