//! A copy the source it lives on cannot deliver in real time is passed over for one it can, against
//! a real Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a note when unset or unreachable).
//! Two simulated sources, a fast and a slow one, are judged by their own numbers.

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::{auth::Tokens, router, ApiState, MediaHooks};
use tachyon_catalog::*;
use tachyon_playback::source_fit::SourceStats;
use tower::ServiceExt;

static N: AtomicU32 = AtomicU32::new(0);

/// What the server "measured" of each source; the test changes it between plays.
type Measured = Arc<Mutex<HashMap<String, SourceStats>>>;

struct Hooks(Measured);
impl MediaHooks for Hooks {
    fn is_ready(&self, _source: &str, _path: &str) -> bool {
        false
    }
    fn source_stats(&self, name: &str) -> Option<SourceStats> {
        self.0.lock().unwrap().get(name).copied()
    }
}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: String,
    measured: Measured,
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
            "tachyon_versions_{}_{}",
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
        let measured = Measured::default();
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks(measured.clone())),
        );
        let mut t = Self {
            app: Router::new().nest("/api/v1", router(state)),
            cat,
            admin,
            name,
            token: String::new(),
            measured,
        };
        let (_, v) = t
            .call(
                "POST",
                "/auth/setup",
                Some(json!({"username": "joe", "password": "correct horse"})),
            )
            .await;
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

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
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
}

/// A source as the server would have measured it.
fn measured(conn_kbps: u64, lanes: usize, p50: u32, p95: u32) -> SourceStats {
    SourceStats {
        conn_kbps,
        lanes,
        p50_ms: Some(p50),
        p95_ms: Some(p95),
        typical_first_ms: None,
    }
}

struct Movie {
    id: TitleId,
    big: FileId,
    small: FileId,
}

/// A movie with a 60 GB remux (66 Mbit/s over two hours) and a 4 GB WEB-DL (4.4 Mbit/s), both on
/// the source `src`.
async fn movie(t: &T, name: &str, src: &str) -> Movie {
    let c = &t.cat;
    let s = c
        .upsert_source(src, SourceKind::Http, &json!({}))
        .await
        .unwrap();
    let lib = c
        .upsert_library(&format!("Lib {name}"), LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let id = c
        .upsert_movie(&NewTitle {
            library_id: Some(lib),
            year: Some(2010),
            ..NewTitle::new(name)
        })
        .await
        .unwrap();
    let mut files = Vec::new();
    for (path, size, release) in [
        (
            format!("m/{name}.2160p.Remux.mkv"),
            60_000_000_000i64,
            json!({"source": "Remux", "resolution": 2160, "video_codec": "H265"}),
        ),
        (
            format!("m/{name}.1080p.WEB-DL.mkv"),
            4_000_000_000,
            json!({"source": "WebDl", "resolution": 1080, "video_codec": "H264"}),
        ),
    ] {
        let f = c
            .upsert_file(s, &path, size, None, None, &release)
            .await
            .unwrap();
        c.attach_file_to_title(f, id).await.unwrap();
        sqlx::query("UPDATE files SET duration_ms = 7200000 WHERE id = $1")
            .bind(f.0)
            .execute(c.pool())
            .await
            .unwrap();
        files.push(f);
    }
    Movie {
        id,
        big: files[0],
        small: files[1],
    }
}

async fn played(t: &T, m: &Movie, body: Option<Value>) -> String {
    let (st, p) = t
        .call("POST", &format!("/titles/{}/play", m.id.0), body)
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    p["fileId"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn a_slow_source_gets_the_smaller_copy_and_a_fast_one_keeps_the_best() {
    let Some(t) = T::new().await else { return };
    let tag = format!(
        "{}_{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    );
    let (slow, fast, unknown) = (
        format!("slow_{tag}"),
        format!("fast_{tag}"),
        format!("unknown_{tag}"),
    );
    let on_slow = movie(&t, "Slow Film", &slow).await;
    let on_fast = movie(&t, "Fast Film", &fast).await;
    let on_unknown = movie(&t, "Unknown Film", &unknown).await;
    // nothing measured yet: the best copy, exactly as before
    assert_eq!(played(&t, &on_slow, None).await, on_slow.big.0.to_string());
    {
        let mut m = t.measured.lock().unwrap();
        // 22 Mbit/s a connection, one connection, slow answers: cannot carry 66 Mbit/s, can carry 4.4
        m.insert(slow.clone(), measured(22_000, 1, 1_200, 4_000));
        // 80 Mbit/s a connection over four: carries the remux
        m.insert(fast.clone(), measured(80_000, 4, 120, 140));
    }
    // the first play after the measurement was made a minute ago would be remembered; the memo only
    // starts with a measured source, so this is its first verdict
    assert_eq!(
        played(&t, &on_slow, None).await,
        on_slow.small.0.to_string()
    );
    assert_eq!(played(&t, &on_fast, None).await, on_fast.big.0.to_string());
    assert_eq!(
        played(&t, &on_unknown, None).await,
        on_unknown.big.0.to_string(),
        "no measurement: the old behaviour"
    );
    // the choice is kept: the slow source's speed recovers, the same copy plays
    t.measured
        .lock()
        .unwrap()
        .insert(slow.clone(), measured(200_000, 6, 100, 120));
    assert_eq!(
        played(&t, &on_slow, None).await,
        on_slow.small.0.to_string()
    );
    // a client that asks for the big copy by id gets it whatever the source can carry
    assert_eq!(
        played(
            &t,
            &on_slow,
            Some(json!({"fileId": on_slow.big.0.to_string()}))
        )
        .await,
        on_slow.big.0.to_string()
    );
    // a title with one copy has nothing to choose: it plays even on a source that cannot carry it
    let lone = movie(&t, "Lone Film", &slow).await;
    sqlx::query("DELETE FROM files WHERE id = $1")
        .bind(lone.small.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    t.measured
        .lock()
        .unwrap()
        .insert(slow.clone(), measured(22_000, 1, 1_200, 4_000));
    assert_eq!(played(&t, &lone, None).await, lone.big.0.to_string());
    t.finish().await;
}

#[tokio::test]
async fn when_no_copy_is_carried_the_best_one_plays_as_before() {
    let Some(t) = T::new().await else { return };
    let tag = format!(
        "{}_{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    );
    let src = format!("verysmall_{tag}");
    let m = movie(&t, "Hopeless Film", &src).await;
    // 2 Mbit/s: neither 4.4 nor 66 Mbit/s fits
    t.measured
        .lock()
        .unwrap()
        .insert(src, measured(2_000, 1, 500, 900));
    assert_eq!(played(&t, &m, None).await, m.big.0.to_string());
    t.finish().await;
}
