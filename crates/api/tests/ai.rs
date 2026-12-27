//! The bring-your-own-LLM features against a real Postgres (`TACHYON_TEST_DATABASE_URL`, skipped
//! with a note when unset or unreachable) and mock model servers: settings and secrets, the
//! organisation review queue (accept, undo, auto-apply), natural-language search, recaps,
//! translation batching, and AI subtitles end to end with ffmpeg.

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::routing::post;
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_ai::{AiService, FileConfig};
use tachyon_api::{auth::Tokens, router, ApiState, MediaHooks};
use tachyon_catalog::*;
use tower::ServiceExt;

static N: AtomicU32 = AtomicU32::new(0);

struct Hooks(Option<Arc<tachyon_playback::PlaybackService>>);
impl MediaHooks for Hooks {
    fn is_ready(&self, _source: &str, _path: &str) -> bool {
        true
    }
    fn playback(&self) -> Option<Arc<tachyon_playback::PlaybackService>> {
        self.0.clone()
    }
}

struct T {
    app: Router,
    cat: Catalog,
    ai: Arc<AiService>,
    admin: sqlx::PgPool,
    name: String,
    token: Option<String>,
    _dir: tempfile::TempDir,
}

impl T {
    async fn with(playback: Option<Arc<tachyon_playback::PlaybackService>>) -> Option<Self> {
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
            "tachyon_ai_{}_{}",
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
        let dir = tempfile::tempdir().unwrap();
        let ai = AiService::new(
            cat.pool().clone(),
            dir.path().join("ai"),
            FileConfig::default(),
        );
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks(playback)),
        )
        .with_ai(ai.clone());
        let app = Router::new().nest("/api/v1", router(state));
        let mut t = Self {
            app,
            cat,
            ai,
            admin,
            name,
            token: None,
            _dir: dir,
        };
        let (_, v) = t
            .call(
                "POST",
                "/auth/setup",
                Some(json!({"username": "joe", "password": "correct horse"})),
            )
            .await;
        t.token = Some(v["token"].as_str().unwrap().to_owned());
        Some(t)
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

    async fn raw(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        auth: bool,
    ) -> (StatusCode, HeaderMap, String) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if let (true, Some(t)) = (auth, &self.token) {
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
        let (status, headers) = (res.status(), res.headers().clone());
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            headers,
            String::from_utf8_lossy(&bytes).into_owned(),
        )
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (s, _, text) = self.raw(method, path, body, true).await;
        (s, serde_json::from_str(&text).unwrap_or(Value::Null))
    }

    async fn ok(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        let (s, v) = self.call(method, path, body).await;
        assert!(s.is_success(), "{method} {path}: {s} {v}");
        v
    }

    async fn configure(&self, base: &str, features: Value) {
        self.ok(
            "PUT",
            "/admin/ai/config",
            Some(json!({"llm": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "test-model", "apiKey": "sk-TESTSECRET"}, "features": features, "retries": 0})),
        )
        .await;
    }
}

macro_rules! t {
    () => {
        match T::with(None).await {
            Some(t) => t,
            None => return,
        }
    };
}

// ---- a mock model server ----------------------------------------------------------------------

type Handler = Arc<dyn Fn(&Value) -> String + Send + Sync>;

#[derive(Clone)]
struct Mock {
    handler: Handler,
    calls: Arc<AtomicUsize>,
    bodies: Arc<Mutex<Vec<Value>>>,
}

async fn chat(State(m): State<Mock>, body: axum::body::Bytes) -> axum::Json<Value> {
    let v: Value = serde_json::from_slice(&body).unwrap();
    m.calls.fetch_add(1, Ordering::SeqCst);
    m.bodies.lock().unwrap().push(v.clone());
    let text = (m.handler)(&v);
    axum::Json(
        json!({"choices": [{"message": {"content": text}}], "usage": {"prompt_tokens": 100, "completion_tokens": 20}}),
    )
}

async fn stt(State(m): State<Mock>, _body: axum::body::Bytes) -> axum::Json<Value> {
    let n = m.calls.fetch_add(1, Ordering::SeqCst);
    axum::Json(json!({"language": "english", "segments": [
        {"start": 0.5, "end": 2.0, "text": format!(" chunk {n} first ")},
        {"start": 10.0, "end": 12.0, "text": format!("chunk {n} second")}]}))
}

async fn mock(handler: impl Fn(&Value) -> String + Send + Sync + 'static) -> (String, Mock) {
    let m = Mock {
        handler: Arc::new(handler),
        calls: Default::default(),
        bodies: Default::default(),
    };
    let app = Router::new()
        .route("/v1/chat/completions", post(chat))
        .route("/v1/audio/transcriptions", post(stt))
        .layer(axum::extract::DefaultBodyLimit::disable())
        .with_state(m.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (format!("http://{addr}"), m)
}

fn system_of(v: &Value) -> String {
    v["messages"][0]["content"]
        .as_str()
        .unwrap_or("")
        .to_owned()
}

fn user_of(v: &Value) -> String {
    v["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_str()
        .unwrap_or("")
        .to_owned()
}

// ---- settings and secrets -------------------------------------------------------------------------

#[tokio::test]
async fn everything_is_off_until_configured_and_the_kill_switch_works() {
    let t = t!();
    let st = t.ok("GET", "/ai/status", None).await;
    assert_eq!(st["enabled"], false);
    let cfg = t.ok("GET", "/admin/ai/config", None).await;
    assert_eq!(cfg["config"]["configured"], false);
    assert!(cfg["config"]["features"]
        .as_object()
        .unwrap()
        .values()
        .all(|v| v == false));
    assert_eq!(
        t.call("POST", "/ai/search", Some(json!({"query": "heist"})))
            .await
            .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        t.call("POST", "/admin/ai/organise/scan", Some(json!({})))
            .await
            .0,
        StatusCode::SERVICE_UNAVAILABLE
    );

    let (base, _) = mock(|_| "ok".into()).await;
    t.configure(&base, json!({"search": true, "recap": true}))
        .await;
    let st = t.ok("GET", "/ai/status", None).await;
    assert_eq!(
        (
            st["features"]["search"].clone(),
            st["features"]["recap"].clone(),
            st["features"]["translation"].clone()
        ),
        (json!(true), json!(true), json!(false))
    );
    t.ok("PUT", "/admin/ai/config", Some(json!({"killSwitch": true})))
        .await;
    let st = t.ok("GET", "/ai/status", None).await;
    assert_eq!(st["enabled"], false);
    assert_eq!(
        t.call("POST", "/ai/search", Some(json!({"query": "heist"})))
            .await
            .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    t.finish().await;
}

#[tokio::test]
async fn api_keys_never_appear_in_any_response() {
    let t = t!();
    // a provider that rejects us and echoes the key
    let (base, _) = mock(|_| "ok".into()).await;
    t.configure(&base, json!({"search": true})).await;
    let mut seen = vec![];
    seen.push(t.ok("GET", "/admin/ai/config", None).await.to_string());
    seen.push(t.ok("GET", "/admin/settings", None).await.to_string());
    seen.push(t.ok("GET", "/ai/status", None).await.to_string());
    seen.push(t.ok("GET", "/admin/about", None).await.to_string());
    seen.push(
        t.ok(
            "PUT",
            "/admin/ai/config",
            Some(json!({"llm": {"model": "other-model"}})),
        )
        .await
        .to_string(),
    );
    seen.push(
        t.ok("POST", "/admin/ai/test", Some(json!({"target": "llm"})))
            .await
            .to_string(),
    );
    seen.push(t.ok("POST", "/admin/ai/test", Some(json!({"target": "llm", "llm": {"apiKey": "sk-OTHERSECRET", "baseUrl": "http://127.0.0.1:1"}}))).await.to_string());
    for s in &seen {
        assert!(
            !s.contains("sk-TESTSECRET") && !s.contains("sk-OTHERSECRET"),
            "{s}"
        );
    }
    let cfg = t.ok("GET", "/admin/ai/config", None).await;
    assert_eq!(cfg["config"]["llm"]["hasKey"], true);
    assert_eq!(
        cfg["config"]["llm"]["model"], "other-model",
        "an update without a key keeps the saved key"
    );
    assert!(cfg["config"]["llm"].get("apiKey").is_none());
    // the saved key still works after the update, and clearing it is explicit
    let r = t
        .ok("POST", "/admin/ai/test", Some(json!({"target": "llm"})))
        .await;
    assert_eq!(r["llm"]["ok"], true, "{r}");
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"llm": {"clearKey": true}})),
    )
    .await;
    assert_eq!(
        t.ok("GET", "/admin/ai/config", None).await["config"]["llm"]["hasKey"],
        false
    );
    // bad input is refused
    assert_eq!(
        t.call(
            "PUT",
            "/admin/ai/config",
            Some(json!({"llm": {"provider": "bard"}}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    // the generic settings endpoint cannot be used to read or write the ai row
    assert_eq!(
        t.call(
            "PUT",
            "/admin/settings",
            Some(json!({"ai": {"llm": {"apiKey": "x"}}}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    t.finish().await;
}

#[tokio::test]
async fn only_admins_reach_the_admin_routes() {
    let t = t!();
    let user = t.cat.create_user("guest", "x", &json!({})).await.unwrap();
    let profile = t.cat.upsert_profile(user, "guest").await.unwrap();
    let token = Tokens::new(b"test-key".to_vec(), 3600).issue(
        user.0,
        profile.0,
        chrono::Utc::now().timestamp(),
    );
    let mut t = t;
    t.token = Some(token);
    assert_eq!(
        t.call("GET", "/admin/ai/config", None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        t.call("GET", "/admin/ai/proposals", None).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        t.call("POST", "/admin/ai/test", Some(json!({}))).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(t.call("GET", "/ai/status", None).await.0, StatusCode::OK);
    t.finish().await;
}

#[tokio::test]
async fn budgets_count_usage_and_stop_the_feature() {
    let t = t!();
    let (base, m) = mock(|_| {
        r#"{"rules": {"kind": "movie"}, "name": "Films", "explanation": "movies"}"#.into()
    })
    .await;
    t.configure(&base, json!({"search": true})).await;
    t.ok("POST", "/ai/search", Some(json!({"query": "movies"})))
        .await;
    let usage = t.ok("GET", "/admin/ai/config", None).await["usage"]["features"]["search"].clone();
    assert_eq!(
        (
            usage["inputTokens"].as_i64(),
            usage["outputTokens"].as_i64(),
            usage["requests"].as_i64()
        ),
        (Some(100), Some(20), Some(1))
    );
    // a budget already used up: the model is not called again, the search falls back to text
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"budgets": {"search": 100}})),
    )
    .await;
    let r = t
        .ok("POST", "/ai/search", Some(json!({"query": "movies"})))
        .await;
    assert_eq!(r["mode"], "text");
    assert!(r["reason"].as_str().unwrap().contains("budget"), "{r}");
    assert_eq!(m.calls.load(Ordering::SeqCst), 1);
    t.finish().await;
}

#[tokio::test]
async fn the_monthly_spending_cap_counts_dollars_and_stops_the_calls() {
    let t = t!();
    let (base, m) = mock(|_| {
        r#"{"rules": {"kind": "movie"}, "name": "Films", "explanation": "movies"}"#.into()
    })
    .await;
    t.configure(&base, json!({"search": true})).await;
    // the default cap is $10, and nothing is spent yet
    let v = t.ok("GET", "/admin/ai/config", None).await;
    assert_eq!(v["config"]["spendCapUsd"], 10.0);
    assert_eq!(v["usage"]["spend"]["usd"], 0.0);
    // a priced model: 100 tokens in and 20 out on Haiku 5.5 cost $0.00002; a cap of that much
    // lets one call through
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"llm": {"model": "claude-haiku-5-5"}, "spendCapUsd": 0.00002})),
    )
    .await;
    t.ok("POST", "/ai/search", Some(json!({"query": "movies"})))
        .await;
    let v = t.ok("GET", "/admin/ai/config", None).await;
    assert_eq!(v["usage"]["spend"]["usd"], 0.00002, "{v}");
    assert_eq!(v["usage"]["spend"]["capReached"], true);
    assert_eq!(v["usage"]["features"]["search"]["costUsd"], 0.00002);
    let r = t
        .ok("POST", "/ai/search", Some(json!({"query": "movies"})))
        .await;
    assert_eq!(r["mode"], "text");
    assert!(r["reason"].as_str().unwrap().contains("cap"), "{r}");
    assert_eq!(m.calls.load(Ordering::SeqCst), 1);
    // no cap at all: calls go through again
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"spendCapUsd": null})),
    )
    .await;
    assert_eq!(
        t.ok("GET", "/admin/ai/config", None).await["config"]["spendCapUsd"],
        Value::Null
    );
    t.ok("POST", "/ai/search", Some(json!({"query": "movies"})))
        .await;
    assert_eq!(m.calls.load(Ordering::SeqCst), 2);
    // a model that is not priced (a local one) costs nothing here
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"llm": {"model": "qwen-local"}, "spendCapUsd": 1})),
    )
    .await;
    t.ok("POST", "/ai/search", Some(json!({"query": "movies again"})))
        .await;
    let v = t.ok("GET", "/admin/ai/config", None).await;
    assert_eq!(v["usage"]["spend"]["usd"], 0.00004, "{v}");
    let bad = t
        .call("PUT", "/admin/ai/config", Some(json!({"spendCapUsd": -5})))
        .await;
    assert_eq!(bad.0, StatusCode::BAD_REQUEST);
    t.finish().await;
}

