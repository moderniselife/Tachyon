//! The connection test routes against a real Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a
//! note when unset): the device download, and the title test reading a sample from a local
//! source, with rows to find.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::{auth::Tokens, router, ApiState, MediaHooks};
use tachyon_catalog::*;
use tachyon_source::Source;
use tower::ServiceExt;

static N: AtomicU32 = AtomicU32::new(0);

struct Hooks(HashMap<String, Arc<Source>>);
impl MediaHooks for Hooks {
    fn is_ready(&self, _: &str, _: &str) -> bool {
        false
    }
    fn source(&self, name: &str) -> Option<Arc<Source>> {
        self.0.get(name).cloned()
    }
}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: String,
    dir: tempfile::TempDir,
}

struct Raw {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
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
            "tachyon_conntest_{}_{}",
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
        let near: SourceCfg =
            serde_json::from_value(json!({"name": "near", "kind": "local", "root": dir.path()}))
                .unwrap();
        let mut sources = HashMap::new();
        sources.insert("near".to_string(), Arc::new(Source::new(near).unwrap()));
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks(sources)),
        );
        let mut t = Self {
            app: Router::new().nest("/api/v1", router(state)),
            cat,
            admin,
            name,
            token: String::new(),
            dir,
        };
        let r = t
            .raw(
                "POST",
                "/auth/setup",
                Some(json!({"username": "joe", "password": "correct horse"})),
            )
            .await;
        let v: Value = serde_json::from_slice(&r.body).unwrap();
        t.token = v["token"].as_str().unwrap().to_owned();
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

    async fn raw(&self, method: &str, path: &str, body: Option<Value>) -> Raw {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if !self.token.is_empty() {
            req = req.header("authorization", format!("Bearer {}", self.token));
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
        Raw {
            status,
            headers,
            body: res.into_body().collect().await.unwrap().to_bytes().to_vec(),
        }
    }

    async fn json(&self, path: &str) -> (StatusCode, Value) {
        let r = self.raw("GET", path, None).await;
        let v = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
        (r.status, v)
    }
}

use tachyon_source::SourceConfig as SourceCfg;

/// A movie whose 3 MB file is really on the "near" local source, one on a source the server has
/// no client for, and a movie with no file at all.
async fn seed(t: &T) -> (TitleId, TitleId) {
    let c = &t.cat;
    let near = c
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let lost = c
        .upsert_source("lost", SourceKind::Http, &json!({}))
        .await
        .unwrap();
    let lib = c
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    std::fs::create_dir_all(t.dir.path().join("m")).unwrap();
    std::fs::write(
        t.dir.path().join("m/Heat.2010.1080p.WEB-DL.mkv"),
        vec![5u8; 3_000_000],
    )
    .unwrap();
    let mut out = vec![];
    for (name, src, path) in [
        ("Heat", near, "m/Heat.2010.1080p.WEB-DL.mkv"),
        ("Ronin", lost, "m/Ronin.1998.1080p.WEB-DL.mkv"),
    ] {
        let movie = c
            .upsert_movie(&NewTitle {
                library_id: Some(lib),
                year: Some(2010),
                ..NewTitle::new(name)
            })
            .await
            .unwrap();
        let f = c
            .upsert_file(
                src,
                path,
                3_000_000,
                None,
                None,
                &json!({"resolution": 1080}),
            )
            .await
            .unwrap();
        c.attach_file_to_title(f, movie).await.unwrap();
        sqlx::query("UPDATE files SET duration_ms = 7200000 WHERE id = $1")
            .bind(f.0)
            .execute(c.pool())
            .await
            .unwrap();
        out.push(movie);
    }
    (out[0], out[1])
}

#[tokio::test]
async fn the_device_download_is_capped_and_never_stored() {
    let Some(t) = T::new().await else { return };
    let r = t.raw("GET", "/connection/ping", None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(r.headers["cache-control"], "private, no-store");
    let r = t.raw("GET", "/connection/test?bytes=100000", None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body.len(), 100_000);
    assert_eq!(r.headers["cache-control"], "private, no-store");
    // a huge ask is cut to the cap (only the header is read)
    let req = Request::builder()
        .uri("/api/v1/connection/test?bytes=999999999999")
        .header("authorization", format!("Bearer {}", t.token))
        .body(Body::empty())
        .unwrap();
    let res = t.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.headers()["content-length"], "33554432");
    drop(res);
    // signed-in only
    let req = Request::builder()
        .uri("/api/v1/connection/ping")
        .body(Body::empty())
        .unwrap();
    let res = t.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    // what a device speed means
    let (st, v) = t.json("/connection/verdict?mbps=80&pingMs=20").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["verdict"]["code"], "fast_4k");
    t.finish().await;
}

#[tokio::test]
async fn a_title_test_reads_from_the_source_and_names_the_slow_part() {
    let Some(t) = T::new().await else { return };
    let (heat, ronin) = seed(&t).await;
    let path = format!("/titles/{}/connection-test", heat.0);

    let (st, v) = t.json(&format!("{path}?clientMbps=100&pingMs=20")).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["sourceKind"], "local", "{v}");
    assert_eq!(v["sourceTested"], true);
    // it stops reading as soon as the speed is clear, so anywhere up to the whole 3 MB
    let read = v["sampleBytes"].as_u64().unwrap();
    let v_first_read = read;
    assert!((1..=3_000_000).contains(&read), "{v}");
    assert!(v["sourceMbps"].as_f64().unwrap() > 0.0);
    assert!(v["firstByteMs"].is_u64());
    assert!(v["fileId"].as_str().unwrap().parse::<i64>().is_ok());
    assert_eq!(v["verdict"]["code"], "fine_4k", "{v}");
    // nothing about where the file lives
    let text = v.to_string();
    assert!(!text.contains("Heat.2010") && !text.contains(t.dir.path().to_str().unwrap()));

    // a slow device is the slow part (the 3 MB in two hours needs almost nothing, so use the
    // measured speed against a small number)
    let (_, v) = t.json(&format!("{path}?clientMbps=0.001")).await;
    assert_eq!(v["verdict"]["code"], "client_slow", "{v}");

    // no client for the source: the read fails, and the device is not blamed
    let (st, v) = t
        .json(&format!("/titles/{}/connection-test?clientMbps=1", ronin.0))
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["verdict"]["code"], "source_failed", "{v}");

    // the test is not a play: no history, no session
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM watch_state")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(rows, 0);

    // the last played title, for the Settings test
    let (_, none) = t.json("/connection/sample-title").await;
    assert!(none["titleId"].is_null(), "{none}");
    sqlx::query(
        "INSERT INTO watch_state (profile_id, title_id, position_ms, played, last_played)
         SELECT p.id, $1, 1000, false, now() FROM profiles p LIMIT 1",
    )
    .bind(heat.0)
    .execute(t.cat.pool())
    .await
    .unwrap();
    let (st, last) = t.json("/connection/sample-title").await;
    assert_eq!(st, StatusCode::OK, "{last}");
    assert_eq!(last["titleId"], heat.0.to_string());
    assert_eq!(last["name"], "Heat");

    // the same file again within two minutes is answered from the sample just read: it costs no
    // slot of the 12 a minute, so repeating the test (leaving and coming back) is never held back
    let again = v_first_read;
    for _ in 0..15 {
        let (st, v) = t.json(&format!("{path}?clientMbps=100")).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!(v["sampleBytes"].as_u64().unwrap(), again, "{v}");
    }
    t.finish().await;
}
