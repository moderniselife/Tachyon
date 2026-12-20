//! A phone signs in a TV, against a real Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a note when
//! unset or unreachable): the TV gets a session of its own, once, and a wrong code or secret gets nothing.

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
}

/// Requests from this address are the TV's (they carry its name).
const TV_IP: &str = "192.0.2.77";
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
        let state = ApiState::new(cat.clone(), tokens.clone(), Arc::new(Hooks));
        Some(Self {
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
        if ip == TV_IP {
            req = req.header("x-tachyon-client", "Living room TV");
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
}

#[tokio::test]
async fn a_phone_signs_in_a_tv_which_gets_its_own_session_once() {
    let Some(t) = T::new().await else { return };
    let phone = t.setup().await;
    // a second profile, which the phone is using
    let (s, v) = t
        .call(
            "POST",
            "/profiles",
            Some(&phone),
            Some(json!({"name": "Kids"})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let kids = v["profiles"].as_array().unwrap().last().unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let (s, v) = t
        .call(
            "POST",
            "/auth/profile",
            Some(&phone),
            Some(json!({"profileId": kids})),
        )
        .await;
    assert!(s.is_success(), "{v}");
    let phone = v["token"].as_str().unwrap_or(&phone).to_owned();

    let (s, v) = t
        .call_from("POST", "/auth/pair/start", None, Some(json!({})), TV_IP)
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (code, secret) = (
        v["code"].as_str().unwrap().to_owned(),
        v["secret"].as_str().unwrap().to_owned(),
    );
    let poll = format!("/auth/pair/{code}?secret={secret}");
    let (_, v) = t.call_from("GET", &poll, None, None, TV_IP).await;
    assert_eq!(v["status"], "pending");
    // the TV can't be approved by someone who isn't signed in
    let (s, _) = t
        .call("POST", "/auth/pair", None, Some(json!({"code": code})))
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // the phone sees which device it is
    let (s, v) = t
        .call(
            "GET",
            &format!("/auth/pair/{}/info", code.to_lowercase()),
            Some(&phone),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["device"], "Living room TV");
    let (s, v) = t
        .call(
            "POST",
            "/auth/pair",
            Some(&phone),
            Some(json!({"code": code})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // a wrong secret gets nothing, and does not use the answer up
    let (s, _) = t
        .call_from(
            "GET",
            &format!("/auth/pair/{code}?secret=nope"),
            None,
            None,
            TV_IP,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, v) = t.call_from("GET", &poll, None, None, TV_IP).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["status"], "approved");
    let tv = v["login"]["token"].as_str().unwrap().to_owned();
    assert_ne!(tv, phone, "the TV must not get the phone's own token");
    // the TV works, as the profile the phone was using
    let (s, v) = t.call("GET", "/account/sessions", Some(&tv), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let items = v["items"].as_array().unwrap();
    let tv_session = items.iter().find(|i| i["current"] == true).unwrap();
    assert_eq!(tv_session["client"], "Living room TV");
    // on the profile the phone was using, not the account's first one
    let (_, me) = t.call("GET", "/auth/me", Some(&tv), None).await;
    let (_, mine) = t.call("GET", "/auth/me", Some(&phone), None).await;
    assert_eq!(me["profileId"], mine["profileId"], "{me} {mine}");
    assert!(items.len() >= 2);
    // once only
    let (s, _) = t.call_from("GET", &poll, None, None, TV_IP).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // signing the TV out from the phone ends it
    let id = tv_session["id"].as_str().unwrap();
    let (s, _) = t
        .call(
            "DELETE",
            &format!("/account/sessions/{id}"),
            Some(&phone),
            None,
        )
        .await;
    assert!(s.is_success(), "{s}");
    let (s, _) = t.call("GET", "/account/sessions", Some(&tv), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // a used code can't be approved again
    let (s, _) = t
        .call(
            "POST",
            "/auth/pair",
            Some(&phone),
            Some(json!({"code": code})),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    t.finish().await;
}