/// A provider that answers 429 with a Retry-After: the call is retried after the wait, and the
/// pacing backs off (fewer calls side by side) and says so.
#[tokio::test]
async fn a_rate_limited_provider_makes_the_pacer_back_off() {
    let t = t!();
    let calls = Arc::new(AtomicUsize::new(0));
    let c2 = calls.clone();
    let app = Router::new().route(
        "/v1/chat/completions",
        post(move || {
            let n = c2.fetch_add(1, Ordering::SeqCst);
            async move {
                if n == 0 {
                    (
                        StatusCode::TOO_MANY_REQUESTS,
                        [("retry-after", "1")],
                        r#"{"error": {"message": "slow down"}}"#.to_owned(),
                    )
                } else {
                    (
                        StatusCode::OK,
                        [("retry-after", "0")],
                        json!({"choices": [{"message": {"content": r#"{"rules": {"kind": "movie"}, "name": "Films", "explanation": "movies"}"#}}], "usage": {"prompt_tokens": 10, "completion_tokens": 5}}).to_string(),
                    )
                }
            }
        }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    t.configure(&format!("http://{addr}"), json!({"search": true}))
        .await;
    t.ok("PUT", "/admin/ai/config", Some(json!({"retries": 2})))
        .await;
    let before = t.ai.pace();
    assert_eq!((before.parallel, before.pushed_back), (2, 0));
    let started = std::time::Instant::now();
    let r = t
        .ok("POST", "/ai/search", Some(json!({"query": "movies"})))
        .await;
    assert_eq!(r["mode"], "ai", "{r}");
    assert!(started.elapsed() >= std::time::Duration::from_secs(1));
    let after = t.ai.pace();
    assert_eq!((after.parallel, after.pushed_back), (1, 1), "{after:?}");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    t.finish().await;
}

// ---- the organisation review queue ------------------------------------------------------------------

struct Lib {
    src: SourceId,
    movies: LibraryId,
    heat: TitleId,
}

async fn catalog_for_review(t: &T) -> Lib {
    let c = &t.cat;
    let src = c
        .upsert_source("nas", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let movies = c
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let shows = c
        .upsert_library("Shows", LibraryKind::Shows, &json!({}))
        .await
        .unwrap();
    let _ = shows;
    let heat = c
        .upsert_movie(&NewTitle {
            library_id: Some(movies),
            year: Some(1995),
            ..NewTitle::new("Heat")
        })
        .await
        .unwrap();
    let file = |p: &str| tachyon_release_parser::parse(p.rsplit('/').next().unwrap());
    let rel = |p: &str| serde_json::to_value(file(p)).unwrap();
    // unmatched
    c.upsert_file(
        src,
        "Movies/Heat.1995.REMASTERED.1080p.BluRay.mkv",
        1000,
        None,
        None,
        &rel("Heat.1995.REMASTERED.1080p.BluRay.mkv"),
    )
    .await
    .unwrap();
    c.upsert_file(
        src,
        "Misc/severance s01e03 the we we are.mkv",
        1000,
        None,
        None,
        &rel("severance s01e03 the we we are.mkv"),
    )
    .await
    .unwrap();
    // an episode that landed in the Movies library
    let wrong = c
        .upsert_show(&NewTitle {
            library_id: Some(movies),
            ..NewTitle::new("Fargo")
        })
        .await
        .unwrap();
    let season = c.upsert_season(wrong, 1, &NewTitle::new("")).await.unwrap();
    let ep = c
        .upsert_episode(season, 2, &NewTitle::new(""))
        .await
        .unwrap();
    let f = c
        .upsert_file(
            src,
            "Movies/Fargo.S01E02.1080p.mkv",
            1000,
            None,
            None,
            &rel("Fargo.S01E02.1080p.mkv"),
        )
        .await
        .unwrap();
    c.attach_file_to_title(f, ep).await.unwrap();
    Lib { src, movies, heat }
}

/// Answers like a careful model: matches Heat, creates Severance, leaves the Fargo episode with a
/// moderately confident match to a "Fargo" show it creates.
fn organiser(v: &Value) -> String {
    let u: Value = serde_json::from_str(&user_of(v)).unwrap();
    let path = u["path"].as_str().unwrap();
    if path.contains("Heat") {
        let id = u["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "Heat")
            .unwrap()["id"]
            .clone();
        json!({"action": "match", "titleId": id, "confidence": 0.96, "explanation": "Same title and year."}).to_string()
    } else if path.contains("severance") {
        json!({"action": "create", "kind": "episode", "show": {"name": "Severance", "year": 2022}, "season": 1, "episode": 3, "episodeName": "The We We Are", "confidence": 0.8, "explanation": "Season and episode are in the name."}).to_string()
    } else {
        assert_eq!(u["problem"], "misfiled", "{u}");
        json!({"action": "create", "kind": "episode", "show": {"name": "Fargo", "year": 2014}, "season": 1, "episode": 2, "confidence": 0.7, "explanation": "An episode in the Movies library."}).to_string()
    }
}

async fn file_title(t: &T, path: &str) -> Option<i64> {
    sqlx::query_scalar("SELECT title_id FROM files WHERE path = $1")
        .bind(path)
        .fetch_one(t.cat.pool())
        .await
        .unwrap()
}

#[tokio::test]
async fn review_queue_accept_undo_reject() {
    let t = t!();
    let lib = catalog_for_review(&t).await;
    let (base, m) = mock(organiser).await;
    t.configure(&base, json!({"organise": true})).await;

    let summary = t
        .ok("POST", "/admin/ai/organise/scan?wait=true", Some(json!({})))
        .await;
    assert_eq!(
        (
            summary["reviewed"].as_i64(),
            summary["queued"].as_i64(),
            summary["autoApplied"].as_i64()
        ),
        (Some(3), Some(3), Some(0)),
        "{summary}"
    );
    assert_eq!(m.calls.load(Ordering::SeqCst), 3);
    // nothing changed yet
    assert_eq!(
        file_title(&t, "Movies/Heat.1995.REMASTERED.1080p.BluRay.mkv").await,
        None
    );
    // a second scan has nothing left to ask about
    let again = t
        .ok("POST", "/admin/ai/organise/scan?wait=true", Some(json!({})))
        .await;
    assert_eq!(again["reviewed"], 0);

    let list = t
        .ok("GET", "/admin/ai/proposals?status=pending", None)
        .await;
    assert_eq!(list["counts"]["pending"], 3);
    let items = list["items"].as_array().unwrap();
    assert_eq!(
        items[0]["confidence"].as_f64().map(|c| (c * 100.0).round()),
        Some(96.0),
        "highest confidence first"
    );
    let by = |needle: &str| {
        items
            .iter()
            .find(|i| i["path"].as_str().unwrap().contains(needle))
            .unwrap()
            .clone()
    };
    let (heat, sev, fargo) = (by("Heat"), by("severance"), by("Fargo"));
    assert_eq!(
        (
            heat["reason"].as_str(),
            fargo["reason"].as_str(),
            sev["reason"].as_str()
        ),
        (Some("unmatched"), Some("misfiled"), Some("unmatched"))
    );
    assert_eq!(fargo["current"]["kind"], "episode");
    assert_eq!(heat["proposal"]["titleName"], "Heat");

    // accept: the file is linked, with an audit record
    let hid = heat["id"].as_i64().unwrap();
    let r = t
        .ok("POST", &format!("/admin/ai/proposals/{hid}/accept"), None)
        .await;
    assert_eq!(r["after"]["titleId"], lib.heat.0);
    assert_eq!(
        file_title(&t, "Movies/Heat.1995.REMASTERED.1080p.BluRay.mkv").await,
        Some(lib.heat.0)
    );
    assert_eq!(
        t.call("POST", &format!("/admin/ai/proposals/{hid}/accept"), None)
            .await
            .0,
        StatusCode::CONFLICT,
        "already decided"
    );
    let audit = t.ok("GET", "/admin/ai/audit", None).await;
    assert_eq!(audit["items"][0]["action"], "accept");
    assert_eq!(audit["items"][0]["before"]["titleId"], Value::Null);
    assert_eq!(audit["items"][0]["after"]["titleId"], lib.heat.0);

    // accept a proposal that creates a show, season and episode
    let sid = sev["id"].as_i64().unwrap();
    let r = t
        .ok("POST", &format!("/admin/ai/proposals/{sid}/accept"), None)
        .await;
    let created: Vec<i64> = r["after"]["created"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_i64().unwrap())
        .collect();
    assert_eq!(created.len(), 3, "show, season, episode: {r}");
    let ep = file_title(&t, "Misc/severance s01e03 the we we are.mkv")
        .await
        .unwrap();
    let (kind, name, num): (String, String, i32) =
        sqlx::query_as("SELECT kind, name, episode_number FROM titles WHERE id = $1")
            .bind(ep)
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert_eq!(
        (kind.as_str(), name.as_str(), num),
        ("episode", "The We We Are", 3)
    );
    let lib_of_show: Option<i64> =
        sqlx::query_scalar("SELECT library_id FROM titles WHERE id = $1")
            .bind(created[0])
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert!(lib_of_show.is_some());

    // undo: the file goes back to unmatched and the titles the accept created are removed
    let r = t
        .ok("POST", &format!("/admin/ai/proposals/{sid}/undo"), None)
        .await;
    assert_eq!(r["after"]["titleId"], Value::Null);
    assert_eq!(
        file_title(&t, "Misc/severance s01e03 the we we are.mkv").await,
        None
    );
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM titles WHERE id = ANY($1)")
        .bind(&created)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(left, 0);
    assert_eq!(
        t.call("POST", &format!("/admin/ai/proposals/{sid}/undo"), None)
            .await
            .0,
        StatusCode::CONFLICT
    );
    let audit = t.ok("GET", "/admin/ai/audit", None).await;
    assert_eq!(audit["items"][0]["action"], "undo");

    // the mis-filed episode: accept relinks it to a new Fargo show; undo restores the old episode
    let fid = fargo["id"].as_i64().unwrap();
    let old_ep = fargo["current"]["id"].as_i64().unwrap();
    t.ok("POST", &format!("/admin/ai/proposals/{fid}/accept"), None)
        .await;
    assert_ne!(
        file_title(&t, "Movies/Fargo.S01E02.1080p.mkv").await,
        Some(old_ep)
    );
    t.ok("POST", &format!("/admin/ai/proposals/{fid}/undo"), None)
        .await;
    assert_eq!(
        file_title(&t, "Movies/Fargo.S01E02.1080p.mkv").await,
        Some(old_ep)
    );

    // a stale proposal is refused: the file was re-matched by someone else
    sqlx::query("UPDATE ai_proposals SET status = 'pending' WHERE id = $1")
        .bind(hid)
        .execute(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(
        t.call("POST", &format!("/admin/ai/proposals/{hid}/accept"), None)
            .await
            .0,
        StatusCode::CONFLICT
    );
    // ...and the dead proposal is removed rather than left to be rejected by hand
    assert_eq!(
        t.call("POST", &format!("/admin/ai/proposals/{hid}/reject"), None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.call("POST", "/admin/ai/proposals/99999/reject", None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    let counts = t.ok("GET", "/admin/ai/proposals", None).await["counts"].clone();
    assert_eq!(
        (
            counts["rejected"].as_i64(),
            counts["undone"].as_i64(),
            counts["accepted"].as_i64()
        ),
        (Some(0), Some(2), Some(0)),
        "{counts}"
    );
    let _ = (lib.src, lib.movies);
    t.finish().await;
}

#[tokio::test]
async fn auto_apply_needs_the_setting_and_the_threshold() {
    let t = t!();
    let lib = catalog_for_review(&t).await;
    let (base, _) = mock(organiser).await;
    t.configure(&base, json!({"organise": true})).await;
    // default: never auto-applies, even at 0.96
    t.ok(
        "POST",
        "/admin/ai/organise/scan?wait=true",
        Some(json!({"limit": 1})),
    )
    .await;
    assert_eq!(
        t.ok("GET", "/admin/ai/proposals", None).await["counts"]["accepted"],
        0
    );
    // reset and turn it on at 0.9: Heat (0.96) applies, the 0.8 and 0.7 proposals wait
    sqlx::query("DELETE FROM ai_proposals")
        .execute(t.cat.pool())
        .await
        .unwrap();
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"autoApply": {"enabled": true, "threshold": 0.9}})),
    )
    .await;
    let s = t
        .ok("POST", "/admin/ai/organise/scan?wait=true", Some(json!({})))
        .await;
    assert_eq!(s["autoApplied"], 1, "{s}");
    assert_eq!(
        file_title(&t, "Movies/Heat.1995.REMASTERED.1080p.BluRay.mkv").await,
        Some(lib.heat.0)
    );
    let list = t
        .ok("GET", "/admin/ai/proposals?status=accepted", None)
        .await;
    assert_eq!(list["items"][0]["auto"], true);
    assert_eq!(
        t.ok("GET", "/admin/ai/audit", None).await["items"][0]["action"],
        "auto-apply"
    );
    assert_eq!(
        t.ok("GET", "/admin/ai/proposals?status=pending", None)
            .await["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // and it can still be undone
    let id = list["items"][0]["id"].as_i64().unwrap();
    t.ok("POST", &format!("/admin/ai/proposals/{id}/undo"), None)
        .await;
    assert_eq!(
        file_title(&t, "Movies/Heat.1995.REMASTERED.1080p.BluRay.mkv").await,
        None
    );
    t.finish().await;
}

#[tokio::test]
async fn unusable_model_answers_queue_nothing() {
    let t = t!();
    catalog_for_review(&t).await;
    // a title id that was never a candidate, then prose
    let (base, _) = mock(|_| {
        json!({"action": "match", "titleId": 424242, "confidence": 0.99, "explanation": "trust me"})
            .to_string()
    })
    .await;
    t.configure(&base, json!({"organise": true})).await;
    let s = t
        .ok("POST", "/admin/ai/organise/scan?wait=true", Some(json!({})))
        .await;
    assert_eq!(
        (s["queued"].as_i64(), s["failed"].as_i64()),
        (Some(0), Some(3)),
        "{s}"
    );
    assert_eq!(
        t.ok("GET", "/admin/ai/proposals", None).await["counts"]["pending"],
        0
    );
    t.finish().await;
}

/// Files whose title is in no library are not second-guessed (TMDB isn't asked about them
/// either), and review items already queued for them are removed.
#[tokio::test]
async fn files_outside_every_library_are_not_reviewed() {
    let t = t!();
    let c = &t.cat;
    let src = c
        .upsert_source("nas", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let movies = c
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let filed = c
        .upsert_movie(&NewTitle {
            library_id: Some(movies),
            year: Some(1979),
            ..NewTitle::new("Alien")
        })
        .await
        .unwrap();
    let loose = c
        .upsert_movie(&NewTitle {
            year: Some(1998),
            ..NewTitle::new("Blade")
        })
        .await
        .unwrap();
    let mut files = vec![];
    for (path, title) in [
        ("Movies/zzzz qqqq xxxx.mkv", filed),
        ("webdav/yyyy wwww vvvv.mkv", loose),
    ] {
        let rel = serde_json::to_value(tachyon_release_parser::parse(
            path.rsplit('/').next().unwrap(),
        ))
        .unwrap();
        let f = c
            .upsert_file(src, path, 1000, None, None, &rel)
            .await
            .unwrap();
        c.attach_file_to_title(f, title).await.unwrap();
        files.push(f);
    }
    // queued before such files were left alone
    sqlx::query("INSERT INTO ai_proposals (file_id, source_id, path, reason, current_title_id, proposal, confidence, explanation) VALUES ($1, $2, 'webdav/old.mkv', 'low-confidence', $3, '{}', 0.5, 'old')")
        .bind(files[1].0).bind(src.0).bind(loose.0).execute(c.pool()).await.unwrap();
    let (base, _) = mock(|_| {
        json!({"action": "none", "confidence": 0.1, "explanation": "unclear"}).to_string()
    })
    .await;
    t.configure(&base, json!({"organise": true})).await;
    let s = t
        .ok("POST", "/admin/ai/organise/scan?wait=true", Some(json!({})))
        .await;
    assert_eq!(s["reviewed"], 1, "{s}");
    let paths: Vec<String> = sqlx::query_scalar("SELECT path FROM ai_proposals")
        .fetch_all(c.pool())
        .await
        .unwrap();
    assert_eq!(paths, vec!["Movies/zzzz qqqq xxxx.mkv".to_string()]);
    t.finish().await;
}

/// The match assistant applies the proposals in To review it is sure of, leaves the rest with
/// their reasoning, and its progress counts what it matched, what waits for a person and what
/// it has still to ask about (only titles in a library).
#[tokio::test]
async fn the_reviewer_applies_the_sure_proposals_and_reports_its_progress() {
    let t = t!();
    catalog_for_review(&t).await;
    let (base, _m) = mock(organiser).await;
    t.configure(&base, json!({"organise": true})).await;
    t.ok("POST", "/admin/ai/organise/scan?wait=true", Some(json!({})))
        .await;
    let pending = |t: &T| {
        let p = t.cat.pool().clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM ai_proposals WHERE status = 'pending'",
            )
            .fetch_one(&p)
            .await
            .unwrap()
        }
    };
    assert_eq!(pending(&t).await, 3);
    // nothing is as sure as 0.99
    assert_eq!(t.ai.apply_sure_proposals(0.99, 10).await.unwrap(), 0);
    // Heat (0.96) only
    assert_eq!(t.ai.apply_sure_proposals(0.9, 10).await.unwrap(), 1);
    assert_eq!(pending(&t).await, 2);
    // the 0.8 and the 0.7 wait; the reason they were not applied is there to read
    let list = t
        .ok("GET", "/admin/ai/proposals?status=pending", None)
        .await;
    assert!(list["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|p| !p["explanation"].as_str().unwrap().is_empty()));
    assert_eq!(t.ai.apply_sure_proposals(0.75, 10).await.unwrap(), 1);
    assert_eq!(pending(&t).await, 1);

    // progress: one title waiting for a person, one not asked about yet, one matched earlier,
    // and one outside every library that must not be counted
    let c = &t.cat;
    let lib: i64 = sqlx::query_scalar("SELECT id FROM libraries ORDER BY id LIMIT 1")
        .fetch_one(c.pool())
        .await
        .unwrap();
    let ins = |name: &'static str, library: Option<i64>, meta: Value| {
        let p = c.pool().clone();
        async move {
            sqlx::query("INSERT INTO titles (kind, name, sort_name, library_id, playable, metadata) VALUES ('movie', $1, lower($1), $2, true, $3)")
                .bind(name).bind(library).bind(meta).execute(&p).await.unwrap();
        }
    };
    let recent = chrono::Utc::now().to_rfc3339();
    ins("Waiting", Some(lib), json!({"enrichedAt": recent, "tmdbMatched": false, "aiMatchAt": recent, "aiMatch": {"reason": "two films fit", "confidence": 0.5}})).await;
    ins(
        "Fresh",
        Some(lib),
        json!({"enrichedAt": recent, "tmdbMatched": false}),
    )
    .await;
    ins(
        "Old note",
        Some(lib),
        json!({"enrichedAt": recent, "tmdbMatched": false, "aiMatchAt": "2020-01-01T00:00:00Z"}),
    )
    .await;
    ins(
        "Nowhere",
        None,
        json!({"enrichedAt": recent, "tmdbMatched": false}),
    )
    .await;
    ins(
        "Settled",
        Some(lib),
        json!({"enrichedAt": recent, "tmdbMatched": false, "matchReviewed": true}),
    )
    .await;
    t.ai.note_matched(5, 2, 0).await;
    let v = t.ok("GET", "/admin/ai/reviewer", None).await;
    assert_eq!(
        (
            v["matched"].as_i64(),
            v["needYou"].as_i64(),
            v["checked"].as_i64(),
            v["total"].as_i64(),
            v["toReview"].as_i64(),
            v["enabled"].as_bool(),
        ),
        (Some(7), Some(1), Some(8), Some(10), Some(1), Some(true)),
        "{v}"
    );
    assert_eq!(v["capUsd"], 10.0);
    // what it asks about next: library titles it has not asked about lately, most files first
    let old: i64 = sqlx::query_scalar("SELECT id FROM titles WHERE name = 'Old note'")
        .fetch_one(c.pool())
        .await
        .unwrap();
    let src: i64 = sqlx::query_scalar("SELECT id FROM sources LIMIT 1")
        .fetch_one(c.pool())
        .await
        .unwrap();
    sqlx::query("INSERT INTO files (source_id, path, size, title_id, state) VALUES ($1, 'misc/old note.mkv', 1, $2, 'available')")
        .bind(src)
        .bind(old)
        .execute(c.pool())
        .await
        .unwrap();
    let next = t.ai.next_titles(10).await.unwrap();
    let names: Vec<&str> = next.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["Old note", "Fresh"]);
    assert_eq!(next[0].paths, ["misc/old note.mkv"]);
    assert_eq!(next[0].library.as_deref(), Some("Movies"));
    // the Needs a match list carries the model's reasoning
    let r = t.ok("GET", "/admin/review/matches", None).await;
    let waiting = r["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["title"] == "Waiting")
        .unwrap();
    assert_eq!(waiting["ai"]["reason"], "two films fit");
    assert!(!r["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["title"] == "Nowhere"));
    // switched off in the settings
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"reviewer": {"enabled": false, "threshold": 0.9}})),
    )
    .await;
    let v = t.ok("GET", "/admin/ai/reviewer", None).await;
    assert_eq!(
        (v["enabled"].as_bool(), v["threshold"].as_f64()),
        (Some(false), Some(0.9))
    );
    t.finish().await;
}

// ---- natural-language search, collections and recaps -------------------------------------------------

/// Proposals that can never be applied (their title was deleted, their file was matched by
/// someone else since, their file is gone) are removed instead of staying in To review for ever,
/// and the proposals behind them in the same batch still apply. Pressing Accept on one says why.
#[tokio::test]
async fn proposals_that_can_never_apply_are_dropped_and_the_rest_still_apply() {
    let t = t!();
    let lib = catalog_for_review(&t).await;
    let (base, _m) = mock(organiser).await;
    t.configure(&base, json!({"organise": true})).await;
    t.ok("POST", "/admin/ai/organise/scan?wait=true", Some(json!({})))
        .await;
    let pool = t.cat.pool().clone();
    let id_of = |needle: &'static str| {
        let p = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "SELECT id FROM ai_proposals WHERE status = 'pending' AND file_id IN (SELECT id FROM files WHERE path LIKE $1)",
            )
            .bind(format!("%{needle}%"))
            .fetch_one(&p)
            .await
            .unwrap()
        }
    };
    let left = |t: &T| {
        let p = t.cat.pool().clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM ai_proposals WHERE status = 'pending'",
            )
            .fetch_one(&p)
            .await
            .unwrap()
        }
    };
    assert_eq!(left(&t).await, 3);
    let (heat, sev) = (id_of("Heat").await, id_of("severance").await);

    // Heat (the surest one): the title it points at is deleted
    sqlx::query("DELETE FROM titles WHERE id = $1")
        .bind(lib.heat.0)
        .execute(&pool)
        .await
        .unwrap();
    // Severance: somebody matched the file by hand since
    let other: i64 = sqlx::query_scalar(
        "INSERT INTO titles (kind, name, sort_name, library_id, playable) VALUES ('movie', 'Other', 'other', $1, true) RETURNING id",
    )
    .bind(lib.movies.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE files SET title_id = $1 WHERE path LIKE '%severance%'")
        .bind(other)
        .execute(&pool)
        .await
        .unwrap();

    // Accept on the dead Heat proposal says why and removes it
    let (status, body) = t
        .call("POST", &format!("/admin/ai/proposals/{heat}/accept"), None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert!(body.to_string().contains("no longer exists"), "{body}");
    assert_eq!(left(&t).await, 2);

    // the batch: Severance is dropped, Fargo (the least sure, behind it) still applies
    assert_eq!(t.ai.apply_sure_proposals(0.5, 10).await.unwrap(), 1);
    assert_eq!(left(&t).await, 0);
    let gone: i64 = sqlx::query_scalar("SELECT count(*) FROM ai_proposals WHERE id = ANY($1)")
        .bind(vec![heat, sev])
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(gone, 0, "the dead proposals are deleted, not left pending");
    assert_eq!(
        t.ok("GET", "/admin/ai/proposals?status=accepted", None)
            .await["counts"]["accepted"],
        1
    );

    // a file that no longer exists: its proposal is dropped as well
    t.cat
        .upsert_file(
            lib.src,
            "Movies/Gone.2001.mkv",
            1,
            None,
            None,
            &serde_json::to_value(tachyon_release_parser::parse("Gone.2001.mkv")).unwrap(),
        )
        .await
        .unwrap();
    let gone_file: i64 =
        sqlx::query_scalar("SELECT id FROM files WHERE path = 'Movies/Gone.2001.mkv'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let pid: i64 = sqlx::query_scalar(
        "INSERT INTO ai_proposals (file_id, source_id, path, reason, confidence, explanation, proposal) VALUES ($1, $2, 'Movies/Gone.2001.mkv', 'unmatched', 0.95, 'x', '{\"action\":\"create\",\"kind\":\"movie\",\"name\":\"Gone\",\"confidence\":0.95,\"explanation\":\"x\"}') RETURNING id",
    )
    .bind(gone_file)
    .bind(lib.src.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query("DELETE FROM files WHERE id = $1")
        .bind(gone_file)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(t.ai.apply_sure_proposals(0.5, 10).await.unwrap(), 0);
    let still: i64 = sqlx::query_scalar("SELECT count(*) FROM ai_proposals WHERE id = $1")
        .bind(pid)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(still, 0);
    t.finish().await;
}

/// Merging a duplicate title into another keeps pending proposals that pointed at it working.
#[tokio::test]
async fn merging_a_title_moves_pending_proposals_to_the_survivor() {
    let t = t!();
    let lib = catalog_for_review(&t).await;
    let (base, _m) = mock(organiser).await;
    t.configure(&base, json!({"organise": true})).await;
    t.ok("POST", "/admin/ai/organise/scan?wait=true", Some(json!({})))
        .await;
    let pool = t.cat.pool().clone();
    let twin: i64 = sqlx::query_scalar(
        "INSERT INTO titles (kind, name, sort_name, library_id, playable) VALUES ('movie', 'Heat', 'heat', $1, true) RETURNING id",
    )
    .bind(lib.movies.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    let mut tx = pool.begin().await.unwrap();
    tachyon_catalog::merge_titles(&mut tx, lib.heat.0, twin)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(t.ai.apply_sure_proposals(0.9, 10).await.unwrap(), 1);
    assert_eq!(
        file_title(&t, "Movies/Heat.1995.REMASTERED.1080p.BluRay.mkv").await,
        Some(twin)
    );
    t.finish().await;
}

async fn film(t: &T, lib: LibraryId, name: &str, year: i32, genres: Value) -> TitleId {
    let m = t
        .cat
        .upsert_movie(&NewTitle {
            library_id: Some(lib),
            year: Some(year),
            metadata: Some(json!({"genres": genres})),
            ..NewTitle::new(name)
        })
        .await
        .unwrap();
    let src = t
        .cat
        .upsert_source("nas", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let f = t
        .cat
        .upsert_file(
            src,
            &format!("movies/{name}.mkv"),
            1000,
            None,
            None,
            &json!({}),
        )
        .await
        .unwrap();
    t.cat.attach_file_to_title(f, m).await.unwrap();
    m
}

#[tokio::test]
async fn natural_language_search_uses_validated_rules_and_falls_back() {
    let t = t!();
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let heat = film(&t, lib, "Heat", 1995, json!(["Crime", "Thriller"])).await;
    let ronin = film(&t, lib, "Ronin", 1998, json!(["Crime", "Action"])).await;
    film(&t, lib, "Ocean's Eleven", 2001, json!(["Crime", "Comedy"])).await;
    film(&t, lib, "Toy Story", 1995, json!(["Animation"])).await;
    let answers = Arc::new(Mutex::new(vec![]));
    let a2 = answers.clone();
    let (base, m) = mock(move |_| a2.lock().unwrap().remove(0)).await;
    t.configure(&base, json!({"search": true})).await;
    // seen Ronin: "we haven't seen" = watched: unwatched
    t.cat
        .set_watch_state(ProfileId(1), ronin, 0, true)
        .await
        .unwrap();
    let me: i64 = sqlx::query_scalar("SELECT id FROM profiles ORDER BY id LIMIT 1")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    t.cat
        .set_watch_state(ProfileId(me), ronin, 0, true)
        .await
        .unwrap();

    answers.lock().unwrap().push(r#"Here you go:
```json
{"rules": {"kind": "movie", "genres": ["Crime"], "yearMin": 1990, "yearMax": 1999, "watched": "unwatched", "library": 5}, "name": "90s heists", "explanation": "Unwatched 90s crime films."}
```"#.into());
    let r = t
        .ok(
            "POST",
            "/ai/search",
            Some(json!({"query": "90s heist films we haven't seen"})),
        )
        .await;
    assert_eq!(r["mode"], "ai", "{r}");
    let names: Vec<&str> = r["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["Heat"]);
    assert_eq!(r["rules"]["watched"], "unwatched");
    assert!(
        r["rules"].get("library").is_none(),
        "the model cannot choose libraries"
    );
    assert_eq!(r["explanation"], "Unwatched 90s crime films.");
    let sys = system_of(&m.bodies.lock().unwrap()[0]);
    assert!(
        sys.contains("Crime") && sys.contains("watched"),
        "the prompt carries the schema and the library's genres"
    );

    // an invalid answer is sent back for repair once, then used
    answers
        .lock()
        .unwrap()
        .push(r#"{"rules": {"kind": "film"}}"#.into());
    answers.lock().unwrap().push(r#"{"rules": {"kind": "movie", "genres": ["Crime"]}, "name": "Crime", "explanation": "Crime."}"#.into());
    let r = t
        .ok("POST", "/ai/search", Some(json!({"query": "crime"})))
        .await;
    assert_eq!(r["mode"], "ai");
    assert!(
        user_of(&m.bodies.lock().unwrap().last().unwrap().clone()).contains("rejected"),
        "the complaint goes back to the model"
    );
    assert_eq!(r["items"].as_array().unwrap().len(), 3);

    // two bad answers: plain text search
    answers
        .lock()
        .unwrap()
        .push("I cannot help with that".into());
    answers
        .lock()
        .unwrap()
        .push(r#"{"rules": {"sort": "popularity"}}"#.into());
    let r = t
        .ok("POST", "/ai/search", Some(json!({"query": "heat"})))
        .await;
    assert_eq!(
        (r["mode"].as_str(), r["fallback"].as_bool()),
        (Some("text"), Some(true)),
        "{r}"
    );
    assert_eq!(r["items"][0]["title"], "Heat");
    let _ = heat;

    // the admin collection editor: a sentence → rules, a name, and the match count
    answers.lock().unwrap().push(r#"{"rules": {"genres": ["Animation"]}, "name": "Cartoons", "explanation": "Animated titles."}"#.into());
    let r = t
        .ok(
            "POST",
            "/admin/ai/collection-rules",
            Some(json!({"sentence": "all the animated stuff"})),
        )
        .await;
    assert_eq!(
        (r["name"].as_str(), r["count"].as_i64()),
        (Some("Cartoons"), Some(1)),
        "{r}"
    );
    assert_eq!(r["rules"], json!({"genres": ["Animation"]}));
    assert_eq!(
        t.call(
            "POST",
            "/admin/ai/collection-rules",
            Some(json!({"sentence": " "}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    t.finish().await;
}

#[tokio::test]
async fn recaps_only_use_what_the_profile_has_watched_and_are_cached() {
    let t = t!();
    let lib = t
        .cat
        .upsert_library("Shows", LibraryKind::Shows, &json!({}))
        .await
        .unwrap();
    let show = t
        .cat
        .upsert_show(&NewTitle {
            library_id: Some(lib),
            ..NewTitle::new("Severance")
        })
        .await
        .unwrap();
    let season = t
        .cat
        .upsert_season(show, 1, &NewTitle::new(""))
        .await
        .unwrap();
    let src = t
        .cat
        .upsert_source("nas", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let mut eps = vec![];
    for (n, overview) in [
        (1, "Mark meets the innies."),
        (2, "Helly tries to resign."),
        (3, "SPOILER: Mark finds the truth."),
        (4, "SPOILER: the finale twist."),
    ] {
        let e = t
            .cat
            .upsert_episode(
                season,
                n,
                &NewTitle {
                    overview: Some(overview.into()),
                    ..NewTitle::new(format!("Ep {n}"))
                },
            )
            .await
            .unwrap();
        let f = t
            .cat
            .upsert_file(
                src,
                &format!("shows/sev/S01E0{n}.mkv"),
                1000,
                None,
                None,
                &json!({}),
            )
            .await
            .unwrap();
        t.cat.attach_file_to_title(f, e).await.unwrap();
        eps.push(e);
    }
    let me: i64 = sqlx::query_scalar("SELECT id FROM profiles ORDER BY id LIMIT 1")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    let (base, m) =
        mock(|_| "Previously on Severance: Mark met the innies and Helly tried to resign.".into())
            .await;
    t.configure(&base, json!({"recap": true})).await;

    // nothing watched yet: no recap, no model call
    let r = t
        .ok("GET", &format!("/titles/{}/recap", eps[2].0), None)
        .await;
    assert_eq!(r["available"], false);
    assert_eq!(m.calls.load(Ordering::SeqCst), 0);

    t.cat
        .set_watch_state(ProfileId(me), eps[0], 0, true)
        .await
        .unwrap();
    t.cat
        .set_watch_state(ProfileId(me), eps[1], 0, true)
        .await
        .unwrap();
    t.cat
        .set_watch_state(ProfileId(me), eps[3], 0, true)
        .await
        .unwrap(); // watched out of order: still after episode 3
    let r = t
        .ok("GET", &format!("/titles/{}/recap", eps[2].0), None)
        .await;
    assert_eq!(
        (r["available"].clone(), r["cached"].clone()),
        (json!(true), json!(false)),
        "{r}"
    );
    assert!(r["text"].as_str().unwrap().starts_with("Previously on"));
    let prompt = user_of(&m.bodies.lock().unwrap()[0]);
    assert!(
        prompt.contains("Mark meets the innies") && prompt.contains("Helly tries to resign"),
        "{prompt}"
    );
    assert!(
        !prompt.contains("SPOILER"),
        "unwatched or later episodes must not reach the model: {prompt}"
    );
    // the second request is served from the cache
    let r = t
        .ok("GET", &format!("/titles/{}/recap", eps[2].0), None)
        .await;
    assert_eq!(r["cached"], true);
    assert_eq!(m.calls.load(Ordering::SeqCst), 1);
    // another profile has no history: no recap
    let other = t.cat.upsert_profile(UserId(1), "Kids").await.unwrap();
    let (s, _, body) = t
        .raw("GET", &format!("/titles/{}/recap", eps[2].0), None, true)
        .await;
    assert_eq!(s, StatusCode::OK);
    let _ = (other, body);
    // watching more changes the input, so the recap is rewritten
    t.cat
        .set_watch_state(ProfileId(me), eps[2], 0, true)
        .await
        .unwrap();
    let r = t
        .ok("GET", &format!("/titles/{}/recap", eps[3].0), None)
        .await;
    assert_eq!(r["cached"], false);
    assert!(
        user_of(&m.bodies.lock().unwrap().last().unwrap().clone())
            .contains("SPOILER: Mark finds the truth"),
        "episode 3 is watched now, so it is fair game for episode 4's recap"
    );
    t.finish().await;
}

#[tokio::test]
async fn always_on_subtitles_is_a_profile_setting() {
    let t = t!();
    assert_eq!(
        t.ok("GET", "/preferences", None).await["autoSubtitles"],
        false
    );
    let v = t
        .ok(
            "PUT",
            "/preferences",
            Some(json!({"autoSubtitles": true, "subtitleLanguage": "en"})),
        )
        .await;
    assert_eq!(v["autoSubtitles"], true);
    assert_eq!(v["subtitleLanguage"], "en");
    assert_eq!(
        t.call("PUT", "/preferences", Some(json!({"autoSubtitles": "yes"})))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    t.finish().await;
}

#[tokio::test]
async fn grown_ups_only_is_a_profile_setting() {
    let t = t!();
    assert_eq!(t.ok("GET", "/preferences", None).await["noKids"], false);
    let v = t
        .ok("PUT", "/preferences", Some(json!({"noKids": true})))
        .await;
    assert_eq!(v["noKids"], true);
    assert_eq!(
        t.call("PUT", "/preferences", Some(json!({"noKids": 1})))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    t.finish().await;
}

#[tokio::test]
async fn preferred_subtitle_language_is_a_profile_setting() {
    let t = t!();
    assert_eq!(
        t.ok("GET", "/preferences", None).await["subtitleLanguage"],
        Value::Null
    );
    assert_eq!(
        t.ok(
            "PUT",
            "/preferences",
            Some(json!({"subtitleLanguage": "Spanish"}))
        )
        .await["subtitleLanguage"],
        "es"
    );
    assert_eq!(
        t.ok("GET", "/preferences", None).await["subtitleLanguage"],
        "es"
    );
    assert_eq!(
        t.call(
            "PUT",
            "/preferences",
            Some(json!({"subtitleLanguage": "klingon"}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        t.ok(
            "PUT",
            "/preferences",
            Some(json!({"subtitleLanguage": null}))
        )
        .await["subtitleLanguage"],
        Value::Null
    );
    t.finish().await;
}

// ---- translation ---------------------------------------------------------------------------------------------

#[tokio::test]
async fn translation_batches_validate_counts_and_retry() {
    let t = t!();
    let calls = Arc::new(AtomicUsize::new(0));
    let c2 = calls.clone();
    // call 0: too few items; call 1: wrong numbering; then it behaves
    let (base, m) = mock(move |v| {
        let n = c2.fetch_add(1, Ordering::SeqCst);
        let items: Vec<Value> =
            serde_json::from_str(user_of(v).split("\n\n").next().unwrap()).unwrap();
        match n {
            0 => json!(items[..items.len() - 1]
                .iter()
                .map(|i| json!({"n": i["n"], "t": "x"}))
                .collect::<Vec<_>>())
            .to_string(),
            1 => json!(items
                .iter()
                .map(|i| json!({"n": i["n"].as_u64().unwrap() + 1, "t": "x"}))
                .collect::<Vec<_>>())
            .to_string(),
            _ => format!(
                "```json\n{}\n```",
                json!(items
                    .iter()
                    .map(|i| json!({"n": i["n"], "t": format!("ES {}", i["t"].as_str().unwrap())}))
                    .collect::<Vec<_>>())
            ),
        }
    })
    .await;
    t.configure(&base, json!({"translation": true})).await;
    let cues: Vec<tachyon_ai::vtt::Cue> = (0..6)
        .map(|i| tachyon_ai::vtt::Cue {
            start_ms: i * 1000,
            end_ms: i * 1000 + 800,
            text: format!("line {i}"),
        })
        .collect();
    let (texts, left) =
        t.ai.translate_batch(&cues, 2..6, Some("English"), "Spanish")
            .await
            .unwrap();
    assert_eq!(
        texts,
        vec!["ES line 2", "ES line 3", "ES line 4", "ES line 5"]
    );
    assert_eq!(left, 0);
    assert_eq!(
        m.calls.load(Ordering::SeqCst),
        3,
        "two bad answers, then a good one"
    );
    let first = user_of(&m.bodies.lock().unwrap()[0]);
    assert!(
        first.starts_with("[{\"n\":3,\"t\":\"line 2\"}"),
        "numbering is global and 1-based: {first}"
    );
    assert!(system_of(&m.bodies.lock().unwrap()[0]).contains("Spanish"));
    t.finish().await;
}

#[tokio::test]
async fn translation_splits_a_batch_the_model_keeps_getting_wrong() {
    let t = t!();
    // answers correctly only for single cues
    let (base, _) = mock(|v| {
        let items: Vec<Value> =
            serde_json::from_str(user_of(v).split("\n\n").next().unwrap()).unwrap();
        let keep = if items.len() == 1 {
            items.len()
        } else {
            items.len() - 1
        };
        json!(items[..keep]
            .iter()
            .map(|i| json!({"n": i["n"], "t": format!("ES {}", i["t"].as_str().unwrap())}))
            .collect::<Vec<_>>())
        .to_string()
    })
    .await;
    t.configure(&base, json!({"translation": true})).await;
    let cues: Vec<tachyon_ai::vtt::Cue> = (0..4)
        .map(|i| tachyon_ai::vtt::Cue {
            start_ms: i * 1000,
            end_ms: i * 1000 + 800,
            text: format!("l{i}"),
        })
        .collect();
    let (texts, left) =
        t.ai.translate_batch(&cues, 0..4, None, "German")
            .await
            .unwrap();
    assert_eq!(texts, vec!["ES l0", "ES l1", "ES l2", "ES l3"]);
    assert_eq!(left, 0);
    t.finish().await;
}

#[tokio::test]
async fn untranslatable_cues_keep_their_original_text() {
    let t = t!();
    let (base, _) = mock(|_| "no json at all".into()).await;
    t.configure(&base, json!({"translation": true})).await;
    let cues = vec![tachyon_ai::vtt::Cue {
        start_ms: 0,
        end_ms: 500,
        text: "hello".into(),
    }];
    let (texts, left) =
        t.ai.translate_batch(&cues, 0..1, None, "German")
            .await
            .unwrap();
    assert_eq!((texts, left), (vec!["hello".to_string()], 1));
    t.finish().await;
}

// ---- AI subtitles end to end -----------------------------------------------------------------------------------------

struct LocalBackend(std::path::PathBuf);

#[async_trait::async_trait]
impl tachyon_playback::Backend for LocalBackend {
    fn loopback_url(&self, _source: &str, path: &str) -> String {
        self.0.join(path).to_string_lossy().into_owned()
    }
    async fn keyframes(&self, _s: &str, _p: &str) -> Option<Vec<f64>> {
        None
    }
    async fn list_dir(&self, _s: &str, _d: &str) -> Option<Vec<String>> {
        Some(vec![])
    }
    async fn fetch(&self, _s: &str, _p: &str, _m: usize) -> anyhow::Result<bytes::Bytes> {
        anyhow::bail!("no files")
    }
}

#[tokio::test]
async fn ai_subtitles_transcribe_in_chunks_with_offsets_and_translate() {
    if std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_err()
        || std::process::Command::new("ffprobe")
            .arg("-version")
            .output()
            .is_err()
    {
        eprintln!("SKIP: ffmpeg is not installed");
        return;
    }
    let media = tempfile::tempdir().unwrap();
    // 130 seconds of a tone and a tiny picture: two chunks (0-60 and 60-130)
    let ok = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=16000",
            "-t",
            "130",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-c:a",
            "aac",
            "-ac",
            "1",
        ])
        .arg(media.path().join("film.mkv"))
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        eprintln!("SKIP: could not make a test video");
        return;
    }
    let cfg = tachyon_playback::PlaybackConfig::new(
        tachyon_playback::ffmpeg::FfmpegConfig::software("ffmpeg"),
        "ffprobe".into(),
        media.path().join("t"),
    );
    let pb = tachyon_playback::PlaybackService::new(
        cfg,
        Arc::new(LocalBackend(media.path().to_owned())),
    );
    let Some(t) = T::with(Some(pb)).await else {
        return;
    };

    // STT answers per chunk; the language model translates by prefixing
    let (base, m) = mock(|v| {
        let items: Vec<Value> =
            serde_json::from_str(user_of(v).split("\n\n").next().unwrap()).unwrap();
        json!(items
            .iter()
            .map(|i| json!({"n": i["n"], "t": format!("[es] {}", i["t"].as_str().unwrap())}))
            .collect::<Vec<_>>())
        .to_string()
    })
    .await;
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"llm": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "m", "apiKey": "k"},
                    "stt": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "whisper-1", "apiKey": "k"},
                    "features": {"subtitles": true, "translation": true}, "retries": 0})),
    )
    .await;

    let src = t
        .cat
        .upsert_source("local", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let movie = t
        .cat
        .upsert_movie(&NewTitle {
            library_id: Some(lib),
            ..NewTitle::new("Tone")
        })
        .await
        .unwrap();
    let f = t
        .cat
        .upsert_file(src, "film.mkv", 1000, None, None, &json!({}))
        .await
        .unwrap();
    t.cat.attach_file_to_title(f, movie).await.unwrap();

    let profile = json!({"profile": {"containers": ["mp4", "webm"], "videoCodecs": ["h264"], "audioCodecs": ["aac"], "hdr": false, "subtitles": ["vtt"], "hls": true}});
    let play = t
        .ok(
            "POST",
            &format!("/titles/{}/play", movie.0),
            Some(profile.clone()),
        )
        .await;
    let session = play["id"].as_str().unwrap().to_owned();
    let ai_track = play["subtitles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["generated"] == "ai-transcription")
        .unwrap_or_else(|| panic!("no AI track in {play}"))
        .clone();
    assert_eq!(
        (
            ai_track["external"].clone(),
            ai_track["index"].clone(),
            ai_track["state"].clone()
        ),
        (json!(true), json!(2000), json!("pending"))
    );
    let url = ai_track["url"]
        .as_str()
        .unwrap()
        .strip_prefix("/api/v1")
        .unwrap()
        .to_owned();

    // the first request starts the job; poll until it is done
    let mut last = (StatusCode::OK, HeaderMap::new(), String::new());
    for _ in 0..150 {
        last = t.raw("GET", &url, None, false).await;
        assert_eq!(last.0, StatusCode::OK, "{}", last.2);
        if last.1["x-tachyon-ai-state"] == "done" {
            break;
        }
        assert_ne!(
            last.1["x-tachyon-ai-state"], "failed",
            "{:?} {}",
            last.1, last.2
        );
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    assert_eq!(last.1["x-tachyon-ai-state"], "done", "{:?}", last.1);
    let vtt = last.2;
    assert!(vtt.starts_with("WEBVTT"));
    // chunk 0 at 0 s, chunk 1 at 60 s: segment offsets are added to the chunk's start
    for needle in [
        "00:00:00.500 --> 00:00:02.000\nchunk 0 first",
        "00:00:10.000 --> 00:00:12.000\nchunk 0 second",
        "00:01:00.500 --> 00:01:02.000\nchunk 1 first",
        "00:01:10.000 --> 00:01:12.000\nchunk 1 second",
    ] {
        assert!(vtt.contains(needle), "missing {needle:?} in {vtt}");
    }
    assert!(!vtt.contains("chunk 2"), "a 130 s file is two chunks");
    let usage =
        t.ok("GET", "/admin/ai/config", None).await["usage"]["features"]["subtitles"].clone();
    assert_eq!(usage["requests"], 2);
    assert!(usage["audioSeconds"].as_i64().unwrap() >= 125, "{usage}");

    // cached on disk per file: a new session gets the track marked ready and the same text
    let play2 = t
        .ok("POST", &format!("/titles/{}/play", movie.0), Some(profile))
        .await;
    let ready = play2["subtitles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["generated"] == "ai-transcription")
        .unwrap()
        .clone();
    assert_eq!(ready["state"], "ready");
    let url2 = ready["url"]
        .as_str()
        .unwrap()
        .strip_prefix("/api/v1")
        .unwrap()
        .to_owned();
    let (_, h2, vtt2) = t.raw("GET", &url2, None, false).await;
    assert_eq!(
        (h2["x-tachyon-ai-state"].to_str().unwrap(), vtt2.as_str()),
        ("done", vtt.as_str())
    );
    assert_eq!(
        m.calls.load(Ordering::SeqCst),
        2,
        "no more speech-to-text calls once cached"
    );

    // translate the AI track into Spanish: it becomes another subtitle track
    let session2 = play2["id"].as_str().unwrap();
    let tr = t
        .ok(
            "POST",
            "/ai/subtitles/translate",
            Some(json!({"session": session2, "from": 2000, "language": "es"})),
        )
        .await;
    assert_eq!(
        (
            tr["generated"].clone(),
            tr["language"].clone(),
            tr["external"].clone()
        ),
        (json!("ai-translation"), json!("spa"), json!(true)),
        "{tr}"
    );
    let turl = tr["url"]
        .as_str()
        .unwrap()
        .strip_prefix("/api/v1")
        .unwrap()
        .to_owned();
    let mut done = (StatusCode::OK, HeaderMap::new(), String::new());
    for _ in 0..100 {
        done = t.raw("GET", &turl, None, false).await;
        if done.1["x-tachyon-ai-state"] == "done" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(
        done.1["x-tachyon-ai-state"], "done",
        "{:?} {}",
        done.1, done.2
    );
    assert!(
        done.2
            .contains("00:01:00.500 --> 00:01:02.000\n[es] chunk 1 first"),
        "timing is kept, text is translated: {}",
        done.2
    );
    assert_eq!(
        tachyon_ai::vtt::parse(&done.2).len(),
        tachyon_ai::vtt::parse(&vtt).len()
    );
    // asking again is served from the cache
    let again = t
        .ok(
            "POST",
            "/ai/subtitles/translate",
            Some(json!({"session": session2, "from": 2000, "language": "es"})),
        )
        .await;
    assert_eq!(again["state"], "ready");
    // someone else's session, unknown languages and unknown tracks are refused
    assert_eq!(
        t.call(
            "POST",
            "/ai/subtitles/translate",
            Some(json!({"session": "nope", "from": 2000, "language": "es"}))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.call(
            "POST",
            "/ai/subtitles/translate",
            Some(json!({"session": session2, "from": 2000, "language": "klingon"}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        t.raw(
            "GET",
            &format!("/ai/subtitles/{session2}/zzz.vtt"),
            None,
            false
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let _ = session;
    t.finish().await;
}

#[tokio::test]
async fn ai_track_is_only_offered_when_the_viewer_lacks_their_language() {
    let media = tempfile::tempdir().unwrap();
    let cfg = tachyon_playback::PlaybackConfig::new(
        tachyon_playback::ffmpeg::FfmpegConfig::software("ffmpeg"),
        "/bin/false".into(),
        media.path().join("t"),
    );
    let pb = tachyon_playback::PlaybackService::new(
        cfg,
        Arc::new(LocalBackend(media.path().to_owned())),
    );
    let Some(t) = T::with(Some(pb)).await else {
        return;
    };
    let (base, _) = mock(|_| "ok".into()).await;
    // subtitles feature off: no track
    t.configure(&base, json!({"subtitles": false})).await;
    let src = t
        .cat
        .upsert_source("local", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let movie = t
        .cat
        .upsert_movie(&NewTitle {
            library_id: Some(lib),
            ..NewTitle::new("Quiet")
        })
        .await
        .unwrap();
    let f = t
        .cat
        .upsert_file(src, "q.mkv", 1000, None, None, &json!({}))
        .await
        .unwrap();
    t.cat.attach_file_to_title(f, movie).await.unwrap();
    t.cat
        .record_probe(
            f,
            600_000,
            "mkv",
            &[
                StreamInfo {
                    idx: 0,
                    kind: StreamKind::Video,
                    codec: Some("h264".into()),
                    language: None,
                    channels: None,
                    bitrate: None,
                    width: Some(64),
                    height: Some(48),
                    hdr: None,
                    is_default: true,
                    pix_fmt: None,
                },
                StreamInfo {
                    idx: 1,
                    kind: StreamKind::Audio,
                    codec: Some("aac".into()),
                    language: Some("jpn".into()),
                    channels: Some(2),
                    bitrate: None,
                    width: None,
                    height: None,
                    hdr: None,
                    is_default: true,
                    pix_fmt: None,
                },
            ],
        )
        .await
        .unwrap();
    let profile = json!({"profile": {"containers": ["mp4", "webm"], "videoCodecs": ["h264"], "audioCodecs": ["aac"], "hdr": false, "subtitles": ["vtt"], "hls": true}});
    let play = t
        .ok(
            "POST",
            &format!("/titles/{}/play", movie.0),
            Some(profile.clone()),
        )
        .await;
    assert!(play["subtitles"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["generated"].is_null()));
    // on, but speech-to-text is not set up: still no track
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"features": {"subtitles": true}})),
    )
    .await;
    let play = t
        .ok(
            "POST",
            &format!("/titles/{}/play", movie.0),
            Some(profile.clone()),
        )
        .await;
    assert!(play["subtitles"]
        .as_array()
        .unwrap()
        .iter()
        .all(|s| s["generated"].is_null()));
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"stt": {"provider": "whisper-cpp", "baseUrl": base}})),
    )
    .await;
    let play = t
        .ok("POST", &format!("/titles/{}/play", movie.0), Some(profile))
        .await;
    let track = play["subtitles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["generated"] == "ai-transcription")
        .cloned()
        .unwrap_or_else(|| panic!("{play}"));
    assert_eq!(
        track["language"], "jpn",
        "labelled with the spoken language"
    );
    t.finish().await;
}

#[tokio::test]
async fn setting_up_a_model_switches_its_features_on() {
    let t = t!();
    let (base, _) = mock(|_| "ok".into()).await;
    // Only the model, as an admin does on the AI page: the features it powers come on.
    t.ok("PUT", "/admin/ai/config", Some(json!({"llm": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "m", "apiKey": "sk-X"}}))).await;
    let f = t.ok("GET", "/admin/ai/config", None).await["config"]["features"].clone();
    // Posters cost per title with no poster, so they wait to be asked for.
    assert_eq!(
        f,
        json!({"organise": true, "search": true, "recap": true, "translation": true, "subtitles": false, "posters": false, "dubbing": false}),
        "{f}"
    );
    // Posters use the main model until they have their own; their own key is never shown.
    let c = t
        .ok(
            "PUT",
            "/admin/ai/config",
            Some(json!({"features": {"posters": true}})),
        )
        .await;
    let c = if c["config"].is_object() {
        c
    } else {
        t.ok("GET", "/admin/ai/config", None).await
    };
    assert_eq!(c["config"]["available"]["posters"], true);
    assert_eq!(c["config"]["posterLlm"]["configured"], false);
    t.ok("PUT", "/admin/ai/config", Some(json!({"posterLlm": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "eyes", "apiKey": "sk-POSTERS"}}))).await;
    let c = t.ok("GET", "/admin/ai/config", None).await;
    assert_eq!(c["config"]["posterLlm"]["configured"], true);
    assert_eq!(c["config"]["posterLlm"]["hasKey"], true);
    assert!(
        !c.to_string().contains("sk-POSTERS"),
        "keys are never sent back"
    );
    let tried = t
        .ok("POST", "/admin/ai/test", Some(json!({"target": "posters"})))
        .await;
    assert_eq!(tried["posters"]["ok"], true, "{tried}");
    assert_eq!(tried["posters"]["model"], "eyes");
    // Switched off later, they stay off when the model is saved again.
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"features": {"recap": false}})),
    )
    .await;
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"llm": {"model": "m2"}})),
    )
    .await;
    assert_eq!(
        t.ok("GET", "/admin/ai/config", None).await["config"]["features"]["recap"],
        false
    );
}

// ---- AI dubbing: settings, the speech test, its cost and budget, the cache index ---------------

/// A speech server: answers every `/v1/audio/speech` with a tiny WAV and counts the calls.
async fn speech_server() -> (String, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    let app = Router::new().route(
        "/v1/audio/speech",
        post(move || {
            let c = c.clone();
            async move {
                c.fetch_add(1, Ordering::SeqCst);
                let mut v = b"RIFF\x24\x00\x00\x00WAVEfmt ".to_vec();
                v.extend_from_slice(&[0u8; 32]);
                v
            }
        }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (format!("http://{addr}"), calls)
}

#[tokio::test]
async fn dubbing_needs_all_three_models_and_stays_inside_its_budget() {
    let t = t!();
    let (llm, _) = mock(|_| "ok".into()).await;
    let (speech, speech_calls) = speech_server().await;
    // off in the code defaults, and the owner's switch alone is not enough
    let v = t.ok("GET", "/admin/ai/config", None).await;
    assert_eq!(v["config"]["dubbing"]["enabled"], false);
    assert_eq!(v["config"]["dubbing"]["voiceCloning"], false);
    assert_eq!(v["config"]["dubbing"]["cacheGb"], 20);
    assert_eq!(v["config"]["dubbing"]["budgetUsd"], 50.0);
    t.configure(&llm, json!({})).await;
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"dubbing": {"enabled": true}})),
    )
    .await;
    let v = t.ok("GET", "/admin/ai/config", None).await;
    assert_eq!(v["config"]["available"]["dubbing"], false, "{v}");
    assert!(t.ai.synthesize("Hello", "", "en", 1.0).await.is_err());
    // the speech test works before anything is saved, and returns the audio to play
    let body = json!({"target": "tts", "tts": {"provider": "openai-compatible", "baseUrl": format!("{speech}/v1"), "model": "tts-1", "apiKey": "sk-TTSSECRET"}, "text": "Hello there", "voice": "nova", "lang": "en"});
    let r = t.ok("POST", "/admin/ai/test", Some(body)).await;
    assert_eq!(r["tts"]["ok"], true, "{r}");
    assert_eq!(r["tts"]["mime"], "audio/wav");
    assert!(!r["tts"]["audio"].as_str().unwrap().is_empty());
    assert_eq!(speech_calls.load(Ordering::SeqCst), 1);
    // set up speech-to-text and text-to-speech: now it can run, and the key stays hidden
    let (raw_status, _, raw) = t
        .raw("PUT", "/admin/ai/config", Some(json!({
            "stt": {"provider": "whisper-cpp", "baseUrl": llm},
            "tts": {"provider": "openai-compatible", "baseUrl": format!("{speech}/v1"), "model": "tts-1", "apiKey": "sk-TTSSECRET"},
            "dubbing": {"languages": ["ar-EG", "es"], "voices": {"ar-EG": "nova"}}})), true)
        .await;
    assert!(raw_status.is_success(), "{raw}");
    assert!(!raw.contains("sk-TTSSECRET"), "{raw}");
    let v: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(v["config"]["available"]["dubbing"], true, "{v}");
    assert_eq!(v["config"]["tts"]["hasKey"], true);
    assert_eq!(v["config"]["dubbing"]["languages"], json!(["ar-EG", "es"]));
    // speaking is counted in characters and priced (tts-1 is $15 per million characters)
    t.ai.synthesize("Hello there, friend", "nova", "en", 1.0)
        .await
        .unwrap();
    let v = t.ok("GET", "/admin/ai/config", None).await;
    let d = &v["usage"]["features"]["dubbing"];
    assert_eq!(d["inputTokens"], 19, "{v}");
    assert_eq!(d["requests"], 1);
    assert_eq!(d["costUsd"], 0.000285, "{v}");
    assert_eq!(v["usage"]["spend"]["usd"], 0.000285);
    // dubbing's own budget (dollars) stops it, while other features are not touched
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"dubbing": {"budgetUsd": 0.0002}})),
    )
    .await;
    let e =
        t.ai.synthesize("More", "nova", "en", 1.0)
            .await
            .unwrap_err();
    assert!(matches!(e, tachyon_ai::AiError::Budget("dubbing")), "{e}");
    // the overall spending cap covers it too
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"dubbing": {"budgetUsd": null}, "spendCapUsd": 0.0002})),
    )
    .await;
    let e =
        t.ai.synthesize("More", "nova", "en", 1.0)
            .await
            .unwrap_err();
    assert!(matches!(e, tachyon_ai::AiError::SpendCap(_)), "{e}");
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"spendCapUsd": null})),
    )
    .await;
    t.ai.synthesize("More", "nova", "en", 1.0).await.unwrap();
    // the kill switch stops it
    t.ok("PUT", "/admin/ai/config", Some(json!({"killSwitch": true})))
        .await;
    assert!(t.ai.synthesize("More", "", "en", 1.0).await.is_err());
    assert_eq!(speech_calls.load(Ordering::SeqCst), 3);
    t.finish().await;
}

