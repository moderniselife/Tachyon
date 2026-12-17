//! Watch-history imports against a real Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a note when
//! unset or unreachable): a second file from the same service adds to the first instead of replacing it.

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
    token: String,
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
            "tachyon_histimport_{}_{}",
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
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks),
        );
        let mut t = Self {
            app: Router::new().nest("/api/v1", router(state)),
            cat,
            admin,
            name,
            token: String::new(),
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

use chrono::NaiveDate;

fn day(d: u32) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(2024, 3, d)
}

async fn rows(
    t: &T,
    profile: i64,
) -> Vec<(String, i64, i32, Option<chrono::DateTime<chrono::Utc>>)> {
    sqlx::query_as(
        "SELECT media_type, tmdb_id, plays, last_watched FROM outside_watches
          WHERE profile_id = $1 AND source = 'netflix' ORDER BY media_type, tmdb_id",
    )
    .bind(profile)
    .fetch_all(t.cat.pool())
    .await
    .unwrap()
}

#[tokio::test]
async fn a_second_file_adds_to_the_first() {
    let Some(t) = T::new().await else { return };
    let pool = t.cat.pool().clone();
    let profile: i64 = sqlx::query_scalar("SELECT id FROM profiles ORDER BY id LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();

    // file A: a film and a show; file B: the same show (seen more, later) and another film
    let a = [
        (false, 11, "Film One", 1, day(1)),
        (true, 22, "Show Two", 3, day(5)),
    ];
    let b = [
        (true, 22, "Show Two", 7, day(9)),
        (false, 33, "Film Three", 2, day(2)),
    ];
    tachyon_api::save_history_import_for_test(&pool, profile, "netflix", false, &a)
        .await
        .unwrap();
    assert_eq!(rows(&t, profile).await.len(), 2);

    tachyon_api::save_history_import_for_test(&pool, profile, "netflix", false, &b)
        .await
        .unwrap();
    let after_b = rows(&t, profile).await;
    let ids: Vec<(&str, i64)> = after_b.iter().map(|r| (r.0.as_str(), r.1)).collect();
    assert_eq!(
        ids,
        [("movie", 11), ("movie", 33), ("tv", 22)],
        "union of both files"
    );
    let show = after_b.iter().find(|r| r.1 == 22).unwrap();
    assert_eq!(show.2, 7, "the larger play count wins");
    assert_eq!(
        show.3.unwrap().date_naive(),
        day(9).unwrap(),
        "the later date wins"
    );

    // a smaller, earlier repeat does not lower anything
    tachyon_api::save_history_import_for_test(&pool, profile, "netflix", false, &a)
        .await
        .unwrap();
    assert_eq!(
        rows(&t, profile).await,
        after_b,
        "importing file A again changes nothing"
    );
    tachyon_api::save_history_import_for_test(&pool, profile, "netflix", false, &b)
        .await
        .unwrap();
    assert_eq!(
        rows(&t, profile).await,
        after_b,
        "and neither does file B twice"
    );

    // the listing counts the union, and Remove still clears the service
    let (_, v) = t.call("GET", "/history/imports", None).await;
    assert_eq!(v["sources"][0]["titles"], 3, "{v}");
    let (status, _) = t.call("DELETE", "/history/imports/netflix", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(rows(&t, profile).await.is_empty());
    t.finish().await;
}

#[tokio::test]
async fn replace_leaves_only_the_new_files_titles() {
    let Some(t) = T::new().await else { return };
    let pool = t.cat.pool().clone();
    let profile: i64 = sqlx::query_scalar("SELECT id FROM profiles ORDER BY id LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    let a = [
        (false, 11, "Film One", 1, day(1)),
        (true, 22, "Show Two", 3, day(5)),
    ];
    let b = [
        (true, 22, "Show Two", 1, day(2)),
        (false, 33, "Film Three", 2, day(2)),
    ];
    tachyon_api::save_history_import_for_test(&pool, profile, "netflix", false, &a)
        .await
        .unwrap();
    // another service's rows are not touched by a replace
    tachyon_api::save_history_import_for_test(&pool, profile, "csv", false, &a)
        .await
        .unwrap();
    tachyon_api::save_history_import_for_test(&pool, profile, "netflix", true, &b)
        .await
        .unwrap();
    let after = rows(&t, profile).await;
    let ids: Vec<(&str, i64)> = after.iter().map(|r| (r.0.as_str(), r.1)).collect();
    assert_eq!(
        ids,
        [("movie", 33), ("tv", 22)],
        "only the new file's titles"
    );
    let show = after.iter().find(|r| r.1 == 22).unwrap();
    assert_eq!(
        show.2, 1,
        "replace takes the new file's count, not the larger"
    );
    let csv: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM outside_watches WHERE profile_id = $1 AND source = 'csv'",
    )
    .bind(profile)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(csv, 2, "the other service keeps its titles");
    t.finish().await;
}
