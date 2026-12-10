//! The health canary's API: history summary, run now, settings, pruning, against a real Postgres
//! (`TACHYON_TEST_DATABASE_URL`; skipped with a note when unset or unreachable). The probes
//! themselves live in the server; the hook here records a run the way the server does.

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::admin::{AdminHooks, CanaryError};
use tachyon_api::canary::{self, Probe};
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

/// 0: record a passing run, 1: record a run where the movie start failed, 2: busy, 3: unavailable.
struct Admin {
    pool: sqlx::PgPool,
    mode: Arc<AtomicU8>,
}

#[async_trait::async_trait]
impl AdminHooks for Admin {
    async fn run_canary(&self) -> Result<(), CanaryError> {
        let probes = match self.mode.load(Ordering::SeqCst) {
            0 => vec![
                Probe::timed(
                    "movie_start",
                    "Movie start",
                    1200,
                    Some("Heat on seedbox".into()),
                ),
                Probe::skipped(
                    "live_1",
                    "Live TV: tuner",
                    "skipped: every tuner is in use by viewers",
                ),
            ],
            1 => vec![
                Probe::failed(
                    "movie_start",
                    "Movie start",
                    Some(900),
                    "HTTP 502: source unreachable",
                ),
                Probe::timed("search", "Search", 80, None),
            ],
            2 => return Err(CanaryError::Busy),
            _ => return Err(CanaryError::Unavailable),
        };
        let ok = canary::run_ok(&probes);
        canary::record(&self.pool, 4200, ok, &json!({ "probes": probes, "sources": [{ "name": "seedbox", "health": "healthy" }], "host": { "diskFreePercent": 41.5 } })).await.map_err(|e| CanaryError::Failed(e.message))?;
        Ok(())
    }
}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: Option<String>,
    mode: Arc<AtomicU8>,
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
            "tachyon_canary_{}_{}",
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
        let mode = Arc::new(AtomicU8::new(0));
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks),
        )
        .with_admin(Arc::new(Admin {
            pool,
            mode: mode.clone(),
        }));
        let app = Router::new().nest("/api/v1", router(state));
        Some(Self {
            app,
            cat,
            admin,
            name,
            token: None,
            mode,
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
async fn needs_an_admin() {
    let mut t = t!();
    t.setup_admin().await;
    assert_eq!(
        t.call("GET", "/admin/health/canary", None, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        t.call("POST", "/admin/health/canary/run", None, None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    // A viewer is not an admin.
    let (s, _) = t
        .as_admin(
            "POST",
            "/admin/users",
            Some(json!({"name": "maya", "password": "pw for tests 7", "admin": false})),
        )
        .await;
    assert!(s.is_success(), "{s}");
    let (s, v) = t
        .call(
            "POST",
            "/auth/login",
            Some(json!({"username": "maya", "password": "pw for tests 7"})),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let viewer = v["token"].as_str().unwrap().to_owned();
    assert_eq!(
        t.call("GET", "/admin/health/canary", None, Some(&viewer))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    t.finish().await;
}

#[tokio::test]
async fn empty_history_and_defaults() {
    let mut t = t!();
    t.setup_admin().await;
    let (s, v) = t.as_admin("GET", "/admin/health/canary?days=7", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["runs"], json!([]));
    assert_eq!(v["probes"], json!([]));
    assert_eq!(v["latest"], Value::Null);
    assert_eq!(v["enabled"], true);
    assert_eq!(v["intervalMinutes"], 15);
    assert_eq!(v["running"], false);
    assert_eq!(v["days"], 7);
    t.finish().await;
}

#[tokio::test]
async fn run_now_stores_and_summarises() {
    let mut t = t!();
    t.setup_admin().await;
    let (s, v) = t.as_admin("POST", "/admin/health/canary/run", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["ok"], true);
    assert_eq!(v["probes"][0]["id"], "movie_start");

    t.mode.store(1, Ordering::SeqCst);
    let (s, v) = t.as_admin("POST", "/admin/health/canary/run", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["ok"], false);

    let (_, v) = t.as_admin("GET", "/admin/health/canary?days=1", None).await;
    assert_eq!(v["runs"].as_array().unwrap().len(), 2);
    assert_eq!(v["runs"][1]["failed"], json!(["movie_start"]));
    assert_eq!(v["latest"]["ok"], false);
    assert_eq!(v["latest"]["sources"][0]["name"], "seedbox");
    assert_eq!(v["latest"]["host"]["diskFreePercent"], 41.5);
    let movie = v["probes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "movie_start")
        .unwrap();
    assert_eq!(movie["runs"], 2);
    assert_eq!(movie["successRate"], 0.5);
    assert_eq!(
        movie["lastFailure"]["error"],
        "HTTP 502: source unreachable"
    );
    assert_eq!(movie["series"].as_array().unwrap().len(), 2);
    // The skipped live probe is listed but never counted.
    let live = v["probes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "live_1")
        .unwrap();
    assert_eq!(live["runs"], 0);
    assert_eq!(live["successRate"], Value::Null);
    t.finish().await;
}

#[tokio::test]
async fn run_now_busy_and_unavailable() {
    let mut t = t!();
    t.setup_admin().await;
    t.mode.store(2, Ordering::SeqCst);
    assert_eq!(
        t.as_admin("POST", "/admin/health/canary/run", None).await.0,
        StatusCode::CONFLICT
    );
    t.mode.store(3, Ordering::SeqCst);
    assert_eq!(
        t.as_admin("POST", "/admin/health/canary/run", None).await.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    t.finish().await;
}

#[tokio::test]
async fn keeps_30_days_and_filters_by_days() {
    let mut t = t!();
    t.setup_admin().await;
    let pool = t.cat.pool();
    let probes = json!({ "probes": [Probe::timed("search", "Search", 50, None)] });
    for days in [45, 31, 10, 2] {
        sqlx::query("INSERT INTO canary_runs (at, duration_ms, ok, results) VALUES (now() - make_interval(days => $1), 10, true, $2)").bind(days).bind(&probes).execute(pool).await.unwrap();
    }
    // Recording a run prunes anything older than 30 days.
    canary::record(pool, 10, true, &probes).await.unwrap();
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM canary_runs")
        .fetch_one(pool)
        .await
        .unwrap();
    assert_eq!(n, 3);
    let (_, v) = t.as_admin("GET", "/admin/health/canary?days=7", None).await;
    assert_eq!(v["runs"].as_array().unwrap().len(), 2);
    let (_, v) = t
        .as_admin("GET", "/admin/health/canary?days=30", None)
        .await;
    assert_eq!(v["runs"].as_array().unwrap().len(), 3);
    // `days` is clamped to what is kept.
    let (_, v) = t
        .as_admin("GET", "/admin/health/canary?days=999", None)
        .await;
    assert_eq!(v["days"], 30);
    // The last runs' titles are what the next run rotates away from.
    canary::record(pool, 10, true, &json!({ "probes": [], "titles": [7, 8] }))
        .await
        .unwrap();
    assert_eq!(canary::recent_titles(pool, 2).await, vec![7, 8]);
    t.finish().await;
}

#[tokio::test]
async fn settings_and_hidden_account() {
    let mut t = t!();
    t.setup_admin().await;
    let (s, v) = t
        .as_admin(
            "PUT",
            "/admin/settings",
            Some(json!({ "canary_interval_minutes": 30, "canary_enabled": false })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, v) = t.as_admin("GET", "/admin/health/canary", None).await;
    assert_eq!(v["intervalMinutes"], 30);
    assert_eq!(v["enabled"], false);
    let (s, _) = t
        .as_admin(
            "PUT",
            "/admin/settings",
            Some(json!({ "canary_interval_minutes": 0 })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // The canary's own account never shows in the users list and cannot sign in.
    sqlx::query("INSERT INTO users (name, password_hash) VALUES ($1, '!')")
        .bind(canary::CANARY_USER)
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (_, v) = t.as_admin("GET", "/admin/users", None).await;
    let names: Vec<&str> = v["users"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|u| u["name"].as_str())
        .collect();
    assert_eq!(names, vec!["root"]);
    let (s, _) = t
        .call(
            "POST",
            "/auth/login",
            Some(json!({"username": canary::CANARY_USER, "password": "!"})),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    t.finish().await;
}