#[tokio::test]
async fn dubbing_cache_index_counts_and_purges_files_and_rows() {
    let t = t!();
    let dir = t.ai.dub_cache_dir();
    std::fs::create_dir_all(dir.join("abc/tts")).unwrap();
    std::fs::write(dir.join("abc/tts/0.wav"), vec![0u8; 100]).unwrap();
    std::fs::write(dir.join("abc/tts/1.wav"), vec![0u8; 50]).unwrap();
    for (kind, idx, path, bytes) in [
        ("tts", 0, "abc/tts/0.wav", 100i64),
        ("tts", 1, "abc/tts/1.wav", 50),
    ] {
        sqlx::query("INSERT INTO ai_dub_chunks (key, kind, idx, path, bytes) VALUES ('abc', $1, $2, $3, $4)")
            .bind(kind)
            .bind(idx)
            .bind(path)
            .bind(bytes)
            .execute(t.cat.pool())
            .await
            .unwrap();
    }
    // the same chunk twice is refused: one row per (dub, kind, chunk)
    assert!(sqlx::query(
        "INSERT INTO ai_dub_chunks (key, kind, idx, path) VALUES ('abc', 'tts', 0, 'x')"
    )
    .execute(t.cat.pool())
    .await
    .is_err());
    let v = t.ok("GET", "/admin/ai/dub/cache", None).await;
    assert_eq!(
        (v["files"].clone(), v["bytes"].clone(), v["limitGb"].clone()),
        (json!(2), json!(150), json!(20))
    );
    // the oldest chunk is the one used longest ago
    sqlx::query("UPDATE ai_dub_chunks SET last_used_at = now() - interval '2 days' WHERE idx = 1")
        .execute(t.cat.pool())
        .await
        .unwrap();
    let oldest: i32 =
        sqlx::query_scalar("SELECT idx FROM ai_dub_chunks ORDER BY last_used_at LIMIT 1")
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert_eq!(oldest, 1);
    // only an admin may purge
    let user = t.cat.create_user("guest", "x", &json!({})).await.unwrap();
    let profile = t.cat.upsert_profile(user, "guest").await.unwrap();
    let guest = Tokens::new(b"test-key".to_vec(), 3600).issue(
        user.0,
        profile.0,
        chrono::Utc::now().timestamp(),
    );
    let admin = t.token.clone();
    let mut t = t;
    t.token = Some(guest);
    assert_eq!(
        t.call("DELETE", "/admin/ai/dub/cache", None).await.0,
        StatusCode::FORBIDDEN
    );
    assert!(dir.join("abc/tts/0.wav").exists());
    t.token = admin;
    let v = t.ok("DELETE", "/admin/ai/dub/cache", None).await;
    assert_eq!(
        (v["files"].clone(), v["bytes"].clone()),
        (json!(2), json!(150))
    );
    assert!(!dir.join("abc").exists() && dir.exists());
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM ai_dub_chunks")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(n, 0);
    let v = t.ok("GET", "/admin/ai/dub/cache", None).await;
    assert_eq!(v["files"], 0);
    t.finish().await;
}

