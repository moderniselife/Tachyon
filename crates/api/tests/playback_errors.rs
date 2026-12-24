//! Playback errors: the codes the play routes answer with, what is written down, and the admin
//! page that groups it, against a real Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a
//! note when unset or unreachable).

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::{auth::Tokens, router, ApiState, MediaHooks};
use tachyon_catalog::Catalog;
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
    token: Option<String>,
}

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
            "tachyon_playerr_{}_{}",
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
        let cat = Catalog::from_pool(pool.clone());
        cat.migrate().await.unwrap();
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks),
        );
        let app = Router::new().nest("/api/v1", router(state));
        Some(Self {
            app,
            cat,
            admin,
            name,
            token: None,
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
        body: Option<Value>,
        token: Option<&str>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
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

    async fn as_admin(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.call(method, path, body, self.token.as_deref()).await
    }

    async fn setup_admin(&mut self) {
        let (s, v) = self
            .call(
                "POST",
                "/auth/setup",
                Some(json!({"username": "root", "password": "correct horse"})),
                None,
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        self.token = Some(v["token"].as_str().unwrap().to_owned());
    }
}

macro_rules! t {
    () => {
        match T::new().await {
            Some(t) => t,
            None => return,
        }
    };
}

#[tokio::test]
async fn a_title_that_is_gone_answers_with_its_own_code_and_shows_on_the_page() {
    let mut t = t!();
    t.setup_admin().await;
    // nothing in the library: the play request says so in plain words
    let (s, v) = t
        .as_admin("POST", "/titles/424242/play", Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"]["code"], "title_missing", "{v}");
    assert_eq!(
        v["error"]["message"],
        "This title isn't in the library any more"
    );
    // a title that is in the library but has no file to play
    let pool = t.cat.pool();
    let tid: i64 = sqlx::query_scalar(
        "INSERT INTO titles (kind, name, sort_name, match_key) VALUES ('movie', 'Empty Film', 'empty film', 'k1') RETURNING id",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    let (s, v) = t
        .as_admin("POST", &format!("/titles/{tid}/play"), Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    assert_eq!(v["error"]["code"], "title_missing", "{v}");

    // the failures were written down, with the title's name for the second
    let (s, page) = t
        .as_admin("GET", "/admin/playback-errors?days=7", None)
        .await;
    assert_eq!(s, StatusCode::OK, "{page}");
    let groups = page["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "{page}");
    assert_eq!(groups[0]["code"], "title_missing");
    assert_eq!(groups[0]["class"], "bug");
    assert_eq!(groups[0]["count"], 2);
    assert!(groups[0]["subjects"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["name"] == "Empty Film"));
    t.finish().await;
}

#[tokio::test]
async fn the_page_groups_the_same_error_across_channels_and_says_whose_fault_it_is() {
    use tachyon_api::playback_errors::record;
    let mut t = t!();
    t.setup_admin().await;
    let pool = t.cat.pool();
    let forbidden = |n: &str| {
        format!("{n} (tcl): ffmpeg exited (exit status: 8) before the stream started: [in#0 @ 0x55ef3a0b4e40] Error opening input: Server returned 403 Forbidden | Error opening input file https://cdn.example/{}/index.m3u8?token=SECRET", n.replace(' ', "-"))
    };
    for (i, n) in ["Sports Grid", "Lucky Dog", "Panico"].iter().enumerate() {
        record(
            pool,
            "channel",
            Some(i as i64 + 1),
            n,
            "Tachyon for Android",
            "channel_unavailable",
            &forbidden(n),
        )
        .await;
        record(
            pool,
            "channel",
            Some(i as i64 + 1),
            n,
            "Tachyon web",
            "channel_unavailable",
            &forbidden(n),
        )
        .await;
    }
    record(pool, "channel", Some(9), "Sky News Now", "Tachyon web", "channel_unavailable",
        "Sky News Now (x): ffmpeg exited (exit status: 234) before the stream started: [out#0/hls @ 0x558713cd2dc0] Output file does not contain any stream | Error opening output files: Invalid argument").await;
    record(
        pool,
        "health",
        None,
        "Futurama",
        "Tachyon health canary",
        "health_check",
        "the slate played but the programme had not started after 120 s",
    )
    .await;
    // older than the window
    sqlx::query("INSERT INTO playback_errors (at, kind, code, message) VALUES (now() - interval '10 days', 'title', 'title_missing', 'old')")
        .execute(pool).await.unwrap();

    let (s, page) = t
        .as_admin("GET", "/admin/playback-errors?days=7", None)
        .await;
    assert_eq!(s, StatusCode::OK, "{page}");
    let g = page["groups"].as_array().unwrap();
    assert_eq!(g.len(), 3, "{page}");
    // the Tachyon bugs come first, then the source problem
    assert_eq!(g[0]["class"], "bug");
    assert_eq!(g[1]["class"], "bug");
    assert_eq!(g[2]["class"], "source");
    assert_eq!(g[2]["classLabel"], "Source problem");
    assert_eq!(
        g[2]["count"], 6,
        "same error on three channels, two apps each"
    );
    assert_eq!(g[2]["subjectCount"], 3);
    assert_eq!(g[2]["clients"].as_array().unwrap().len(), 2);
    assert!(
        !g[2]["message"].as_str().unwrap().contains("SECRET"),
        "addresses are taken out: {}",
        g[2]["message"]
    );
    assert_eq!(page["totals"], json!({"bug": 2, "source": 6}));
    // a longer window brings the old one in
    let (_, wide) = t
        .as_admin("GET", "/admin/playback-errors?days=30", None)
        .await;
    assert_eq!(wide["groups"].as_array().unwrap().len(), 4);
    // admins only
    assert_eq!(
        t.call("GET", "/admin/playback-errors", None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    t.finish().await;
}