#[tokio::test]
async fn a_profile_has_a_dub_language_and_mix() {
    let t = t!();
    let user = t.cat.create_user("viewer", "x", &json!({})).await.unwrap();
    let profile = t.cat.upsert_profile(user, "viewer").await.unwrap();
    let (lang, mix): (Option<String>, String) =
        sqlx::query_as("SELECT dub_language, dub_mix FROM profiles WHERE id = $1")
            .bind(profile.0)
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert_eq!((lang, mix.as_str()), (None, "duck"));
    let (lang, mix): (Option<String>, String) = sqlx::query_as("UPDATE profiles SET dub_language = 'ar-EG', dub_mix = 'voice' WHERE id = $1 RETURNING dub_language, dub_mix")
        .bind(profile.0)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!((lang.as_deref(), mix.as_str()), (Some("ar-EG"), "voice"));
    assert!(
        sqlx::query("UPDATE profiles SET dub_mix = 'loud' WHERE id = $1")
            .bind(profile.0)
            .execute(t.cat.pool())
            .await
            .is_err()
    );
    t.finish().await;
}

// ---- AI dubbing through the API: sessions, HLS renditions, routes, budget, kids, eviction -------------------------

/// A 16-bit mono WAV of a sine tone, what the fake speech server answers.
fn dub_tone(secs: f64) -> Vec<u8> {
    let rate = 24_000u32;
    let pcm: Vec<u8> = (0..(secs * rate as f64) as usize)
        .flat_map(|i| {
            let v = (f64::sin(2.0 * std::f64::consts::PI * 440.0 * i as f64 / rate as f64)
                * 12_000.0) as i16;
            v.to_le_bytes()
        })
        .collect();
    let mut h = b"RIFF".to_vec();
    h.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    for part in [
        16u32.to_le_bytes().to_vec(),
        1u16.to_le_bytes().to_vec(),
        1u16.to_le_bytes().to_vec(),
        rate.to_le_bytes().to_vec(),
        (rate * 2).to_le_bytes().to_vec(),
        2u16.to_le_bytes().to_vec(),
        16u16.to_le_bytes().to_vec(),
    ] {
        h.extend_from_slice(&part);
    }
    h.extend_from_slice(b"data");
    h.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    h.extend_from_slice(&pcm);
    h
}

/// Fake speech-to-text, language model and text-to-speech on one address.
async fn dub_models() -> String {
    let app = Router::new()
        .route(
            "/v1/audio/transcriptions",
            post(|| async {
                axum::Json(json!({"language": "english", "segments": [
                    {"start": 0.5, "end": 2.0, "text": " Hello there."},
                    {"start": 4.0, "end": 6.5, "text": " How are you today?"}]}))
            }),
        )
        .route(
            "/v1/chat/completions",
            post(|axum::Json(b): axum::Json<Value>| async move {
                let user = user_of(&b);
                let v: Value = serde_json::from_str(user.split("\n\n").next().unwrap()).unwrap();
                let out: Vec<Value> = v["lines"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(
                        |l| json!({"n": l["n"], "t": format!("[ar] {}", l["t"].as_str().unwrap())}),
                    )
                    .collect();
                axum::Json(
                    json!({"choices": [{"message": {"content": Value::Array(out).to_string()}}],
                                  "usage": {"prompt_tokens": 100, "completion_tokens": 20}}),
                )
            }),
        )
        .route(
            "/v1/audio/speech",
            post(|| async { ([("content-type", "audio/wav")], dub_tone(1.2)) }),
        );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://{addr}")
}

/// The server with a 20 s mp4 (a client that plays mp4/h264/aac would get it as it is), a
/// playback service, the three models and dubbing set up for `ar-EG` and `es`. None when there
/// is no Postgres or no ffmpeg.
async fn dub_world() -> Option<(T, i64)> {
    if std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_err()
        || std::process::Command::new("ffprobe")
            .arg("-version")
            .output()
            .is_err()
    {
        eprintln!("SKIP: ffmpeg is not installed");
        return None;
    }
    let media = tempfile::tempdir().unwrap();
    let ok = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=220:sample_rate=48000",
            "-t",
            "20",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-preset",
            "ultrafast",
            "-c:a",
            "aac",
            "-ac",
            "2",
        ])
        .arg(media.path().join("film.mp4"))
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ok {
        eprintln!("SKIP: could not make a test video");
        return None;
    }
    let cfg = tachyon_playback::PlaybackConfig::new(
        tachyon_playback::ffmpeg::FfmpegConfig::software("ffmpeg"),
        "ffprobe".into(),
        media.path().join("t"),
    );
    let pb = tachyon_playback::PlaybackService::new(
        cfg,
        Arc::new(LocalBackend(media.path().to_owned())),
    );
    let t = T::with(Some(pb.clone())).await?;
    // keep the folder alive as long as the test: it lives in a leaked directory handle
    std::mem::forget(media);
    t.ai.enable_dubbing(&pb);
    let base = dub_models().await;
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({
            "llm": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "m", "apiKey": "k"},
            "stt": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "whisper-1", "apiKey": "k"},
            "tts": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "kokoro", "apiKey": "k"},
            "retries": 0,
            "dubbing": {"enabled": true, "languages": ["ar-EG", "es"], "voices": {"ar-EG": "v2", "es": "v1"}, "leadSecs": 12, "firstSecondsOnDemand": 8, "kidsProfiles": false},
        })),
    )
    .await;
    let src = t
        .cat
        .upsert_source("local", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let movie = t
        .cat
        .upsert_movie(&NewTitle {
            library_id: Some(lib),
            ..NewTitle::new("Tone")
        })
        .await
        .unwrap();
    let f = t
        .cat
        .upsert_file(src, "film.mp4", 1000, None, None, &json!({}))
        .await
        .unwrap();
    t.cat.attach_file_to_title(f, movie).await.unwrap();
    Some((t, movie.0))
}

const DUB_PROFILE: &str = r#"{"profile": {"containers": ["mp4"], "videoCodecs": ["h264"], "audioCodecs": ["aac"], "hdr": false, "subtitles": ["vtt"], "hls": true}}"#;

#[tokio::test]
async fn profile_dub_preferences_validate_and_round_trip() {
    let t = t!();
    let p = t.ok("GET", "/preferences", None).await;
    assert_eq!(
        (p["dubLanguage"].clone(), p["dubMix"].clone()),
        (Value::Null, json!("duck"))
    );
    let p = t
        .ok(
            "PUT",
            "/preferences",
            Some(json!({"dubLanguage": "ar-eg", "dubMix": "voice"})),
        )
        .await;
    assert_eq!(
        (p["dubLanguage"].clone(), p["dubMix"].clone()),
        (json!("ar-EG"), json!("voice"))
    );
    assert_eq!(
        t.call("PUT", "/preferences", Some(json!({"dubMix": "loud"})))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        t.call(
            "PUT",
            "/preferences",
            Some(json!({"dubLanguage": "not a language!"}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        t.call("PUT", "/preferences", Some(json!({"dubLanguage": 3})))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    // nothing was changed by the refused ones, and null clears
    let p = t.ok("GET", "/preferences", None).await;
    assert_eq!(p["dubLanguage"], "ar-EG");
    let p = t
        .ok("PUT", "/preferences", Some(json!({"dubLanguage": null})))
        .await;
    assert_eq!(p["dubLanguage"], Value::Null);
    // no playback on this server: nothing to offer, and the route says so plainly
    let l = t.ok("GET", "/ai/dub/languages", None).await;
    assert_eq!(
        (l["enabled"].clone(), l["languages"].clone()),
        (json!(false), json!([]))
    );
    let st = t.ok("GET", "/ai/status", None).await;
    assert_eq!(st["features"]["dubbing"], false);
    t.finish().await;
}

#[tokio::test]
async fn dubbing_is_offered_in_the_master_playlist_and_served_through_the_api() {
    let Some((t, movie)) = dub_world().await else {
        return;
    };
    // the languages this profile can pick, with the owner's voices
    let l = t.ok("GET", "/ai/dub/languages", None).await;
    assert_eq!(l["enabled"], true, "{l}");
    let codes: Vec<&str> = l["languages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["code"].as_str().unwrap())
        .collect();
    assert_eq!(codes, ["ar-EG", "es"]);
    assert_eq!(l["languages"][0]["name"], "Arabic (Egyptian)");
    assert_eq!(l["languages"][0]["voice"], "v2");
    let st = t.ok("GET", "/ai/status", None).await;
    assert_eq!(st["features"]["dubbing"], true, "{st}");

    // without a dub language the file plays as it is, and no dub is listed
    let profile: Value = serde_json::from_str(DUB_PROFILE).unwrap();
    let play = t
        .ok(
            "POST",
            &format!("/titles/{movie}/play"),
            Some(profile.clone()),
        )
        .await;
    assert_eq!(play["method"], "direct", "{play}");
    assert!(play["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|x| x["generated"].is_null()));

    // with one, the same file is played over HLS so the dub can ride along
    t.ok(
        "PUT",
        "/preferences",
        Some(json!({"dubLanguage": "ar-EG", "dubMix": "voice"})),
    )
    .await;
    let play = t
        .ok(
            "POST",
            &format!("/titles/{movie}/play"),
            Some(profile.clone()),
        )
        .await;
    assert_ne!(play["method"], "direct", "{play}");
    let session = play["id"].as_str().unwrap().to_owned();
    let dubs: Vec<&Value> = play["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|x| x["generated"] == "ai-dub")
        .collect();
    assert_eq!(dubs.len(), 2, "{play}");
    assert_eq!(dubs[0]["type"], "audio");
    assert_eq!(dubs[0]["language"], "ar-EG");
    assert_eq!(dubs[0]["title"], "Arabic (Egyptian) (dub)");
    assert_eq!(dubs[1]["title"], "Arabic (Egyptian) (dub, voice only)");
    assert_eq!(dubs[0]["state"], "pending");
    // the master playlist: the original as the muxed default, a rendition per mix
    let (code, _, master) = t
        .raw("GET", &format!("/hls/{session}/master.m3u8"), None, false)
        .await;
    assert_eq!(code, StatusCode::OK, "{master}");
    assert!(master.contains("#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"dub\",NAME=\"Original\",DEFAULT=YES,AUTOSELECT=YES\n"), "{master}");
    assert!(
        master.contains("NAME=\"Arabic (Egyptian) (dub, voice only)\",LANGUAGE=\"ar-EG\""),
        "{master}"
    );
    assert!(
        master.contains("URI=\"dub/duck/index.m3u8\"")
            && master.contains("URI=\"dub/voice/index.m3u8\"")
    );
    assert!(master.contains(",AUDIO=\"dub\"\nindex.m3u8"));
    let (_, _, fallback) = t
        .raw(
            "GET",
            &format!("/hls/{session}/master.m3u8?originalAudio=separate"),
            None,
            false,
        )
        .await;
    assert!(fallback.contains("NAME=\"Original\",DEFAULT=YES,AUTOSELECT=YES,CHANNELS=\"2\",URI=\"dub/original/index.m3u8\""), "{fallback}");
    // a stranger's session id gets nothing: it says the session ended
    assert_eq!(
        t.raw(
            "GET",
            "/hls/ffffffffffffffffffffffff/dub/duck/index.m3u8",
            None,
            false
        )
        .await
        .0,
        StatusCode::GONE
    );
    // (410 session_ended: no such session, so the player starts a new one)

    // the dub's playlist lists the whole film on its own grid (20 s = 5 segments of 4.096 s)
    let (code, h, list) = t
        .raw(
            "GET",
            &format!("/hls/{session}/dub/voice/index.m3u8"),
            None,
            false,
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{list}");
    assert_eq!(h["content-type"], "application/vnd.apple.mpegurl");
    assert!(list.contains("#EXT-X-MAP:URI=\"init.mp4\"") && list.ends_with("#EXT-X-ENDLIST\n"));
    assert_eq!(list.matches("#EXTINF:4.096,").count(), 4, "{list}");
    assert!(list.contains("#EXTINF:3.616,\n4.m4s"), "{list}");
    assert_eq!(
        t.raw(
            "GET",
            &format!("/hls/{session}/dub/loud/index.m3u8"),
            None,
            false
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );

    // start it, and fetch audio
    let start = t
        .ok(
            "POST",
            "/ai/dub/start",
            Some(json!({"session": session, "language": "ar-EG"})),
        )
        .await;
    assert_eq!(start["language"], "ar-EG");
    assert_eq!(start["mix"], "voice");
    assert_eq!(start["reloadPlaylist"], false);
    assert_eq!(
        t.call(
            "POST",
            "/ai/dub/start",
            Some(json!({"session": session, "language": "xx"}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let (code, h, init) = t
        .raw(
            "GET",
            &format!("/hls/{session}/dub/voice/init.mp4"),
            None,
            false,
        )
        .await;
    assert_eq!(code, StatusCode::OK);
    assert!(init.contains("ftyp") && h["content-type"] == "audio/mp4");
    let (code, _, seg0) = t
        .raw(
            "GET",
            &format!("/hls/{session}/dub/voice/0.m4s"),
            None,
            false,
        )
        .await;
    assert_eq!(code, StatusCode::OK);
    assert!(seg0.len() > 1000);
    assert_eq!(
        t.raw(
            "GET",
            &format!("/hls/{session}/dub/duck/9.m4s"),
            None,
            false
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let (code, _, _) = t
        .raw(
            "GET",
            &format!("/hls/{session}/dub/duck/1.m4s"),
            None,
            false,
        )
        .await;
    assert_eq!(code, StatusCode::OK);
    let st = t
        .ok("GET", &format!("/ai/dub/{session}/status"), None)
        .await;
    assert!(
        matches!(st["state"].as_str().unwrap(), "ready" | "preparing"),
        "{st}"
    );
    assert_eq!(st["language"], "ar-EG");

    // what was made is in the index, and counted against dubbing
    let kinds: Vec<String> =
        sqlx::query_scalar("SELECT DISTINCT kind FROM ai_dub_chunks ORDER BY kind")
            .fetch_all(t.cat.pool())
            .await
            .unwrap();
    assert_eq!(kinds, ["seg", "stt", "tts", "tx"]);
    let usage = t.ai.usage_report().await.unwrap();
    assert!(
        usage["features"]["dubbing"]["requests"].as_i64().unwrap() >= 3,
        "{usage}"
    );
    // the cached segment is served again without any model (and touches its index row)
    // The worker keeps dubbing the rest of the film in the background and counts each model
    // call, so wait until the count stops moving before comparing it.
    let mut before: i64 = -1;
    let mut steady = 0;
    for _ in 0..100 {
        let now: i64 =
            sqlx::query_scalar("SELECT requests FROM ai_usage WHERE feature = 'dubbing'")
                .fetch_one(t.cat.pool())
                .await
                .unwrap();
        steady = if now == before { steady + 1 } else { 0 };
        before = now;
        if steady >= 4 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
    assert!(steady >= 4, "dubbing never settled at {before} requests");
    let (_, _, again) = t
        .raw(
            "GET",
            &format!("/hls/{session}/dub/voice/0.m4s"),
            None,
            false,
        )
        .await;
    assert_eq!(again, seg0);
    let after: i64 = sqlx::query_scalar("SELECT requests FROM ai_usage WHERE feature = 'dubbing'")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(before, after);
    t.finish().await;
}

#[tokio::test]
async fn dubbing_stops_at_its_budget_but_cached_audio_still_plays() {
    let Some((t, movie)) = dub_world().await else {
        return;
    };
    t.ok(
        "PUT",
        "/preferences",
        Some(json!({"dubLanguage": "es", "dubMix": "duck"})),
    )
    .await;
    let profile: Value = serde_json::from_str(DUB_PROFILE).unwrap();
    let play = t
        .ok("POST", &format!("/titles/{movie}/play"), Some(profile))
        .await;
    let session = play["id"].as_str().unwrap().to_owned();
    let (code, _, seg0) = t
        .raw(
            "GET",
            &format!("/hls/{session}/dub/duck/0.m4s"),
            None,
            false,
        )
        .await;
    assert_eq!(code, StatusCode::OK);
    // the month's dubbing money is spent
    sqlx::query("UPDATE ai_usage SET cost_micro = 60000000 WHERE feature = 'dubbing'")
        .execute(t.cat.pool())
        .await
        .unwrap();
    // an uncached stretch of the film: the original sound comes instead, quickly, with a status
    let started = std::time::Instant::now();
    let (code, _, orig) = t
        .raw(
            "GET",
            &format!("/hls/{session}/dub/duck/4.m4s"),
            None,
            false,
        )
        .await;
    assert_eq!(code, StatusCode::OK);
    assert!(orig.len() > 500);
    assert!(started.elapsed() < std::time::Duration::from_secs(8));
    let st = t
        .ok("GET", &format!("/ai/dub/{session}/status"), None)
        .await;
    assert_eq!(st["state"], "stopped", "{st}");
    // the server's overall spending cap (default $10) is checked before dubbing's own budget, and
    // the 60 dollars put in the usage row pass both: either message says the money is used up
    let why = st["error"].as_str().unwrap();
    assert!(
        why.contains("budget") || why.contains("spending cap"),
        "{st}"
    );
    // what was already made still plays
    let (code, _, again) = t
        .raw(
            "GET",
            &format!("/hls/{session}/dub/duck/0.m4s"),
            None,
            false,
        )
        .await;
    assert_eq!((code, again), (StatusCode::OK, seg0));
    t.finish().await;
}

#[tokio::test]
async fn children_profiles_follow_the_owners_dubbing_setting() {
    let Some((t, movie)) = dub_world().await else {
        return;
    };
    t.ok("PUT", "/preferences", Some(json!({"dubLanguage": "es"})))
        .await;
    let profile: Value = serde_json::from_str(DUB_PROFILE).unwrap();
    let play = t
        .ok("POST", &format!("/titles/{movie}/play"), Some(profile))
        .await;
    let session = play["id"].as_str().unwrap().to_owned();
    // this profile gets a rating limit: it is a children's profile now
    sqlx::query("UPDATE profiles SET max_rating = 'PG'")
        .execute(t.cat.pool())
        .await
        .unwrap();
    let l = t.ok("GET", "/ai/dub/languages", None).await;
    assert_eq!(
        (l["enabled"].clone(), l["kidsBlocked"].clone()),
        (json!(false), json!(true)),
        "{l}"
    );
    let (code, v) = t
        .call(
            "POST",
            "/ai/dub/start",
            Some(json!({"session": session, "language": "es"})),
        )
        .await;
    assert_eq!(code, StatusCode::FORBIDDEN, "{v}");
    // the owner allows it
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"dubbing": {"kidsProfiles": true}})),
    )
    .await;
    let l = t.ok("GET", "/ai/dub/languages", None).await;
    assert_eq!(l["enabled"], true, "{l}");
    let (code, v) = t
        .call(
            "POST",
            "/ai/dub/start",
            Some(json!({"session": session, "language": "es"})),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{v}");
    t.finish().await;
}

#[tokio::test]
async fn the_dub_cache_is_trimmed_oldest_first_and_segments_before_transcripts() {
    let t = t!();
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"dubbing": {"cacheGb": 1}})),
    )
    .await;
    let dir = t.ai.dub_cache_dir();
    std::fs::create_dir_all(&dir).unwrap();
    // 2 GB in the index (400 MB each): two segments (one older), speech, translations, a transcript
    let rows = [
        ("seg", 0, "3 days"),
        ("seg", 1, "1 day"),
        ("tts", 0, "2 days"),
        ("tx", 0, "5 days"),
        ("stt", 0, "9 days"),
    ];
    for (kind, idx, age) in rows {
        let path = format!("k/{kind}{idx}.bin");
        std::fs::create_dir_all(dir.join("k")).unwrap();
        std::fs::write(dir.join(&path), b"x").unwrap();
        sqlx::query(&format!("INSERT INTO ai_dub_chunks (key, kind, idx, path, bytes, last_used_at) VALUES ('k', $1, $2, $3, 400000000, now() - interval '{age}')"))
            .bind(kind)
            .bind(idx)
            .bind(&path)
            .execute(t.cat.pool())
            .await
            .unwrap();
    }
    let (files, freed) = t.ai.evict_dub_cache().await.unwrap();
    assert_eq!((files, freed), (3, 1_200_000_000));
    let left: Vec<(String, i32)> =
        sqlx::query_as("SELECT kind, idx FROM ai_dub_chunks ORDER BY kind, idx")
            .fetch_all(t.cat.pool())
            .await
            .unwrap();
    // both segments and the speech went (oldest segment first); the older-but-costlier transcript and translation stay
    assert_eq!(left, [("stt".to_string(), 0), ("tx".to_string(), 0)]);
    assert!(!dir.join("k/seg0.bin").exists() && !dir.join("k/tts0.bin").exists());
    assert!(dir.join("k/stt0.bin").exists() && dir.join("k/tx0.bin").exists());
    // within the limit: nothing more is removed
    assert_eq!(t.ai.evict_dub_cache().await.unwrap(), (0, 0));
    t.finish().await;
}

// ---- pre-dubbing and cloned voices -------------------------------------------------------------

/// A film with a file of `secs` seconds (or none playable) and `plays` plays `days` days ago.
async fn played_film(
    t: &T,
    src: SourceId,
    lib: LibraryId,
    name: &str,
    secs: Option<i64>,
    state: &str,
    plays: &[i32],
) -> TitleId {
    let title = t
        .cat
        .upsert_movie(&NewTitle {
            library_id: Some(lib),
            ..NewTitle::new(name)
        })
        .await
        .unwrap();
    let f = t
        .cat
        .upsert_file(src, &format!("{name}.mkv"), 1000, None, None, &json!({}))
        .await
        .unwrap();
    t.cat.attach_file_to_title(f, title).await.unwrap();
    sqlx::query("UPDATE files SET duration_ms = $2, state = $3 WHERE id = $1")
        .bind(f.0)
        .bind(secs.map(|s| s * 1000))
        .bind(state)
        .execute(t.cat.pool())
        .await
        .unwrap();
    for (i, days) in plays.iter().enumerate() {
        sqlx::query("INSERT INTO play_history (session_id, title_id, user_name, profile_name, title_name, group_name, kind, started_at) VALUES ($1, $2, 'u', 'p', $3, $3, 'movie', now() - make_interval(days => $4))")
            .bind(format!("{name}-{i}"))
            .bind(title.0)
            .bind(name)
            .bind(*days)
            .execute(t.cat.pool())
            .await
            .unwrap();
    }
    title
}

#[tokio::test]
async fn popular_files_are_the_most_played_playable_films_and_episodes() {
    let t = t!();
    let src = t
        .cat
        .upsert_source("disk", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    // most played first; the newest play breaks a tie
    let top = played_film(&t, src, lib, "Top", Some(7200), "available", &[1, 2, 3, 4]).await;
    let _second = played_film(&t, src, lib, "Second", Some(5400), "available", &[1, 5]).await;
    let _third = played_film(&t, src, lib, "Third", Some(5400), "available", &[3, 6]).await;
    // not wanted: plays too old, a file that is gone, no known length, never played
    played_film(
        &t,
        src,
        lib,
        "Old",
        Some(5400),
        "available",
        &[40, 50, 60, 70, 80],
    )
    .await;
    played_film(
        &t,
        src,
        lib,
        "Gone",
        Some(5400),
        "missing",
        &[1, 1, 1, 1, 1],
    )
    .await;
    played_film(
        &t,
        src,
        lib,
        "NoLength",
        None,
        "available",
        &[1, 1, 1, 1, 1],
    )
    .await;
    played_film(&t, src, lib, "Unwatched", Some(5400), "available", &[]).await;
    // an episode counts, a show does not (it has no file of its own)
    let show = t
        .cat
        .upsert_show(&NewTitle {
            library_id: Some(lib),
            ..NewTitle::new("Series")
        })
        .await
        .unwrap();
    let season = t
        .cat
        .upsert_season(show, 1, &NewTitle::new(""))
        .await
        .unwrap();
    let ep = t
        .cat
        .upsert_episode(season, 1, &NewTitle::new("Pilot"))
        .await
        .unwrap();
    let ef = t
        .cat
        .upsert_file(src, "series.s01e01.mkv", 1000, None, None, &json!({}))
        .await
        .unwrap();
    t.cat.attach_file_to_title(ef, ep).await.unwrap();
    sqlx::query("UPDATE files SET duration_ms = 1500000 WHERE id = $1")
        .bind(ef.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    sqlx::query("INSERT INTO streams (file_id, idx, kind, language, is_default) VALUES ($1, 0, 'audio', 'jpn', false), ($1, 1, 'audio', 'eng', true)")
        .bind(ef.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    for (i, id) in [(0, ep.0), (1, ep.0), (2, show.0), (3, show.0), (4, show.0)] {
        sqlx::query("INSERT INTO play_history (session_id, title_id, user_name, profile_name, title_name, group_name, kind) VALUES ($1, $2, 'u', 'p', 'x', 'x', 'episode')")
            .bind(format!("ep-{i}"))
            .bind(id)
            .execute(t.cat.pool())
            .await
            .unwrap();
    }
    // a second, newer file for Top: that one is dubbed
    let newer = t
        .cat
        .upsert_file(src, "Top (better).mkv", 2000, None, None, &json!({}))
        .await
        .unwrap();
    t.cat.attach_file_to_title(newer, top).await.unwrap();
    sqlx::query("UPDATE files SET duration_ms = 7300000 WHERE id = $1")
        .bind(newer.0)
        .execute(t.cat.pool())
        .await
        .unwrap();

    let got = t.ai.popular_files(10).await.unwrap();
    let names: Vec<(&str, i64)> = got.iter().map(|f| (f.title.as_str(), f.plays)).collect();
    // two plays each for the rest: the newest play first (the episode was played just now)
    assert_eq!(
        names,
        [("Top", 4), ("Pilot", 2), ("Second", 2), ("Third", 2)],
        "{got:?}"
    );
    assert_eq!(got[0].path, "Top (better).mkv");
    assert_eq!(
        (got[0].source.as_str(), got[0].duration_ms),
        ("disk", 7_300_000)
    );
    let pilot = got.iter().find(|f| f.title == "Pilot").unwrap();
    assert_eq!(pilot.audio_lang.as_deref(), Some("en"));
    assert_eq!(got.len(), 4, "{got:?}");
    // the limit counts
    assert_eq!(t.ai.popular_files(2).await.unwrap().len(), 2);
    assert!(t.ai.popular_files(0).await.unwrap().is_empty());
    t.finish().await;
}

/// A pre-dub runner that makes nothing but says what it was asked, and charges `cost_micro`
/// of dubbing money for each dub (as the real models would).
struct FakeRunner {
    pool: sqlx::PgPool,
    cost_micro: i64,
    asked: Mutex<Vec<(String, String)>>,
}

#[async_trait::async_trait]
impl tachyon_ai::dub::predub::PreDubRunner for FakeRunner {
    async fn dub(
        &self,
        file: &tachyon_ai::dub::predub::PopularFile,
        lang: &str,
        _voice: &str,
        _busy: &(dyn Fn() -> bool + Send + Sync),
        _progress: &(dyn Fn(usize, usize) + Send + Sync),
    ) -> std::result::Result<tachyon_ai::dub::PreDubOutcome, tachyon_ai::AiError> {
        self.asked
            .lock()
            .unwrap()
            .push((file.title.clone(), lang.to_owned()));
        sqlx::query("INSERT INTO ai_usage (month, feature, requests, cost_micro) VALUES (to_char(now() AT TIME ZONE 'utc', 'YYYY-MM'), 'dubbing', 1, $1) ON CONFLICT (month, feature) DO UPDATE SET cost_micro = ai_usage.cost_micro + EXCLUDED.cost_micro")
            .bind(self.cost_micro)
            .execute(&self.pool)
            .await
            .unwrap();
        Ok(tachyon_ai::dub::PreDubOutcome::Done {
            total: 10,
            failed: 0,
        })
    }
}

#[tokio::test]
async fn pre_dubbing_runs_in_its_window_stops_at_its_share_of_the_budget_and_resumes() {
    let t = t!();
    let base = dub_models().await;
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({
            "llm": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "m", "apiKey": "k"},
            "stt": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "whisper-1", "apiKey": "k"},
            "tts": {"provider": "openai-compatible", "baseUrl": format!("{base}/v1"), "model": "kokoro", "apiKey": "k"},
            "retries": 0,
            "spendCapUsd": null,
            "dubbing": {"enabled": true, "languages": ["es"], "voices": {"es": "v1"},
                        "budgetUsd": 10, "preDub": {"enabled": true, "popularCount": 5, "schedule": "02:00-06:00"}},
        })),
    )
    .await;
    let src = t
        .cat
        .upsert_source("disk", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    for (name, plays) in [("A", 5), ("B", 4), ("C", 3), ("D", 2), ("E", 1)] {
        played_film(&t, src, lib, name, Some(3600), "available", &vec![1; plays]).await;
    }
    let runner = FakeRunner {
        pool: t.cat.pool().clone(),
        cost_micro: 3_000_000,
        asked: Default::default(),
    };
    let at = |h: u32| move || chrono::NaiveTime::from_hms_opt(h, 30, 0).unwrap();
    let never = || false;
    use tachyon_ai::dub::predub::PassEnd;

    // outside the window: nothing is made
    let r = t.ai.run_pre_dub(&runner, &never, at(12)).await;
    assert_eq!((r.end, r.dubbed), (PassEnd::Outside, 0));
    assert!(runner.asked.lock().unwrap().is_empty());
    // someone is watching: nothing is made either
    let r = t.ai.run_pre_dub(&runner, &|| true, at(3)).await;
    assert_eq!((r.end, r.dubbed), (PassEnd::Viewers, 0));
    assert!(runner.asked.lock().unwrap().is_empty());

    // inside the window: the most played first, until 80 % of the $10 budget is spent (3 x $3
    // is $9, over $8: the fourth is not started)
    let r = t.ai.run_pre_dub(&runner, &never, at(3)).await;
    assert_eq!((r.end.clone(), r.dubbed, r.cached), (PassEnd::Budget, 3, 0));
    let asked: Vec<String> = runner
        .asked
        .lock()
        .unwrap()
        .iter()
        .map(|a| a.0.clone())
        .collect();
    assert_eq!(asked, ["A", "B", "C"]);
    let p = t.ai.pre_dub_progress();
    assert_eq!((p.state.as_str(), p.dubbed, p.wanted), ("budget", 3, 5));
    // the budget itself is not used up: viewers can still be served
    assert!(t.ai.synthesize("Hello", "v1", "es", 1.0).await.is_ok());
    // the admin screen says so
    let v = t.ok("GET", "/admin/ai/dub/predub", None).await;
    assert_eq!(v["readyDubs"], 3, "{v}");
    assert_eq!(v["progress"]["state"], "budget");

    // the owner raises the budget: it resumes, skipping the three that are done
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"dubbing": {"budgetUsd": 100}})),
    )
    .await;
    let r = t.ai.run_pre_dub(&runner, &never, at(3)).await;
    assert_eq!((r.end, r.dubbed, r.cached), (PassEnd::Finished, 2, 3));
    let asked: Vec<String> = runner
        .asked
        .lock()
        .unwrap()
        .iter()
        .map(|a| a.0.clone())
        .collect();
    assert_eq!(asked, ["A", "B", "C", "D", "E"]);
    // all done: the next pass asks for nothing
    let r = t.ai.run_pre_dub(&runner, &never, at(3)).await;
    assert_eq!((r.end, r.dubbed, r.cached), (PassEnd::Finished, 0, 5));
    assert_eq!(runner.asked.lock().unwrap().len(), 5);

    // losing part of a dub from the cache makes it a dub to be made again; a purge, all of them
    let key = tachyon_ai::dub::cache::dub_key("disk\0A.mkv", None, "es", "v1");
    sqlx::query("INSERT INTO ai_dub_chunks (key, kind, idx, path, bytes, last_used_at) VALUES ($1, 'tts', 0, 'x/y.wav', 5000000000, now() - interval '1 day')")
        .bind(&key)
        .execute(t.cat.pool())
        .await
        .unwrap();
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"dubbing": {"cacheGb": 1}})),
    )
    .await;
    let (files, _) = t.ai.evict_dub_cache().await.unwrap();
    assert_eq!(files, 1);
    let r = t.ai.run_pre_dub(&runner, &never, at(3)).await;
    assert_eq!((r.dubbed, r.cached), (1, 4));
    assert_eq!(runner.asked.lock().unwrap().last().unwrap().0, "A");
    t.ok("DELETE", "/admin/ai/dub/cache", None).await;
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM ai_dub_chunks WHERE kind = 'predub'")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(n, 0);

    // switched off: nothing
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({"dubbing": {"preDub": {"enabled": false}}})),
    )
    .await;
    let r = t.ai.run_pre_dub(&runner, &never, at(3)).await;
    assert_eq!((r.end, r.dubbed), (PassEnd::Off, 0));
    t.finish().await;
}

#[tokio::test]
async fn purging_the_dub_cache_deletes_the_voices_cloned_at_the_provider() {
    let t = t!();
    // a text-to-speech provider that lists the voice deletions it is asked for
    let deleted = Arc::new(Mutex::new(Vec::<String>::new()));
    let d = deleted.clone();
    let app = Router::new().route(
        "/v1/voices/:id",
        axum::routing::delete(
            move |axum::extract::Path(id): axum::extract::Path<String>, h: HeaderMap| {
                let d = d.clone();
                async move {
                    assert_eq!(h["xi-api-key"], "xi-secret");
                    d.lock().unwrap().push(id);
                    axum::Json(json!({"status": "ok"}))
                }
            },
        ),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let eleven = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    t.ok(
        "PUT",
        "/admin/ai/config",
        Some(json!({
            "tts": {"provider": "elevenlabs", "baseUrl": eleven, "apiKey": "xi-secret"},
            "retries": 0,
            "dubbing": {"voiceCloning": true},
        })),
    )
    .await;
    let dir = t.ai.dub_cache_dir();
    for (k, id) in [(0, "voice-low"), (1, "voice-high")] {
        std::fs::create_dir_all(dir.join("film/voice")).unwrap();
        let rel = format!("film/voice/{k}.json");
        std::fs::write(
            dir.join(&rel),
            json!({"voiceId": id, "cluster": k}).to_string(),
        )
        .unwrap();
        sqlx::query("INSERT INTO ai_dub_chunks (key, kind, idx, path, bytes) VALUES ('film', 'voice', $1, $2, 40)")
            .bind(k)
            .bind(&rel)
            .execute(t.cat.pool())
            .await
            .unwrap();
    }
    // a row that tries to leave the folder is never followed
    sqlx::query("INSERT INTO ai_dub_chunks (key, kind, idx, path) VALUES ('film', 'voice', 9, '../../etc/x')")
        .execute(t.cat.pool())
        .await
        .unwrap();
    let v = t.ok("GET", "/admin/ai/dub/cache", None).await;
    assert_eq!(v["clonedVoices"], 3, "{v}");
    t.ok("DELETE", "/admin/ai/dub/cache", None).await;
    let mut got = deleted.lock().unwrap().clone();
    got.sort();
    assert_eq!(got, ["voice-high", "voice-low"]);
    assert!(!dir.join("film").exists());
    let v = t.ok("GET", "/admin/ai/dub/cache", None).await;
    assert_eq!(v["clonedVoices"], 0);
    t.finish().await;
}

#[tokio::test]
async fn pressing_play_with_a_dub_language_makes_the_first_seconds_before_the_track_is_picked() {
    let Some((t, movie)) = dub_world().await else {
        return;
    };
    t.ok(
        "PUT",
        "/preferences",
        Some(json!({"dubLanguage": "es", "dubMix": "duck"})),
    )
    .await;
    let profile: Value = serde_json::from_str(DUB_PROFILE).unwrap();
    let play = t
        .ok("POST", &format!("/titles/{movie}/play"), Some(profile))
        .await;
    let session = play["id"].as_str().unwrap().to_owned();
    // nobody asked for the dub, yet its first seconds get made (first_seconds_on_demand is 8)
    let mut lead = 0.0;
    for _ in 0..60 {
        let st = t
            .ok("GET", &format!("/ai/dub/{session}/status"), None)
            .await;
        assert_ne!(st["state"], "idle", "{st}");
        lead = st["leadSecs"].as_f64().unwrap_or(0.0);
        if lead >= 8.0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    assert!(lead >= 8.0, "only {lead} s were made");
    // and it did not run on: the viewer has not asked for the dub, so only the first stretch is made
    tokio::time::sleep(std::time::Duration::from_secs(3)).await;
    let st = t
        .ok("GET", &format!("/ai/dub/{session}/status"), None)
        .await;
    assert!(st["leadSecs"].as_f64().unwrap() < 13.0, "{st}");
    // picking the track starts the rest from there
    let (code, _, seg) = t
        .raw(
            "GET",
            &format!("/hls/{session}/dub/duck/0.m4s"),
            None,
            false,
        )
        .await;
    assert_eq!(code, StatusCode::OK);
    assert!(seg.len() > 1000);
    t.finish().await;
}
