//! Tests of the admin API and of library access in the client API, against a real Postgres
//! (`TACHYON_TEST_DATABASE_URL`; skipped with a note when unset or unreachable).

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use chrono::Utc;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::admin::{
    AdminHooks, BacklogInfo, ConfigEntry, PaceInfo, ProbeResult, SourceInfo, SyncJob, TaskInfo,
};
use tachyon_api::logbuf::{Level, LogBuffer};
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

struct Admin;

#[async_trait::async_trait]
impl AdminHooks for Admin {
    fn listen(&self) -> Option<String> {
        Some("0.0.0.0:8790".into())
    }
    fn indexer_stats(&self) -> Option<Value> {
        Some(
            json!({ "queued": 3, "running": 1, "built": 10, "failed": 0, "perMinute": 2.5, "queuedByPriority": { "Background": 3 } }),
        )
    }
    fn source_info(&self, name: &str) -> Option<SourceInfo> {
        (name == "webdav").then(|| SourceInfo {
            kind: "http".into(),
            base_url: Some("https://dav.example.com/dav".into()),
            has_auth: true,
            max_connections: 16,
            connections_in_use: 2,
            ..Default::default()
        })
    }
    async fn probe_source(&self, name: &str) -> Option<ProbeResult> {
        (name == "webdav").then(|| ProbeResult {
            ok: true,
            health: "healthy".into(),
            status: Some(207),
            latency_ms: 42,
            error: None,
            method: "PROPFIND".into(),
            checked_at: Utc::now(),
        })
    }
    fn start_sync(
        &self,
        sources: Option<Vec<String>>,
    ) -> std::result::Result<Vec<SyncJob>, String> {
        Ok(sources
            .unwrap_or_else(|| vec!["webdav".into()])
            .into_iter()
            .enumerate()
            .map(|(i, source)| SyncJob {
                id: i as u64 + 1,
                source,
                state: "queued".into(),
                started_at: None,
                finished_at: None,
                scanned: 0,
                stats: None,
                error: None,
            })
            .collect())
    }
    fn tasks(&self) -> Vec<TaskInfo> {
        vec![
            TaskInfo {
                id: "reconcile".into(),
                name: "Re-sync sources".into(),
                description: "".into(),
                schedule: "interval".into(),
                interval_secs: Some(43_200),
                last_run: None,
                last_duration_ms: None,
                last_result: None,
                next_run: None,
                state: "idle".into(),
                runnable: true,
                pace: None,
                last_24h: None,
            },
            TaskInfo {
                id: "markers".into(),
                name: "Intro and credits detection".into(),
                description: "".into(),
                schedule: "continuous".into(),
                interval_secs: None,
                last_run: None,
                last_duration_ms: None,
                last_result: None,
                next_run: None,
                state: "idle".into(),
                runnable: false,
                pace: Some(PaceInfo {
                    mode: "automatic".into(),
                    state: "waiting".into(),
                    limit: Some("viewers".into()),
                    message: "Waiting: someone is watching".into(),
                    per_hour: Some(42.0),
                    backlog: Some(BacklogInfo {
                        waiting: 2340,
                        episodes: Some(2300),
                        films: Some(40),
                        eta_secs: Some(172_800),
                        counted_at: None,
                    }),
                    ..Default::default()
                }),
                last_24h: Some(tachyon_api::admin::Last24h {
                    made: 3,
                    stopped: 17,
                }),
            },
        ]
    }
    fn run_task(&self, id: &str) -> std::result::Result<(), String> {
        if id == "reconcile" {
            Ok(())
        } else {
            Err("unknown task".into())
        }
    }
    fn config_info(&self) -> Vec<ConfigEntry> {
        vec![ConfigEntry {
            key: "listen".into(),
            value: json!("0.0.0.0:8790"),
            note: "".into(),
        }]
    }
}

struct T {
    app: Router,
    state: ApiState,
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
            "tachyon_admin_{}_{}",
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
        )
        .with_admin(Arc::new(Admin));
        let app = Router::new().nest("/api/v1", router(state.clone()));
        Some(Self {
            app,
            state,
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

    async fn send(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        token: Option<&str>,
        headers: &[(&str, &str)],
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        for (k, v) in headers {
            req = req.header(*k, *v);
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

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.send(method, path, body, self.token.as_deref(), &[])
            .await
    }

    async fn get(&self, path: &str) -> Value {
        let (s, v) = self.call("GET", path, None).await;
        assert_eq!(s, StatusCode::OK, "GET {path}: {v}");
        v
    }

    async fn post_ok(&self, path: &str, body: Value) -> Value {
        let (s, v) = self.call("POST", path, Some(body)).await;
        assert!(s.is_success(), "POST {path}: {s} {v}");
        v
    }

    /// First run: the admin account. Returns its token.
    async fn setup_admin(&mut self) -> String {
        let (s, v) = self
            .call(
                "POST",
                "/auth/setup",
                Some(json!({"username": "root", "password": "correct horse"})),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let tok = v["token"].as_str().unwrap().to_owned();
        self.token = Some(tok.clone());
        tok
    }

    async fn login(&self, user: &str, pass: &str) -> String {
        let (s, v) = self
            .send(
                "POST",
                "/auth/login",
                Some(json!({"username": user, "password": pass})),
                None,
                &[],
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v["token"].as_str().unwrap().to_owned()
    }

    /// Two libraries with one title each: a show "The Office" (Shows) and a movie "The Matrix" (Movies).
    async fn seed(&self) -> (LibraryId, LibraryId, TitleId, TitleId) {
        let c = &self.cat;
        let src = c.upsert_source("webdav", SourceKind::Http, &json!({"base_url": "https://u:p@dav.example.com/dav?token=abc", "password": "hunter2"})).await.unwrap();
        let shows = c
            .upsert_library(
                "Shows",
                LibraryKind::Shows,
                &json!({"rules": [{"path_prefixes": ["shows"]}]}),
            )
            .await
            .unwrap();
        let movies = c
            .upsert_library(
                "Movies",
                LibraryKind::Movies,
                &json!({"path_prefix": "movies"}),
            )
            .await
            .unwrap();
        let show = c
            .upsert_show(&NewTitle {
                library_id: Some(shows),
                ..NewTitle::new("The Office")
            })
            .await
            .unwrap();
        let season = c
            .upsert_season(show, 1, &NewTitle::new("Season 1"))
            .await
            .unwrap();
        let ep = c
            .upsert_episode(season, 1, &NewTitle::new("Pilot"))
            .await
            .unwrap();
        let f = c
            .upsert_file(
                src,
                "shows/The Office/S01E01.mkv",
                1_000_000,
                None,
                None,
                &json!({}),
            )
            .await
            .unwrap();
        c.attach_file_to_title(f, ep).await.unwrap();
        let movie = c
            .upsert_movie(&NewTitle {
                library_id: Some(movies),
                year: Some(1999),
                ..NewTitle::new("The Matrix")
            })
            .await
            .unwrap();
        let f = c
            .upsert_file(
                src,
                "movies/The Matrix (1999).mp4",
                5_000_000,
                None,
                None,
                &json!({}),
            )
            .await
            .unwrap();
        c.attach_file_to_title(f, movie).await.unwrap();
        sqlx::query("UPDATE files SET duration_ms = 3600000")
            .execute(c.pool())
            .await
            .unwrap();
        (shows, movies, show, movie)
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
async fn admin_routes_are_admin_only() {
    let mut t = t!();
    let admin_tok = t.setup_admin().await;
    t.seed().await;
    t.post_ok(
        "/admin/users",
        json!({"name": "kid", "password": "blue whale 42"}),
    )
    .await;
    let kid = t.login("kid", "blue whale 42").await;

    let gets = [
        "/admin/dashboard",
        "/admin/sessions",
        "/admin/activity/history",
        "/admin/activity/stats",
        "/admin/libraries",
        "/admin/sources",
        "/admin/sync",
        "/admin/users",
        "/admin/invites",
        "/admin/settings",
        "/admin/tasks",
        "/admin/logs",
        "/admin/logs/stream",
        "/admin/about",
    ];
    for path in gets {
        let (s, _) = t.send("GET", path, None, None, &[]).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{path} without a token");
        let (s, v) = t.send("GET", path, None, Some(&kid), &[]).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path} as a non-admin: {v}");
        assert_eq!(v["error"]["code"], "forbidden");
        if path.ends_with("/stream") {
            continue; // never ends; see logs_filter_and_stream
        }
        let (s, _) = t.send("GET", path, None, Some(&admin_tok), &[]).await;
        assert_eq!(s, StatusCode::OK, "{path} as an admin");
    }
    let writes = [
        (
            "POST",
            "/admin/libraries",
            json!({"name": "X", "kind": "movies", "rules": [{"all": true}]}),
        ),
        (
            "PUT",
            "/admin/libraries/1",
            json!({"name": "X", "kind": "movies", "rules": [{"all": true}]}),
        ),
        ("DELETE", "/admin/libraries/1", Value::Null),
        ("POST", "/admin/libraries/refresh", json!({})),
        ("POST", "/admin/sources/webdav/test", json!({})),
        ("POST", "/admin/sources/webdav/sync", json!({})),
        ("POST", "/admin/sources/sync", json!({})),
        (
            "POST",
            "/admin/users",
            json!({"name": "x", "password": "password1"}),
        ),
        ("PATCH", "/admin/users/1", json!({"admin": false})),
        (
            "POST",
            "/admin/users/1/password",
            json!({"password": "password1"}),
        ),
        ("DELETE", "/admin/users/1", Value::Null),
        ("POST", "/admin/users/1/profiles", json!({"name": "x"})),
        ("PATCH", "/admin/profiles/1", json!({"name": "x"})),
        ("DELETE", "/admin/profiles/1", Value::Null),
        ("POST", "/admin/invites", json!({})),
        ("DELETE", "/admin/invites/ABC", Value::Null),
        ("PUT", "/admin/settings", json!({"server_name": "x"})),
        ("POST", "/admin/tasks/reconcile/run", json!({})),
    ];
    for (m, path, body) in writes {
        let body = if body.is_null() { None } else { Some(body) };
        let (s, v) = t.send(m, path, body, Some(&kid), &[]).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{m} {path} as a non-admin: {v}");
    }
    // The non-admin's data was untouched.
    assert_eq!(
        t.get("/admin/users").await["users"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    t.finish().await;
}

#[tokio::test]
async fn library_crud() {
    let mut t = t!();
    t.setup_admin().await;
    t.seed().await;
    let bad = |body: Value| {
        let t = &t;
        async move { t.call("POST", "/admin/libraries", Some(body)).await }
    };
    assert_eq!(
        bad(json!({"name": " ", "kind": "movies", "rules": [{"all": true}]}))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        bad(json!({"name": "A", "kind": "podcasts", "rules": [{"all": true}]}))
            .await
            .0,
        StatusCode::BAD_REQUEST,
        "kind outside the catalog's kinds"
    );
    assert_eq!(
        bad(json!({"name": "A", "kind": "movies", "rules": []}))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        bad(json!({"name": "A", "kind": "movies", "rules": [{}]}))
            .await
            .0,
        StatusCode::BAD_REQUEST,
        "a rule with neither source nor prefix matches nothing"
    );
    let (s, v) =
        bad(json!({"name": "A", "kind": "movies", "rules": [{"sources": ["nope"]}]})).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(v["error"]["message"].as_str().unwrap().contains("nope"));

    let (s, v) = t
        .call("POST", "/admin/libraries", Some(json!({"name": "Anime", "kind": "anime", "rules": [{"sources": ["webdav"], "pathPrefixes": ["/anime/", "anime/"], "excludePrefixes": ["anime/raw"]}]})))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let id = v["id"].as_str().unwrap().to_owned();
    assert_eq!(
        v["rules"][0]["pathPrefixes"],
        json!(["anime"]),
        "slashes trimmed, duplicates dropped"
    );
    assert_eq!(
        bad(json!({"name": "Anime", "kind": "movies", "rules": [{"all": true}]}))
            .await
            .0,
        StatusCode::CONFLICT
    );

    // The rules are stored in the form the ingester reads.
    let stored: Value = sqlx::query_scalar("SELECT rules FROM libraries WHERE id = $1")
        .bind(id.parse::<i64>().unwrap())
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(
        stored,
        json!({"rules": [{"sources": ["webdav"], "path_prefixes": ["anime"], "exclude_prefixes": ["anime/raw"]}]})
    );

    let list = t.get("/admin/libraries").await;
    let libs = list["libraries"].as_array().unwrap();
    assert_eq!(libs.len(), 3);
    assert_eq!(libs[0]["name"], "Shows");
    assert_eq!(libs[0]["titles"], 1);
    assert_eq!(libs[0]["files"], 1);
    assert_eq!(libs[0]["bytes"], 1_000_000);
    assert_eq!(
        libs[1]["rules"][0]["pathPrefixes"],
        json!(["movies"]),
        "the single-rule form reads back too"
    );
    assert_eq!(list["sources"], json!(["webdav"]));

    let (s, v) = t
        .call(
            "PUT",
            &format!("/admin/libraries/{id}"),
            Some(json!({"name": "Anime & more", "kind": "mixed", "rules": [{"all": true}]})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        t.get("/admin/libraries").await["libraries"][2]["name"],
        "Anime & more"
    );
    let (s, _) = t
        .call(
            "PUT",
            "/admin/libraries/9999",
            Some(json!({"name": "x", "kind": "mixed", "rules": [{"all": true}]})),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Deleting a library keeps its titles and removes it from access lists.
    t.post_ok("/admin/users", json!({"name": "pal", "password": "blue whale 43", "libraries": [1, id.parse::<i64>().unwrap()]})).await;
    let (s, _) = t
        .call("DELETE", &format!("/admin/libraries/{id}"), None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = t
        .call("DELETE", &format!("/admin/libraries/{id}"), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let users = t.get("/admin/users").await;
    let pal = users["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["name"] == "pal")
        .unwrap();
    assert_eq!(pal["libraries"], json!(["1"]));
    let (s, v) = t.call("DELETE", "/admin/libraries/2", None).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    let titles: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM titles WHERE name = 'The Matrix' AND library_id IS NULL",
    )
    .fetch_one(t.cat.pool())
    .await
    .unwrap();
    assert_eq!(titles, 1, "titles survive their library");
    assert_eq!(t.get("/admin/libraries").await["unassigned"]["titles"], 1);

    assert_eq!(
        t.post_ok("/admin/libraries/refresh", json!({})).await["reassigned"],
        0
    );
    t.finish().await;
}

#[tokio::test]
async fn user_crud_and_invites() {
    let mut t = t!();
    let admin_tok = t.setup_admin().await;
    t.seed().await;

    // create
    let (s, _) = t
        .call(
            "POST",
            "/admin/users",
            Some(json!({"name": "", "password": "long enough"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = t
        .call(
            "POST",
            "/admin/users",
            Some(json!({"name": "a", "password": "short"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = t
        .call(
            "POST",
            "/admin/users",
            Some(json!({"name": "a", "password": "long enough", "libraries": [999]})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "unknown library");
    let (s, v) = t.call("POST", "/admin/users", Some(json!({"name": "Ann", "password": "green otter 7", "libraries": [1], "maxRating": "PG-13"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["libraries"], json!(["1"]));
    assert_eq!(v["maxRating"], "PG-13");
    assert_eq!(v["admin"], false);
    assert_eq!(v["profiles"][0]["name"], "Ann");
    let ann_id = v["id"].as_str().unwrap().to_owned();
    let (s, _) = t
        .call(
            "POST",
            "/admin/users",
            Some(json!({"name": "ann", "password": "green otter 7"})),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "names are unique ignoring case");
    let stored: Value = sqlx::query_scalar("SELECT permissions FROM users WHERE name = 'Ann'")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(
        stored,
        json!({"admin": false, "libraries": [1], "maxRating": "PG-13"})
    );
    let ann = t.login("Ann", "green otter 7").await;
    assert_eq!(
        t.send("GET", "/auth/me", None, Some(&ann), &[]).await.1["user"]["admin"],
        false
    );

    // edit access, promote, rename
    let (s, v) = t
        .call(
            "PATCH",
            &format!("/admin/users/{ann_id}"),
            Some(json!({"libraries": null, "name": "Annie"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["libraries"], Value::Null);
    assert_eq!(v["name"], "Annie");
    assert_eq!(v["maxRating"], "PG-13", "untouched fields stay");
    let (s, v) = t
        .call(
            "PATCH",
            &format!("/admin/users/{ann_id}"),
            Some(json!({"admin": true})),
        )
        .await;
    assert_eq!((s, &v["admin"]), (StatusCode::OK, &json!(true)));
    let (s, _) = t
        .send("GET", "/admin/dashboard", None, Some(&ann), &[])
        .await;
    assert_eq!(
        s,
        StatusCode::OK,
        "permissions are read on every request: promotion is immediate"
    );
    t.call(
        "PATCH",
        &format!("/admin/users/{ann_id}"),
        Some(json!({"admin": false})),
    )
    .await;
    let (s, _) = t
        .send("GET", "/admin/dashboard", None, Some(&ann), &[])
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "and so is demotion");

    // guards
    let users = t.get("/admin/users").await;
    let root_id = users["users"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(users["users"][0]["name"], "root");
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/admin/users/{root_id}"),
            Some(json!({"admin": false}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        t.call("DELETE", &format!("/admin/users/{root_id}"), None)
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        t.call("PATCH", "/admin/users/9999", Some(json!({"name": "x"})))
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    // password reset
    assert_eq!(
        t.call(
            "POST",
            &format!("/admin/users/{ann_id}/password"),
            Some(json!({"password": "short"}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        t.call(
            "POST",
            &format!("/admin/users/{ann_id}/password"),
            Some(json!({"password": "brand new pass"}))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        t.send(
            "POST",
            "/auth/login",
            Some(json!({"username": "Annie", "password": "green otter 7"})),
            None,
            &[]
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    t.login("Annie", "brand new pass").await;

    // profiles
    let (s, v) = t
        .call(
            "POST",
            &format!("/admin/users/{ann_id}/profiles"),
            Some(json!({"name": "Kids"})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let kids = v["id"].as_str().unwrap().to_owned();
    assert_eq!(
        t.call(
            "POST",
            &format!("/admin/users/{ann_id}/profiles"),
            Some(json!({"name": "Kids"}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        t.call(
            "PATCH",
            &format!("/admin/profiles/{kids}"),
            Some(json!({"name": "Little ones"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let users = t.get("/admin/users").await;
    let a = users["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["id"] == ann_id.as_str())
        .unwrap();
    assert_eq!(a["profiles"].as_array().unwrap().len(), 2);
    assert_eq!(
        t.call("DELETE", &format!("/admin/profiles/{kids}"), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let first = a["profiles"][0]["id"].as_str().unwrap();
    assert_eq!(
        t.call("DELETE", &format!("/admin/profiles/{first}"), None)
            .await
            .0,
        StatusCode::CONFLICT,
        "the last profile stays"
    );

    // invites
    let (s, _) = t
        .call("POST", "/admin/invites", Some(json!({"expiresInHours": 0})))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = t
        .call("POST", "/admin/invites", Some(json!({"libraries": [42]})))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, inv) = t
        .call(
            "POST",
            "/admin/invites",
            Some(json!({"expiresInHours": 24, "libraries": [2], "note": "for Sam"})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{inv}");
    let code = inv["code"].as_str().unwrap().to_owned();
    assert_eq!(code.len(), 16);
    assert_eq!(inv["status"], "active");
    assert_eq!(inv["libraries"], json!(["2"]));

    let (s, v) = t
        .send("GET", &format!("/auth/invite/{code}"), None, None, &[])
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["valid"], true);
    assert_eq!(
        t.send("GET", "/auth/invite/NOPE", None, None, &[]).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.send(
            "POST",
            &format!("/auth/invite/{code}"),
            Some(json!({"username": "sam", "password": "short"})),
            None,
            &[]
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        t.send(
            "POST",
            &format!("/auth/invite/{code}"),
            Some(json!({"username": "root", "password": "long enough"})),
            None,
            &[]
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let (s, v) = t
        .send(
            "POST",
            &format!("/auth/invite/{}", code.to_lowercase()),
            Some(json!({"username": "sam", "password": "red panda 99"})),
            None,
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["user"]["name"], "sam");
    assert_eq!(v["user"]["admin"], false);
    let sam: Value = sqlx::query_scalar("SELECT permissions FROM users WHERE name = 'sam'")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(
        sam,
        json!({"admin": false, "libraries": [2]}),
        "the invite's library access carries over"
    );
    // one use only
    assert_eq!(
        t.send(
            "POST",
            &format!("/auth/invite/{code}"),
            Some(json!({"username": "sam2", "password": "red panda 99"})),
            None,
            &[]
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.get("/admin/invites").await["invites"][0]["status"],
        "used"
    );

    // expiry
    let (_, inv2) = t.call("POST", "/admin/invites", Some(json!({}))).await;
    let code2 = inv2["code"].as_str().unwrap().to_owned();
    sqlx::query("UPDATE invites SET expires_at = now() - interval '1 minute' WHERE code = $1")
        .bind(&code2)
        .execute(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(
        t.send(
            "POST",
            &format!("/auth/invite/{code2}"),
            Some(json!({"username": "late", "password": "red panda 100"})),
            None,
            &[]
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    // switched off in settings
    let (_, inv3) = t
        .call("POST", "/admin/invites", Some(json!({"maxUses": 5})))
        .await;
    let code3 = inv3["code"].as_str().unwrap().to_owned();
    t.call(
        "PUT",
        "/admin/settings",
        Some(json!({"invites_enabled": false})),
    )
    .await;
    assert_eq!(
        t.send(
            "POST",
            &format!("/auth/invite/{code3}"),
            Some(json!({"username": "off", "password": "pw ffo 2026"})),
            None,
            &[]
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    t.call(
        "PUT",
        "/admin/settings",
        Some(json!({"invites_enabled": true})),
    )
    .await;
    assert_eq!(
        t.send(
            "POST",
            &format!("/auth/invite/{code3}"),
            Some(json!({"username": "on", "password": "pw no 2026"})),
            None,
            &[]
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        t.call("DELETE", &format!("/admin/invites/{code3}"), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        t.call("DELETE", &format!("/admin/invites/{code3}"), None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    // delete a user: their profiles and watch state go, the admin cannot delete themself
    let sam_id = t.get("/admin/users").await["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["name"] == "sam")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        t.call("DELETE", &format!("/admin/users/{sam_id}"), None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM profiles WHERE name = 'sam'")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(left, 0);
    let _ = admin_tok;
    t.finish().await;
}

#[tokio::test]
async fn library_access_hides_titles_from_the_client_api() {
    let mut t = t!();
    t.setup_admin().await;
    let (shows, movies, show, movie) = t.seed().await;
    t.post_ok(
        "/admin/users",
        json!({"name": "shows-only", "password": "password one", "libraries": [shows.0]}),
    )
    .await;
    t.post_ok(
        "/admin/users",
        json!({"name": "nothing", "password": "password two", "libraries": []}),
    )
    .await;
    t.post_ok(
        "/admin/users",
        json!({"name": "everything", "password": "password three", "libraries": null}),
    )
    .await;
    let only = t.login("shows-only", "password one").await;
    let none = t.login("nothing", "password two").await;
    let all = t.login("everything", "password three").await;
    let root = t.token.clone().unwrap();
    let get = |tok: &str, path: String| {
        let t = &t;
        let tok = tok.to_owned();
        async move { t.send("GET", &path, None, Some(&tok), &[]).await }
    };
    let ids = |v: &Value| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|l| l["name"].as_str().unwrap().to_owned())
            .collect()
    };

    // libraries
    assert_eq!(ids(&get(&only, "/libraries".into()).await.1), ["Shows"]);
    assert_eq!(
        ids(&get(&none, "/libraries".into()).await.1),
        Vec::<String>::new()
    );
    assert_eq!(
        ids(&get(&all, "/libraries".into()).await.1),
        ["Shows", "Movies"]
    );
    assert_eq!(
        ids(&get(&root, "/libraries".into()).await.1),
        ["Shows", "Movies"]
    );

    // library titles
    let (s, v) = get(&only, format!("/libraries/{}/titles", shows.0)).await;
    assert_eq!(
        (s, v["items"][0]["title"].as_str()),
        (StatusCode::OK, Some("The Office"))
    );
    assert_eq!(
        get(&only, format!("/libraries/{}/titles", movies.0))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&none, format!("/libraries/{}/titles", shows.0)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&all, format!("/libraries/{}/titles", movies.0)).await.0,
        StatusCode::OK
    );

    // detail, children, next
    assert_eq!(
        get(&only, format!("/titles/{}", show.0)).await.0,
        StatusCode::OK
    );
    assert_eq!(
        get(&only, format!("/titles/{}", movie.0)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&only, format!("/titles/{}/next", movie.0)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&none, format!("/titles/{}", show.0)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&only, format!("/titles/{}/children", show.0)).await.0,
        StatusCode::OK
    );
    assert_eq!(
        get(&none, format!("/titles/{}/children", show.0)).await.0,
        StatusCode::NOT_FOUND
    );
    // an episode inherits its show's library
    let ep: i64 = sqlx::query_scalar("SELECT id FROM titles WHERE kind = 'episode'")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(get(&only, format!("/titles/{ep}")).await.0, StatusCode::OK);
    assert_eq!(
        get(&none, format!("/titles/{ep}")).await.0,
        StatusCode::NOT_FOUND
    );

    // search
    let q = |tok: &str, q: &str| {
        let get = &get;
        let tok = tok.to_owned();
        let q = q.to_owned();
        async move {
            get(&tok, format!("/search?q={q}")).await.1["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| i["title"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(q(&all, "The").await.len(), 2);
    assert_eq!(q(&only, "The").await, ["The Office"]);
    assert!(q(&none, "The").await.is_empty());

    // home: recently-added rows and continue-watching (home lists titles that have art)
    sqlx::query("UPDATE titles SET metadata = metadata || '{\"poster\": \"/art/p\"}'::jsonb WHERE kind IN ('movie', 'show')").execute(t.cat.pool()).await.unwrap();
    let rows = |v: &Value| -> Vec<String> {
        v["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let (_, home_all) = get(&all, "/home".into()).await;
    assert_eq!(rows(&home_all).len(), 2);
    let (_, home_only) = get(&only, "/home".into()).await;
    assert_eq!(rows(&home_only), [format!("recently-added:{}", shows.0)]);
    assert!(home_only["hero"]["title"] != "The Matrix");
    let (_, home_none) = get(&none, "/home".into()).await;
    assert!(rows(&home_none).is_empty());
    assert!(home_none["hero"].is_null());

    // progress in a hidden title (started while the user had access) does not leak through "continue"
    let prof: i64 = sqlx::query_scalar(
        "SELECT p.id FROM profiles p JOIN users u ON u.id = p.user_id WHERE u.name = 'shows-only'",
    )
    .fetch_one(t.cat.pool())
    .await
    .unwrap();
    t.cat
        .set_watch_state(ProfileId(prof), movie, 600_000, false)
        .await
        .unwrap();
    let (_, home_only) = get(&only, "/home".into()).await;
    assert!(
        !rows(&home_only).contains(&"continue".to_owned()),
        "{home_only}"
    );
    assert!(!home_only.to_string().contains("The Matrix"));

    // play, watched
    let post = |tok: &str, path: String| {
        let t = &t;
        let tok = tok.to_owned();
        async move {
            t.send("POST", &path, Some(json!({})), Some(&tok), &[])
                .await
        }
    };
    assert_eq!(
        post(&only, format!("/titles/{}/play", show.0)).await.0,
        StatusCode::OK
    );
    assert_eq!(
        post(&only, format!("/titles/{}/play", movie.0)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        post(&none, format!("/titles/{}/play", show.0)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        post(&only, format!("/titles/{}/watched", movie.0)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        post(&all, format!("/titles/{}/play", movie.0)).await.0,
        StatusCode::OK
    );

    // an admin flagged account with a library list still sees everything
    let (s, _) = t
        .call(
            "PATCH",
            &format!(
                "/admin/users/{}",
                t.get("/admin/users").await["users"][1]["id"]
                    .as_str()
                    .unwrap()
            ),
            Some(json!({"admin": true, "libraries": [shows.0]})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        ids(&get(&only, "/libraries".into()).await.1),
        ["Shows", "Movies"],
        "admins see every library"
    );
    t.finish().await;
}

#[tokio::test]
async fn analysis_ceilings_are_blank_zero_or_a_number() {
    let mut t = t!();
    t.setup_admin().await;
    let find = |v: &Value, k: &str| {
        v["settings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["key"] == k)
            .cloned()
            .unwrap()
    };
    let keys = [
        "trickplay_per_hour",
        "markers_per_hour",
        "loudness_per_hour",
    ];
    // blank (automatic) is the default and says it may be left blank
    let v = t.get("/admin/settings").await;
    for k in keys {
        let s = find(&v, k);
        assert_eq!(s["value"], Value::Null, "{k}");
        assert_eq!(s["default"], Value::Null, "{k}");
        assert_eq!(s["nullable"], true, "{k}");
    }
    assert_eq!(find(&v, "index_workers")["nullable"], false);
    // a number, 0 (off), and back to blank (null or an empty string)
    for (sent, back) in [
        (json!(40), json!(40)),
        (json!(0), json!(0)),
        (Value::Null, Value::Null),
        (json!(25), json!(25)),
        (json!(""), Value::Null),
        (json!("  "), Value::Null),
    ] {
        let body = json!({"trickplay_per_hour": sent, "markers_per_hour": sent, "loudness_per_hour": sent});
        let (s, r) = t.call("PUT", "/admin/settings", Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{sent}: {r}");
        let v = t.get("/admin/settings").await;
        for k in keys {
            assert_eq!(find(&v, k)["value"], back, "{k} after {sent}");
        }
        // what the server reads at start: a blank is saved, and beats the config file
        let saved = tachyon_api::admin::saved_settings(&t.cat).await;
        for k in keys {
            assert_eq!(saved.get(k), Some(&back), "{k} saved after {sent}");
        }
    }
    // not blank-able, or not a number: refused
    for bad in [
        json!({"index_workers": null}),
        json!({"markers_per_hour": "lots"}),
        json!({"markers_per_hour": -1}),
        json!({"markers_per_hour": 1.5}),
    ] {
        let (s, v) = t.call("PUT", "/admin/settings", Some(bad.clone())).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}: {v}");
    }
    // the tasks list carries each job's pace
    let tasks = t.get("/admin/tasks").await;
    let markers = tasks["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == "markers")
        .unwrap();
    assert_eq!(markers["pace"]["mode"], "automatic");
    assert_eq!(markers["pace"]["limit"], "viewers");
    assert_eq!(markers["pace"]["message"], "Waiting: someone is watching");
    assert_eq!(markers["pace"]["perHour"], 42.0);
    assert_eq!(markers["last24h"], json!({"made": 3, "stopped": 17}));
    assert_eq!(markers["pace"]["backlog"]["waiting"], 2340);
    assert_eq!(markers["pace"]["backlog"]["episodes"], 2300);
    assert_eq!(markers["pace"]["backlog"]["etaSecs"], 172_800);
    assert!(
        tasks["tasks"][0].get("pace").is_none(),
        "no pace on other tasks"
    );
    t.finish().await;
}

#[tokio::test]
async fn settings_round_trip() {
    let mut t = t!();
    t.setup_admin().await;
    let v = t.get("/admin/settings").await;
    let find = |v: &Value, k: &str| {
        v["settings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["key"] == k)
            .cloned()
            .unwrap()
    };
    assert_eq!(find(&v, "server_name")["value"], "Tachyon");
    assert_eq!(find(&v, "index_workers")["value"], 4);
    assert_eq!(find(&v, "index_workers")["restart"], true);
    assert_eq!(find(&v, "server_name")["restart"], false);
    assert_eq!(v["config"][0]["key"], "listen");
    assert_eq!(v["remote"]["listen"], "0.0.0.0:8790");

    let (s, r) = t.call("PUT", "/admin/settings", Some(json!({"server_name": "  Joe's Tachyon ", "index_workers": 8, "transcode_hw_accel": "vaapi", "reconcile_hours": 6.5, "transcode_max_sessions": 3}))).await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let mut saved: Vec<&str> = r["saved"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect();
    saved.sort_unstable();
    assert_eq!(
        saved,
        [
            "index_workers",
            "reconcile_hours",
            "server_name",
            "transcode_hw_accel",
            "transcode_max_sessions"
        ]
    );
    let mut restart: Vec<&str> = r["restartRequired"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect();
    restart.sort_unstable();
    assert_eq!(restart, ["index_workers", "reconcile_hours"]);

    let v = t.get("/admin/settings").await;
    assert_eq!(find(&v, "server_name")["value"], "Joe's Tachyon");
    assert_eq!(find(&v, "index_workers")["value"], 8);
    assert_eq!(find(&v, "reconcile_hours")["value"], 6.5);
    assert_eq!(find(&v, "transcode_hw_accel")["value"], "vaapi");
    assert_eq!(
        find(&v, "transcode_enabled")["value"],
        true,
        "unsaved settings read as their default"
    );
    assert_eq!(
        t.get("/admin/dashboard").await["server"]["name"],
        "Joe's Tachyon"
    );
    let stored: Value =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'index_workers'")
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert_eq!(stored, json!(8));
    assert_eq!(
        tachyon_api::admin::setting(&t.cat, "transcode_max_sessions").await,
        json!(3)
    );
    assert_eq!(
        tachyon_api::admin::setting(&t.cat, "transcode_threads").await,
        json!(0)
    );

    // validation: nothing is saved when any value is bad
    for bad in [
        json!({"index_workers": -1}),
        json!({"index_workers": "many"}),
        json!({"nope": 1}),
        json!({"transcode_hw_accel": "magic"}),
        json!({"server_name": ""}),
        json!({"public_url": "ftp://x"}),
    ] {
        let (s, v) = t.call("PUT", "/admin/settings", Some(bad.clone())).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}: {v}");
    }
    let (s, _) = t
        .call(
            "PUT",
            "/admin/settings",
            Some(json!({"server_name": "Ok", "index_workers": 999})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(
        find(&t.get("/admin/settings").await, "server_name")["value"],
        "Joe's Tachyon"
    );
    t.finish().await;
}

#[tokio::test]
async fn metadata_keys_are_written_never_read_back() {
    let mut t = t!();
    t.setup_admin().await;
    let find = |v: &Value, k: &str| {
        v["settings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["key"] == k)
            .cloned()
            .unwrap()
    };
    let v = t.get("/admin/settings").await;
    let f = find(&v, "fanart_api_key");
    assert_eq!(f["type"], "secret");
    assert_eq!(f["group"], "keys");
    assert_eq!(f["isSet"], false);
    // fanart.tv isn't checked online, so the test needs no network.
    let (s, r) = t
        .call(
            "PUT",
            "/admin/settings",
            Some(json!({"fanart_api_key": "  abcdef0123456789secret  "})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    let stored: Value =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'fanart_api_key'")
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert_eq!(stored, json!("abcdef0123456789secret"));
    let v = t.get("/admin/settings").await;
    assert!(
        !v.to_string().contains("abcdef0123456789secret"),
        "the key never comes back: {v}"
    );
    let f = find(&v, "fanart_api_key");
    assert_eq!(f["isSet"], true);
    assert_eq!(f["value"], "");
    // not even its last characters
    assert!(f["hint"].is_null());
    for bad in [
        json!({"fanart_api_key": "has a space"}),
        json!({"fanart_api_key": 5}),
    ] {
        let (s, _) = t.call("PUT", "/admin/settings", Some(bad)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
    }
    // Empty clears it.
    let (s, _) = t
        .call(
            "PUT",
            "/admin/settings",
            Some(json!({"fanart_api_key": ""})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        find(&t.get("/admin/settings").await, "fanart_api_key")["isSet"],
        false
    );
    t.finish().await;
}

#[tokio::test]
async fn sources_never_expose_secrets() {
    let mut t = t!();
    t.setup_admin().await;
    t.seed().await;
    let v = t.get("/admin/sources").await;
    let text = v.to_string();
    for secret in ["hunter2", "token=abc", "u:p@", "abc"] {
        assert!(!text.contains(secret), "{secret} leaked: {text}");
    }
    let s = &v["sources"][0];
    assert_eq!(s["name"], "webdav");
    assert_eq!(s["baseUrl"], "https://dav.example.com/dav");
    assert_eq!(s["hasAuth"], true);
    assert_eq!(s["connections"], json!({"inUse": 2, "max": 16}));
    assert_eq!(s["files"], 2);
    assert_eq!(s["health"], "unknown");
    let d = t.get("/admin/dashboard").await;
    assert!(!d.to_string().contains("hunter2"));
    assert_eq!(d["indexer"]["queued"], 3);
    assert_eq!(d["sources"][0]["name"], "webdav");

    // test a source: the probe result is stored as the source's health
    let r = t.post_ok("/admin/sources/webdav/test", json!({})).await;
    assert_eq!(
        (
            r["ok"].as_bool(),
            r["latencyMs"].as_u64(),
            r["status"].as_u64()
        ),
        (Some(true), Some(42), Some(207))
    );
    let s = &t.get("/admin/sources").await["sources"][0];
    assert_eq!(
        (s["health"].as_str(), s["latencyP50Ms"].as_i64()),
        (Some("healthy"), Some(42))
    );
    assert_eq!(
        t.call("POST", "/admin/sources/nope/test", Some(json!({})))
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    // sync
    let r = t.post_ok("/admin/sources/webdav/sync", json!({})).await;
    assert_eq!(r["jobs"][0]["source"], "webdav");
    assert_eq!(
        t.call("POST", "/admin/sources/nope/sync", Some(json!({})))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.post_ok("/admin/sources/sync", json!({})).await["jobs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // tasks
    assert_eq!(t.get("/admin/tasks").await["tasks"][0]["id"], "reconcile");
    assert_eq!(
        t.call("POST", "/admin/tasks/reconcile/run", Some(json!({})))
            .await
            .0,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        t.call("POST", "/admin/tasks/nope/run", Some(json!({})))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    t.finish().await;
}

#[tokio::test]
async fn now_playing_and_history() {
    let mut t = t!();
    t.setup_admin().await;
    let (_, _, show, movie) = t.seed().await;
    t.post_ok(
        "/admin/users",
        json!({"name": "viewer", "password": "pw reweiv 2026"}),
    )
    .await;
    let viewer = t.login("viewer", "pw reweiv 2026").await;
    assert_eq!(
        t.get("/admin/sessions").await["sessions"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    let hdr = [
        ("x-tachyon-client", "Tachyon Web"),
        ("x-forwarded-for", "203.0.113.7"),
    ];
    let (s, play) = t
        .send(
            "POST",
            &format!("/titles/{}/play", show.0),
            Some(json!({})),
            Some(&viewer),
            &hdr,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{play}");
    let sid = play["id"].as_str().unwrap().to_owned();
    let (s, play2) = t
        .send(
            "POST",
            &format!("/titles/{}/play", movie.0),
            Some(json!({})),
            Some(&viewer),
            &[(
                "user-agent",
                "Mozilla/5.0 (Windows NT 10.0) AppleWebKit/537 Chrome/126 Safari/537",
            )],
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let sid2 = play2["id"].as_str().unwrap().to_owned();

    let live = t.get("/admin/sessions").await;
    let list = live["sessions"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    let a = list.iter().find(|s| s["id"] == sid.as_str()).unwrap();
    assert_eq!(a["user"], "viewer");
    assert_eq!(a["profile"], "viewer");
    assert_eq!(a["client"], "Tachyon Web");
    assert_eq!(
        a["ip"], "203.0.113.7",
        "no peer address in tests (this machine), a trusted proxy, so the forwarded one is used"
    );
    assert_eq!(a["method"], "direct");
    assert_eq!(a["state"], "playing");
    assert_eq!(a["kind"], "episode");
    assert!(
        a["title"]
            .as_str()
            .unwrap()
            .starts_with("The Office · S01 E01"),
        "{a}"
    );
    assert_eq!(a["durationMs"], 3_600_000);
    let b = list.iter().find(|s| s["id"] == sid2.as_str()).unwrap();
    assert_eq!(b["client"], "Chrome on Windows");
    assert_eq!(b["title"], "The Matrix");

    // progress updates position and paused state; stop removes the session
    let (s, _) = t
        .send(
            "POST",
            &format!("/sessions/{sid}/progress"),
            Some(json!({"positionMs": 90_000, "paused": true})),
            Some(&viewer),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let live = t.get("/admin/sessions").await;
    let a = live["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == sid.as_str())
        .unwrap()
        .clone();
    assert_eq!(
        (a["positionMs"].as_i64(), a["state"].as_str()),
        (Some(90_000), Some("paused"))
    );
    // left paused: after half an hour nobody is watching any more, although the player still
    // reports, and its reports leave no trace; pressing Play brings it back
    let report = |ms: i64, paused: bool| {
        let (t, path, viewer) = (&t, format!("/sessions/{sid}/progress"), &viewer);
        async move {
            let b = json!({"positionMs": ms, "paused": paused});
            t.send("POST", &path, Some(b), Some(viewer), &[]).await.0
        }
    };
    let watching = || async {
        t.get("/admin/sessions").await["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["id"] == sid.as_str())
    };
    let saved = || async {
        sqlx::query_scalar::<_, chrono::DateTime<chrono::Utc>>(
            "SELECT max(updated_at) FROM watch_state",
        )
        .fetch_one(t.cat.pool())
        .await
        .unwrap()
    };
    t.state
        .paused_longer(std::time::Duration::from_secs(20 * 60));
    assert_eq!(report(90_000, true).await, StatusCode::NO_CONTENT);
    assert!(watching().await, "20 minutes is a break");
    t.state
        .paused_longer(std::time::Duration::from_secs(11 * 60));
    let before = saved().await;
    for _ in 0..2 {
        assert_eq!(report(90_000, true).await, StatusCode::NO_CONTENT);
    }
    assert!(!watching().await);
    assert_eq!(saved().await, before);
    assert_eq!(report(90_000, false).await, StatusCode::NO_CONTENT);
    assert!(watching().await);
    let (s, _) = t
        .send(
            "POST",
            &format!("/sessions/{sid2}/stop"),
            Some(json!({"positionMs": 1_200_000})),
            Some(&viewer),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(
        t.get("/admin/sessions").await["sessions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // the pipeline can say how it delivers a session
    let state = ApiState::new(
        t.cat.clone(),
        Tokens::new(b"x".to_vec(), 1),
        Arc::new(Hooks),
    );
    state.set_session_method("nope", "transcode").await; // unknown session: ignored

    // history
    let h = t.get("/admin/activity/history").await;
    let items = h["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["title"], "The Matrix", "newest first");
    assert_eq!(items[0]["positionMs"], 1_200_000);
    assert_eq!(items[0]["client"], "Chrome on Windows");
    assert_eq!(items[1]["group"], "The Office");
    assert_eq!(items[1]["positionMs"], 90_000);
    assert_eq!(items[1]["ip"], "203.0.113.7");
    assert_eq!(
        t.get("/admin/activity/history?q=matrix").await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        t.get("/admin/activity/history?user=nobody").await["items"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        t.get("/admin/activity/history?limit=1").await["nextCursor"],
        "1"
    );
    assert!(t.get("/admin/activity/history?limit=1&cursor=1").await["nextCursor"].is_null());

    // stats
    let s = t.get("/admin/activity/stats?days=7").await;
    assert_eq!(s["perDay"].as_array().unwrap().len(), 7);
    assert_eq!(s["perDay"][6]["plays"], 2);
    assert_eq!(s["totals"]["plays"], 2);
    assert_eq!(s["totals"]["users"], 1);
    assert_eq!(s["perUser"][0]["user"], "viewer");
    assert_eq!(s["perUser"][0]["plays"], 2);
    let top: Vec<&str> = s["topTitles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["title"].as_str().unwrap())
        .collect();
    assert!(top.contains(&"The Office") && top.contains(&"The Matrix"));
    assert_eq!(s["byMethod"][0]["method"], "direct");
    assert_eq!(s["byMethod"][0]["plays"], 2);

    // the dashboard carries both
    let d = t.get("/admin/dashboard").await;
    assert_eq!(d["nowPlaying"].as_array().unwrap().len(), 1);
    assert_eq!(d["recentPlays"].as_array().unwrap().len(), 2);
    assert_eq!(d["recentAdditions"].as_array().unwrap().len(), 2);
    assert_eq!(d["totals"]["files"], 2);
    assert_eq!(d["libraries"][0]["name"], "Shows");
    assert!(d["system"]["cpus"].as_u64().unwrap() >= 1);
    assert!(d["server"]["uptimeSecs"].is_u64());
    // deleting the user keeps the history
    let vid = t.get("/admin/users").await["users"][1]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    t.call("DELETE", &format!("/admin/users/{vid}"), None).await;
    let h = t.get("/admin/activity/history").await;
    assert_eq!(h["items"].as_array().unwrap().len(), 2);
    assert_eq!(h["items"][0]["user"], "viewer");
    t.finish().await;
}

#[tokio::test]
async fn logs_filter_and_stream() {
    let mut t = t!();
    let tok = t.setup_admin().await;
    let tag = format!("logs-test-{}", std::process::id());
    let buf = LogBuffer::global();
    buf.push(
        Level::Debug,
        "tachyon::indexer",
        format!("{tag} debug line"),
    );
    buf.push(Level::Info, "tachyon::indexer", format!("{tag} info line"));
    buf.push(Level::Error, "tachyon::api", format!("{tag} error line"));

    let v = t.get(&format!("/admin/logs?q={tag}")).await;
    assert_eq!(v["lines"].as_array().unwrap().len(), 3);
    assert_eq!(v["capacity"], 5000);
    assert_eq!(v["lines"][2]["level"], "ERROR");
    assert_eq!(v["lines"][0]["target"], "tachyon::indexer");
    let v = t.get(&format!("/admin/logs?q={tag}&level=info")).await;
    assert_eq!(v["lines"].as_array().unwrap().len(), 2);
    let first = v["lines"][0]["seq"].as_u64().unwrap();
    let v = t.get(&format!("/admin/logs?q={tag}&after={first}")).await;
    assert_eq!(v["lines"].as_array().unwrap().len(), 1);
    assert_eq!(
        t.call("GET", "/admin/logs?level=loud", None).await.0,
        StatusCode::BAD_REQUEST
    );

    // SSE: authenticated with ?token=, backlog first, then new lines
    let req = Request::builder()
        .uri(format!(
            "/api/v1/admin/logs/stream?token={tok}&q={tag}&level=info&limit=10"
        ))
        .body(Body::empty())
        .unwrap();
    let res = t.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers()["content-type"]
        .to_str()
        .unwrap()
        .starts_with("text/event-stream"));
    let mut body = res.into_body();
    let mut got = String::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut pushed = false;
    while tokio::time::Instant::now() < deadline && !got.contains("live line") {
        if got.contains("error line") && !pushed {
            buf.push(Level::Warn, "tachyon::probe", format!("{tag} live line"));
            pushed = true;
        }
        if let Ok(Some(Ok(frame))) =
            tokio::time::timeout(std::time::Duration::from_millis(500), body.frame()).await
        {
            if let Ok(d) = frame.into_data() {
                got.push_str(&String::from_utf8_lossy(&d));
            }
        }
    }
    assert!(
        got.contains("info line") && got.contains("error line"),
        "backlog: {got}"
    );
    assert!(
        !got.contains("debug line"),
        "the level filter applies to the stream: {got}"
    );
    assert!(got.contains("live line"), "live: {got}");
    assert!(got.contains("event: log"));
    t.finish().await;
}

/// A stand-in Seerr: checks the key, answers search, details, request create/status/delete.
async fn fake_seerr(
    headers: axum::http::HeaderMap,
    method: axum::http::Method,
    uri: axum::http::Uri,
    body: String,
) -> (StatusCode, axum::Json<Value>) {
    if headers.get("x-api-key").and_then(|v| v.to_str().ok()) != Some("sk") {
        return (
            StatusCode::UNAUTHORIZED,
            axum::Json(json!({"message": "bad key"})),
        );
    }
    let path = uri.path().trim_start_matches("/api/v1");
    let v = match (method.as_str(), path) {
        ("GET", "/status") => json!({"version": "2.7.0"}),
        ("GET", "/settings/main") => json!({}),
        ("GET", "/search") => {
            assert!(uri.query().unwrap_or("").contains("query=matrix"), "{uri}");
            json!({"page": 1, "totalPages": 1, "results": [
                {"id": 603, "mediaType": "movie", "title": "The Matrix", "releaseDate": "1999-03-30", "posterPath": "/m.jpg", "mediaInfo": {"status": 5}},
                {"id": 604, "mediaType": "movie", "title": "The Matrix Reloaded", "releaseDate": "2003-05-15"},
                {"id": 1, "mediaType": "person", "name": "Keanu"}
            ]})
        }
        ("GET", "/movie/604") => {
            json!({"id": 604, "title": "The Matrix Reloaded", "releaseDate": "2003-05-15", "posterPath": "/r.jpg"})
        }
        ("POST", "/request") => {
            let b: Value = serde_json::from_str(&body).unwrap();
            assert_eq!(
                (b["mediaType"].as_str(), b["mediaId"].as_i64()),
                (Some("movie"), Some(604))
            );
            json!({"id": 77, "status": 1})
        }
        ("GET", "/request/77") => json!({"id": 77, "status": 2, "media": {"status": 3}}),
        ("DELETE", "/request/77") => json!({}),
        _ => {
            return (
                StatusCode::NOT_FOUND,
                axum::Json(json!({"message": "nope"})),
            )
        }
    };
    (StatusCode::OK, axum::Json(v))
}

#[tokio::test]
async fn requests_through_seerr() {
    let mut t = t!();
    t.setup_admin().await;
    let (_, _, _, movie) = t.seed().await;
    sqlx::query("UPDATE titles SET tmdb_id = 603 WHERE id = $1")
        .bind(movie.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(l, Router::new().fallback(fake_seerr))
            .await
            .unwrap()
    });

    // Off until configured.
    assert_eq!(
        t.get("/requests/status").await,
        json!({"enabled": false, "canRequest": false, "music": false, "books": false})
    );
    assert_eq!(
        t.call("GET", "/requests/search?q=matrix", None).await.0,
        StatusCode::NOT_FOUND
    );

    // The key is write-only, and the test endpoint reports a bad one.
    let (s, v) = t
        .call(
            "PUT",
            "/admin/requests/config",
            Some(json!({"enabled": true, "url": format!("{url}/"), "apiKey": "wrong"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (
            v["enabled"].clone(),
            v["mode"].clone(),
            v["url"].clone(),
            v["hasKey"].clone()
        ),
        (json!(true), json!("seerr"), json!(url), json!(true))
    );
    assert_eq!(
        t.post_ok("/admin/requests/test", json!({})).await["ok"],
        false
    );
    assert_eq!(
        t.post_ok("/admin/requests/test", json!({"apiKey": "sk"}))
            .await["ok"],
        true
    );
    t.call(
        "PUT",
        "/admin/requests/config",
        Some(json!({"apiKey": "sk"})),
    )
    .await;
    assert!(!t
        .get("/admin/requests/config")
        .await
        .to_string()
        .contains("sk\""));

    // Search marks what the library already has.
    let r = t.get("/requests/search?q=matrix").await;
    let items = r["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "people are dropped");
    assert_eq!(
        (items[0]["status"].as_str(), items[0]["titleId"].as_str()),
        (Some("available"), Some(movie.0.to_string().as_str()))
    );
    assert!(items[1]["titleId"].is_null());

    // Request, list (status refreshed from Seerr), cancel.
    let created = t
        .post_ok("/requests", json!({"mediaType": "movie", "tmdbId": 604}))
        .await;
    assert_eq!(created["title"], "The Matrix Reloaded");
    let mine = t.get("/requests").await;
    assert_eq!(mine["items"][0]["status"], "approved");
    assert_eq!(
        mine["items"][0]["poster"],
        "https://image.tmdb.org/t/p/w342/r.jpg"
    );
    assert_eq!(
        t.get("/requests?scope=all").await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (s, _) = t
        .call(
            "POST",
            "/requests",
            Some(json!({"mediaType": "music", "tmdbId": 1})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // A limited profile can't request.
    sqlx::query("UPDATE profiles SET max_rating = 'PG'")
        .execute(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(t.get("/requests/status").await["canRequest"], false);
    assert_eq!(
        t.call(
            "POST",
            "/requests",
            Some(json!({"mediaType": "movie", "tmdbId": 604}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    sqlx::query("UPDATE profiles SET max_rating = NULL")
        .execute(t.cat.pool())
        .await
        .unwrap();

    let id = mine["items"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(
        t.call("DELETE", &format!("/requests/{id}"), None).await.0,
        StatusCode::NO_CONTENT
    );
    assert!(t.get("/requests").await["items"]
        .as_array()
        .unwrap()
        .is_empty());
    t.finish().await;
}

#[tokio::test]
async fn the_diagnostics_account_can_look_but_not_change_anything() {
    let mut t = t!();
    t.setup_admin().await;
    t.seed().await;
    let u = t
        .post_ok(
            "/admin/users",
            json!({"name": "helper", "password": "quiet harbour 7"}),
        )
        .await;
    let id = u["id"].as_str().unwrap().to_owned();
    // an admin can't be the look-only account too
    let (s, _) = t
        .call(
            "PATCH",
            &format!("/admin/users/{id}"),
            Some(json!({"admin": true, "diagnostics": true})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) = t
        .call(
            "PATCH",
            &format!("/admin/users/{id}"),
            Some(json!({"diagnostics": true})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["diagnostics"], true);
    let helper = t.login("helper", "quiet harbour 7").await;

    // the health pages
    for path in [
        "/admin/dashboard",
        "/admin/sessions",
        "/admin/activity/history",
        "/admin/tasks",
        "/admin/about",
    ] {
        let (s, v) = t.send("GET", path, None, Some(&helper), &[]).await;
        assert_eq!(s, StatusCode::OK, "{path}: {v}");
    }
    // logs, with keys taken out
    let tag = format!("diag-test-{}", std::process::id());
    LogBuffer::global().push(
        Level::Warn,
        "tachyon::api",
        format!("{tag} GET /x?token=sekrit failed"),
    );
    let (s, v) = t
        .send(
            "GET",
            &format!("/admin/logs?q={tag}"),
            None,
            Some(&helper),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let line = v["lines"][0]["message"].as_str().unwrap();
    assert!(
        line.contains("token=[hidden]") && !line.contains("sekrit"),
        "{line}"
    );

    // nothing else of the admin's
    for path in ["/admin/settings", "/admin/users", "/admin/sources"] {
        let (s, _) = t.send("GET", path, None, Some(&helper), &[]).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}");
    }
    // and no changes anywhere, even its own
    let (s, v) = t
        .send(
            "POST",
            "/admin/users",
            Some(json!({"name": "x", "password": "password1"})),
            Some(&helper),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    let (s, _) = t
        .send(
            "POST",
            "/titles/1/watched",
            Some(json!({})),
            Some(&helper),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    // it may try playing something (refused for being look-only would be 403; anything else is
    // the play itself answering)
    let (s, v) = t
        .send(
            "POST",
            "/titles/1/play",
            Some(json!({})),
            Some(&helper),
            &[],
        )
        .await;
    assert_ne!(s, StatusCode::FORBIDDEN, "{v}");
    // and read everyone's issue reports
    let (s, v) = t
        .send("GET", "/issues?scope=all", None, Some(&helper), &[])
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // but it can browse like anyone
    let (s, _) = t.send("GET", "/titles", None, Some(&helper), &[]).await;
    assert_ne!(s, StatusCode::FORBIDDEN);
    t.finish().await;
}

#[tokio::test]
async fn discord_linking_by_code() {
    let mut t = t!();
    t.setup_admin().await;
    t.seed().await;
    t.post_ok(
        "/admin/users",
        json!({"name": "viewer", "password": "green kettle 31"}),
    )
    .await;
    let viewer = t.login("viewer", "green kettle 31").await;
    let h = t
        .post_ok(
            "/admin/users",
            json!({"name": "helper", "password": "quiet harbour 7"}),
        )
        .await;
    let hid = h["id"].as_str().unwrap().to_owned();
    t.call(
        "PATCH",
        &format!("/admin/users/{hid}"),
        Some(json!({"diagnostics": true})),
    )
    .await;
    let helper = t.login("helper", "quiet harbour 7").await;

    // not linked yet; a code to send
    let (s, v) = t.send("GET", "/me/discord", None, Some(&viewer), &[]).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["linked"], false);
    assert!(v["hint"].as_str().is_some_and(|h| !h.is_empty()));
    let (_, c) = t
        .send(
            "POST",
            "/me/discord/code",
            Some(json!({})),
            Some(&viewer),
            &[],
        )
        .await;
    let code = c["code"].as_str().unwrap().to_owned();
    assert_eq!(code.len(), 6);

    // only the helper can redeem it, and only a real Discord id
    let (s, _) = t
        .send(
            "POST",
            "/discord/link",
            Some(json!({"code": code, "discordId": "990"})),
            Some(&viewer),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = t
        .send(
            "POST",
            "/discord/link",
            Some(json!({"code": code, "discordId": "not-an-id"})),
            Some(&helper),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) = t
        .send(
            "POST",
            "/discord/link",
            Some(json!({"code": code.to_lowercase(), "discordId": "400481644198363156"})),
            Some(&helper),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["user"], "viewer");
    // a code works once
    let (s, _) = t
        .send(
            "POST",
            "/discord/link",
            Some(json!({"code": code, "discordId": "400481644198363156"})),
            Some(&helper),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // the helper looks them up by Discord id; the person sees it linked and can unlink
    let (s, v) = t
        .send(
            "GET",
            "/discord/accounts/400481644198363156",
            None,
            Some(&helper),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["user"], "viewer");
    assert!(v["recentPlays"].is_array() && v["issues"].is_array() && v["profiles"].is_array());
    // each profile carries its watch-history imports, so a helper can answer "did my import work"
    assert_eq!(v["profiles"][0]["historyImports"]["running"], false, "{v}");
    assert!(
        v["profiles"][0]["historyImports"]["sources"].is_array(),
        "{v}"
    );
    let (s, _) = t
        .send(
            "GET",
            "/discord/accounts/400481644198363156",
            None,
            Some(&viewer),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (_, v) = t.send("GET", "/me/discord", None, Some(&viewer), &[]).await;
    assert_eq!(v["linked"], true);
    let (s, _) = t
        .send("DELETE", "/me/discord", None, Some(&viewer), &[])
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = t
        .send(
            "GET",
            "/discord/accounts/400481644198363156",
            None,
            Some(&helper),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    t.finish().await;
}

#[tokio::test]
async fn apps_report_crashes_to_the_log() {
    let mut t = t!();
    t.setup_admin().await;
    t.seed().await;
    t.post_ok(
        "/admin/users",
        json!({"name": "viewer", "password": "green kettle 31"}),
    )
    .await;
    let viewer = t.login("viewer", "green kettle 31").await;
    let crash = json!({
        "app": "xbox", "version": "1.0.0.0", "device": "Windows.Xbox", "screen": "player",
        "error": "NullReferenceException: Object reference not set to an instance of an object.",
        "details": "   at Tachyon.XboxNative.Player.PlayerPage.OnOpened()",
    });
    let (s, v) = t
        .send(
            "POST",
            "/clients/crashes",
            Some(crash.clone()),
            Some(&viewer),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    // signed in only, and it has to say what went wrong
    let (s, _) = t
        .send("POST", "/clients/crashes", Some(crash), None, &[])
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = t
        .send(
            "POST",
            "/clients/crashes",
            Some(json!({"app": "xbox", "error": "  "})),
            Some(&viewer),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    t.finish().await;
}

// ---- automation feed ----------------------------------------------------------------------

async fn next_event(
    rx: &mut tokio::sync::broadcast::Receiver<Arc<tachyon_api::automation::AutoEvent>>,
) -> Arc<tachyon_api::automation::AutoEvent> {
    tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
        .await
        .expect("an event within 5 s")
        .expect("the bus is open")
}

#[tokio::test]
async fn automation_tokens_only_open_the_automation_routes() {
    let mut t = t!();
    let admin = t.setup_admin().await;
    let (_, _, show, movie) = t.seed().await;
    t.post_ok(
        "/admin/users",
        json!({"name": "viewer", "password": "pw reweiv 2026"}),
    )
    .await;
    let viewer = t.login("viewer", "pw reweiv 2026").await;

    // nothing to see, and no token yet
    assert_eq!(t.get("/admin/automation/tokens").await["tokens"], json!([]));
    let (s, _) = t.call("GET", "/automation/now-playing", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // a viewer can't make one; the name is needed
    let (s, _) = t
        .send(
            "POST",
            "/admin/automation/tokens",
            Some(json!({"name": "x"})),
            Some(&viewer),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = t
        .call(
            "POST",
            "/admin/automation/tokens",
            Some(json!({"name": " "})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // made once, shown once, stored hashed
    let made = t
        .post_ok(
            "/admin/automation/tokens",
            json!({"name": "Home Assistant"}),
        )
        .await;
    let tok = made["token"].as_str().unwrap().to_owned();
    assert!(tok.starts_with("tat_"));
    let id = made["id"].as_str().unwrap().to_owned();
    let listed = t.get("/admin/automation/tokens").await;
    assert_eq!(listed["tokens"][0]["name"], "Home Assistant");
    assert_eq!(listed["tokens"][0]["lastUsedAt"], Value::Null);
    assert!(
        !listed.to_string().contains(&tok),
        "the list never shows it"
    );
    let stored: Vec<u8> = sqlx::query_scalar("SELECT token_hash FROM automation_tokens")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(stored.len(), 32);
    assert!(!tok
        .as_bytes()
        .windows(8)
        .any(|w| stored.windows(8).any(|x| x == w)));

    // idle first
    let (s, v) = t
        .send("GET", "/automation/now-playing", None, Some(&tok), &[])
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (v["playing"].clone(), v["count"].clone(), v["state"].clone()),
        (json!(false), json!(0), json!("idle"))
    );
    assert!(t.get("/admin/automation/tokens").await["tokens"][0]["lastUsedAt"].is_string());

    // something playing, with rows to find: an episode and a film
    let hdr = [("x-tachyon-client", "Tachyon Apple TV")];
    let (s, play) = t
        .send(
            "POST",
            &format!("/titles/{}/play", show.0),
            Some(json!({})),
            Some(&viewer),
            &hdr,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{play}");
    let sid = play["id"].as_str().unwrap().to_owned();
    let (s, _) = t
        .send(
            "POST",
            &format!("/titles/{}/play", movie.0),
            Some(json!({})),
            Some(&viewer),
            &[("x-tachyon-client", "Tachyon Web")],
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    t.send(
        "POST",
        &format!("/sessions/{sid}/progress"),
        Some(json!({"positionMs": 90_000, "paused": true})),
        Some(&viewer),
        &[],
    )
    .await;
    let (_, v) = t
        .send("GET", "/automation/now-playing", None, Some(&tok), &[])
        .await;
    assert_eq!(
        (v["playing"].clone(), v["count"].clone()),
        (json!(true), json!(2))
    );
    let list = v["sessions"].as_array().unwrap();
    let ep = list.iter().find(|x| x["id"] == sid.as_str()).unwrap();
    assert_eq!(ep["state"], "paused");
    assert_eq!(ep["kind"], "episode");
    assert_eq!(ep["show"], "The Office");
    assert_eq!(ep["season"], 1);
    assert_eq!(ep["episode"], 1);
    assert_eq!(ep["user"], "viewer");
    assert_eq!(ep["client"], "Tachyon Apple TV");
    assert_eq!(ep["positionMs"], 90_000);
    assert_eq!(ep["durationMs"], 3_600_000);
    assert!(ep["startedAt"].is_string());
    let film = list.iter().find(|x| x["kind"] == "movie").unwrap();
    assert_eq!(film["title"], "The Matrix");
    assert_eq!(film["show"], Value::Null);
    assert_eq!(film["state"], "playing");
    // no addresses or failover internals
    let text = v.to_string();
    for leak in ["\"ip\"", "failover", "sourceLabel", "bitrate", "userId"] {
        assert!(!text.contains(leak), "{leak} in {text}");
    }

    // the token opens nothing else: reads, writes, admin routes, sign-in routes
    for (m, path) in [
        ("GET", "/auth/me".to_string()),
        ("GET", "/home".to_string()),
        ("GET", "/libraries".to_string()),
        ("GET", format!("/titles/{}", movie.0)),
        ("GET", "/admin/sessions".to_string()),
        ("GET", "/admin/dashboard".to_string()),
        ("GET", "/admin/automation/tokens".to_string()),
        ("GET", "/admin/users".to_string()),
        ("POST", format!("/titles/{}/play", movie.0)),
        ("POST", format!("/sessions/{sid}/stop")),
        ("POST", format!("/sessions/{sid}/progress")),
        ("POST", "/admin/automation/tokens".to_string()),
        ("POST", "/admin/users".to_string()),
        ("DELETE", format!("/admin/automation/tokens/{id}")),
    ] {
        let (s, _) = t
            .send(m, &path, Some(json!({"name": "x"})), Some(&tok), &[])
            .await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{m} {path}");
        // not even in the address
        let (s, _) = t
            .send(m, &format!("{path}?token={tok}"), None, None, &[])
            .await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{m} {path}?token=");
    }
    // and the automation routes refuse everything else: no token, a sign-in token, a made-up one
    for bad in [
        None,
        Some(admin.as_str()),
        Some(viewer.as_str()),
        Some("tat_nope"),
    ] {
        let (s, _) = t
            .send("GET", "/automation/now-playing", None, bad, &[])
            .await;
        assert_eq!(s, StatusCode::UNAUTHORIZED, "{bad:?}");
    }
    let (s, _) = t
        .send(
            "GET",
            &format!("/automation/now-playing?token={tok}"),
            None,
            None,
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "the header only");
    let (s, _) = t
        .send("POST", "/automation/now-playing", None, Some(&tok), &[])
        .await;
    assert!(
        s == StatusCode::METHOD_NOT_ALLOWED || s == StatusCode::UNAUTHORIZED,
        "{s}"
    );

    // revoked: refused at once
    let (s, _) = t
        .call("DELETE", &format!("/admin/automation/tokens/{id}"), None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = t
        .send("GET", "/automation/now-playing", None, Some(&tok), &[])
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = t
        .call("DELETE", &format!("/admin/automation/tokens/{id}"), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    t.finish().await;
}

#[tokio::test]
async fn automation_events_follow_a_session_from_start_to_stop() {
    let mut t = t!();
    t.setup_admin().await;
    let (_, _, _, movie) = t.seed().await;
    t.post_ok(
        "/admin/users",
        json!({"name": "viewer", "password": "pw reweiv 2026"}),
    )
    .await;
    let viewer = t.login("viewer", "pw reweiv 2026").await;
    let mut rx = t.state.automation_subscribe();
    let progress = |pos: i64, paused: bool| json!({"positionMs": pos, "paused": paused});

    let (_, play) = t
        .send(
            "POST",
            &format!("/titles/{}/play", movie.0),
            Some(json!({})),
            Some(&viewer),
            &[("x-tachyon-client", "Tachyon Web")],
        )
        .await;
    let sid = play["id"].as_str().unwrap().to_owned();
    let e = next_event(&mut rx).await;
    assert_eq!(e.kind, "play.start");
    assert_eq!(e.session["title"], "The Matrix");
    assert_eq!(e.session["state"], "playing");
    assert_eq!(e.json()["event"], "play.start");

    let send = |body: Value, what: &'static str| {
        let (t, sid, viewer) = (&t, sid.clone(), viewer.clone());
        async move {
            let (s, _) = t
                .send(
                    "POST",
                    &format!("/sessions/{sid}/{what}"),
                    Some(body),
                    Some(&viewer),
                    &[],
                )
                .await;
            assert_eq!(s, StatusCode::NO_CONTENT);
        }
    };
    // a first progress report is due at once; the next one inside 15 s is not sent
    send(progress(20_000, false), "progress").await;
    assert_eq!(next_event(&mut rx).await.kind, "play.progress");
    send(progress(25_000, false), "progress").await;
    send(progress(26_000, true), "progress").await;
    let e = next_event(&mut rx).await;
    assert_eq!(e.kind, "play.pause", "the throttled progress was skipped");
    assert_eq!(e.session["state"], "paused");
    assert_eq!(e.session["positionMs"], 26_000);
    send(progress(26_000, false), "progress").await;
    assert_eq!(next_event(&mut rx).await.kind, "play.resume");

    // the app says stop: told at once, not after the timeout
    send(progress(30_000, false), "stop").await;
    let e = next_event(&mut rx).await;
    assert_eq!(e.kind, "play.stop");
    assert_eq!(e.session["state"], "stopped");
    assert_eq!(e.session["reason"], "stopped");
    assert_eq!(e.session["positionMs"], 30_000);
    assert_eq!(t.state.automation_sessions().len(), 0);
    assert_eq!(t.state.expire_sessions(std::time::Duration::ZERO).await, 0);

    // a session that goes quiet ends once, by timeout, and a late report brings it back
    let (_, play) = t
        .send(
            "POST",
            &format!("/titles/{}/play", movie.0),
            Some(json!({})),
            Some(&viewer),
            &[("x-tachyon-client", "Tachyon Web")],
        )
        .await;
    let sid2 = play["id"].as_str().unwrap().to_owned();
    assert_eq!(next_event(&mut rx).await.kind, "play.start");
    assert_eq!(t.state.expire_sessions(std::time::Duration::ZERO).await, 1);
    assert_eq!(
        t.state.expire_sessions(std::time::Duration::ZERO).await,
        0,
        "once"
    );
    let e = next_event(&mut rx).await;
    assert_eq!(
        (e.kind, e.session["reason"].clone()),
        ("play.stop", json!("timeout"))
    );
    assert_eq!(e.session["id"], sid2.as_str());
    assert_eq!(t.state.automation_sessions().len(), 0);
    let (s, _) = t
        .send(
            "POST",
            &format!("/sessions/{sid2}/progress"),
            Some(progress(40_000, false)),
            Some(&viewer),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(next_event(&mut rx).await.kind, "play.resume");
    assert_eq!(t.state.automation_sessions().len(), 1);
    t.finish().await;
}

#[tokio::test]
async fn automation_event_stream_opens_with_a_snapshot_and_ends_when_revoked() {
    let mut t = t!();
    t.setup_admin().await;
    let made = t
        .post_ok("/admin/automation/tokens", json!({"name": "HA"}))
        .await;
    let tok = made["token"].as_str().unwrap().to_owned();
    // refused without a token
    let (s, _) = t.send("GET", "/automation/events", None, None, &[]).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    let req = Request::builder()
        .uri("/api/v1/automation/events")
        .header("authorization", format!("Bearer {tok}"))
        .body(Body::empty())
        .unwrap();
    let res = t.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers()["content-type"].to_str().unwrap(),
        "text/event-stream"
    );
    let mut body = res.into_body();
    let frame = tokio::time::timeout(std::time::Duration::from_secs(5), body.frame())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let text = String::from_utf8(frame.into_data().unwrap().to_vec()).unwrap();
    assert!(text.contains("event: snapshot"), "{text}");
    assert!(text.contains("\"playing\":false"), "{text}");
    t.finish().await;
}

#[tokio::test]
async fn an_admin_stops_streams_and_the_viewer_is_told() {
    let mut t = t!();
    t.setup_admin().await;
    let (_, _, show, movie) = t.seed().await;
    let u = t
        .post_ok(
            "/admin/users",
            json!({"name": "viewer", "password": "pw reweiv 2026"}),
        )
        .await;
    let viewer = t.login("viewer", "pw reweiv 2026").await;
    let hdr = [("x-tachyon-client", "Tachyon Web")];
    let play = |title: i64| {
        let t = &t;
        let viewer = viewer.clone();
        async move {
            let (s, v) = t
                .send(
                    "POST",
                    &format!("/titles/{title}/play"),
                    Some(json!({})),
                    Some(&viewer),
                    &hdr,
                )
                .await;
            assert_eq!(s, StatusCode::OK, "{v}");
            v["id"].as_str().unwrap().to_owned()
        }
    };
    let (a, b) = (play(show.0).await, play(movie.0).await);
    let progress = |sid: String, pos: i64| {
        let t = &t;
        let viewer = viewer.clone();
        async move {
            t.send(
                "POST",
                &format!("/sessions/{sid}/progress"),
                Some(json!({"positionMs": pos, "paused": false})),
                Some(&viewer),
                &[],
            )
            .await
        }
    };
    assert_eq!(progress(a.clone(), 30_000).await.0, StatusCode::NO_CONTENT);

    // only an admin may stop: the viewer and the look-only diagnostics account are refused
    let (s, _) = t
        .send(
            "POST",
            &format!("/admin/sessions/{a}/stop"),
            Some(json!({})),
            Some(&viewer),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let d = t
        .post_ok(
            "/admin/users",
            json!({"name": "helper", "password": "quiet harbour 7"}),
        )
        .await;
    let (s, _) = t
        .call(
            "PATCH",
            &format!("/admin/users/{}", d["id"].as_str().unwrap()),
            Some(json!({"diagnostics": true})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let helper = t.login("helper", "quiet harbour 7").await;
    for path in [
        format!("/admin/sessions/{a}/stop"),
        "/admin/sessions/stop-all".to_string(),
    ] {
        let (s, v) = t
            .send("POST", &path, Some(json!({})), Some(&helper), &[])
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{path}: {v}");
    }
    assert_eq!(
        t.get("/admin/sessions").await["sessions"]
            .as_array()
            .unwrap()
            .len(),
        2,
        "nothing was stopped"
    );

    // the admin stops one stream with a message
    let (s, v) = t
        .call(
            "POST",
            &format!("/admin/sessions/{a}/stop"),
            Some(json!({"message": "  Server maintenance, back in 10 minutes "})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["stopped"], 1);
    assert_eq!(v["streams"][0]["user"], "viewer");
    let left = t.get("/admin/sessions").await;
    let ids: Vec<&str> = left["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [b.as_str()]);
    // the viewer's next progress report fails with the documented error and the admin's words
    let (s, v) = progress(a.clone(), 40_000).await;
    assert_eq!(s, StatusCode::GONE, "{v}");
    assert_eq!(v["error"]["code"], "stream_stopped");
    assert_eq!(
        v["error"]["message"],
        "Server maintenance, back in 10 minutes"
    );
    assert_eq!(v["error"]["data"]["custom"], true);
    // so does a playlist, a segment and a subtitle request on that session (no token needed)
    for path in [
        format!("/hls/{a}/master.m3u8"),
        format!("/hls/{a}/3.m4s"),
        format!("/subtitles/{a}/0.vtt"),
        format!("/livetv/hls/{a}/index.m3u8"),
        format!("/youtube/hls/{a}/index.m3u8"),
    ] {
        let (s, v) = t.send("GET", &path, None, None, &[]).await;
        assert_eq!(s, StatusCode::GONE, "{path}: {v}");
        assert_eq!(v["error"]["code"], "stream_stopped", "{path}");
    }
    // the player closing is not an error, and the other stream carries on
    let (s, _) = t
        .send(
            "POST",
            &format!("/sessions/{a}/stop"),
            Some(json!({"positionMs": 40_000})),
            Some(&viewer),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(progress(b.clone(), 5_000).await.0, StatusCode::NO_CONTENT);
    // stopping it again, or something that never ran: gone
    let (s, _) = t
        .call("POST", &format!("/admin/sessions/{a}/stop"), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = t.call("POST", "/admin/sessions/nope/stop", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // the position the viewer reached is kept in the history
    let h = t.get("/admin/activity/history").await;
    let ep = h["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["group"] == "The Office")
        .unwrap();
    assert_eq!(ep["positionMs"], 30_000);

    // playing the title again is a new stream, not the stopped one
    let a2 = play(show.0).await;
    assert_ne!(a2, a);
    assert_eq!(progress(a2.clone(), 12_000).await.0, StatusCode::NO_CONTENT);

    // "Stop all streams" for maintenance, with no message: the standard words
    let (s, v) = t
        .call("POST", "/admin/sessions/stop-all", Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["stopped"], 2);
    assert!(t.get("/admin/sessions").await["sessions"]
        .as_array()
        .unwrap()
        .is_empty());
    for sid in [&a2, &b] {
        let (s, v) = progress(sid.clone(), 50_000).await;
        assert_eq!(s, StatusCode::GONE);
        assert_eq!(v["error"]["code"], "stream_stopped");
        assert_eq!(
            v["error"]["message"],
            "This stream was stopped by the server"
        );
        assert_eq!(v["error"]["data"]["custom"], false);
    }
    let (s, v) = t.call("POST", "/admin/sessions/stop-all", None).await;
    assert_eq!((s, v["stopped"].as_i64()), (StatusCode::OK, Some(0)));

    // the activity log says who stopped what, with the message
    let log = t.get("/admin/activity/stops").await;
    let items = log["items"].as_array().unwrap();
    assert_eq!(items.len(), 3, "{log}");
    let first = items.iter().find(|i| i["message"] != "").unwrap();
    assert_eq!(first["admin"], "root");
    assert_eq!(first["user"], "viewer");
    assert_eq!(first["kind"], "episode");
    assert_eq!(first["client"], "Tachyon Web");
    assert_eq!(first["message"], "Server maintenance, back in 10 minutes");
    assert_eq!(first["all"], false);
    assert!(first["title"].as_str().unwrap().starts_with("The Office"));
    assert_eq!(items.iter().filter(|i| i["all"] == true).count(), 2);
    let movie_stop = items.iter().find(|i| i["kind"] == "movie").unwrap();
    assert_eq!(movie_stop["title"], "The Matrix");
    // the look-only account can read the log
    let (s, _) = t
        .send("GET", "/admin/activity/stops", None, Some(&helper), &[])
        .await;
    assert_eq!(s, StatusCode::OK);
    let _ = u;
    t.finish().await;
}

#[tokio::test]
async fn update_poll_settings_votes_and_links() {
    use tachyon_api::updatepoll::{Poll, Staged};
    let mut t = t!();
    t.setup_admin().await;
    let v = t
        .post_ok(
            "/admin/users",
            json!({"name": "viewer", "password": "green kettle 31"}),
        )
        .await;
    let viewer_id = v["id"].as_str().unwrap().to_owned();
    let viewer = t.login("viewer", "green kettle 31").await;
    let h = t
        .post_ok(
            "/admin/users",
            json!({"name": "helper", "password": "quiet harbour 7"}),
        )
        .await;
    let hid = h["id"].as_str().unwrap().to_owned();
    t.call(
        "PATCH",
        &format!("/admin/users/{hid}"),
        Some(json!({"diagnostics": true})),
    )
    .await;

    // settings: the token is written, never read back
    let (s, v) = t.call("GET", "/admin/update-poll", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["config"]["enabled"], true);
    assert_eq!(v["config"]["timezone"], "Australia/Sydney");
    assert_eq!(v["config"]["discord"], "none");
    assert!(v["waiting"].is_null());
    let (s, v) = t
        .call("PUT", "/admin/update-poll/config", Some(json!({"bot": {"token": "tok.en-123", "guildId": "11", "channelId": "22"}, "timezone": "Europe/London"})))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["bot"]["hasToken"], true);
    assert_eq!(v["discord"], "bot");
    let (_, again) = t.call("GET", "/admin/update-poll", None).await;
    assert!(!again.to_string().contains("tok.en-123"));
    let (s, _) = t
        .call(
            "PUT",
            "/admin/update-poll/config",
            Some(json!({"timezone": "Nowhere/City"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = t
        .send("GET", "/admin/update-poll", None, Some(&viewer), &[])
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    // nothing is waiting: nothing to install
    let (s, _) = t.call("POST", "/admin/update-poll/install-now", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // linking a Discord account to a person, from the admin
    let (s, _) = t
        .call(
            "PUT",
            &format!("/admin/users/{viewer_id}/discord"),
            Some(json!({"discordId": "400481644198363156"})),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = t
        .call(
            "PUT",
            &format!("/admin/users/{viewer_id}/discord"),
            Some(json!({"discordId": "nope"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = t
        .call(
            "PUT",
            "/admin/users/99999/discord",
            Some(json!({"discordId": "5"})),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let links = t.get("/admin/users/discord").await;
    assert_eq!(links["links"][&viewer_id], "400481644198363156");
    // the same Discord account goes to one person: moving it replaces the old link
    t.call(
        "PUT",
        &format!("/admin/users/{hid}/discord"),
        Some(json!({"discordId": "400481644198363156"})),
    )
    .await;
    let links = t.get("/admin/users/discord").await;
    assert!(links["links"].get(&viewer_id).is_none());
    assert_eq!(links["links"][&hid], "400481644198363156");
    let (s, _) = t
        .call("DELETE", &format!("/admin/users/{hid}/discord"), None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(t.get("/admin/users/discord").await["links"], json!({}));

    // the health check and the diagnostics account are not people watching
    let skip = tachyon_api::updatepoll::non_viewer_users(t.cat.pool()).await;
    assert!(skip.contains(&hid.parse::<i64>().unwrap()));
    assert!(!skip.contains(&viewer_id.parse::<i64>().unwrap()));

    // voting
    let (s, _) = t
        .send(
            "POST",
            "/update/vote",
            Some(json!({"choice": "now"})),
            Some(&viewer),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "no poll yet");
    let (_, n) = t.send("GET", "/server/notice", None, None, &[]).await;
    assert!(n["update"].is_null() && n["restartAt"].is_null());
    let now = Utc::now().timestamp();
    let poll = Poll {
        build: "bbb".into(),
        changes: vec!["Fix the thing".into()],
        staged_at: now,
        created_at: now,
        closes_at: now + 3000,
        deadline: now + 80_000,
        ..Poll::default()
    };
    sqlx::query("INSERT INTO settings (key, value) VALUES ('update_poll_state', $1)")
        .bind(serde_json::to_value(&poll).unwrap())
        .execute(t.cat.pool())
        .await
        .unwrap();
    let _ = Staged::default();
    let (s, v) = t
        .send(
            "POST",
            "/update/vote",
            Some(json!({"choice": "1h"})),
            Some(&viewer),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["myVote"], "1h");
    assert_eq!(v["update"]["state"], "voting");
    assert_eq!(v["update"]["choices"][1]["votes"], 1);
    assert_eq!(v["update"]["summary"][0], "Fix the thing");
    let (s, _) = t
        .send(
            "POST",
            "/update/vote",
            Some(json!({"choice": "never"})),
            Some(&viewer),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = t
        .send(
            "POST",
            "/update/vote",
            Some(json!({"choice": "now"})),
            None,
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // changing the vote
    t.send(
        "POST",
        "/update/vote",
        Some(json!({"choice": "tomorrow"})),
        Some(&viewer),
        &[],
    )
    .await;
    let (_, v) = t
        .send("GET", "/update/poll", None, Some(&viewer), &[])
        .await;
    assert_eq!(v["myVote"], "tomorrow");
    assert_eq!(v["update"]["choices"][4]["votes"], 1);
    assert_eq!(v["update"]["choices"][1]["votes"], 0);
    // the public notice carries the same vote for the banner
    let (_, n) = t.send("GET", "/server/notice", None, None, &[]).await;
    assert_eq!(n["update"]["state"], "voting");
    // the admin sees it too
    let (_, a) = t.call("GET", "/admin/update-poll", None).await;
    assert_eq!(a["poll"]["open"], true);
    assert_eq!(a["poll"]["votes"], 1);
    // once the hour is up, voting is refused
    sqlx::query("UPDATE settings SET value = jsonb_set(value, '{closesAt}', to_jsonb($1::bigint)) WHERE key = 'update_poll_state'")
        .bind(now - 5)
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (s, _) = t
        .send(
            "POST",
            "/update/vote",
            Some(json!({"choice": "now"})),
            Some(&viewer),
            &[],
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    // the machine-only "is anyone watching" answers nobody else (the test client has no address)
    let (s, _) = t.send("GET", "/update/watching", None, None, &[]).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    t.finish().await;
}

/// Pressing Play again on the same device (an app's retry or restart) replaces the old session:
/// it leaves Now Playing and its history row ends when the new one starts.
#[tokio::test]
async fn a_replaced_session_is_ended_in_the_history() {
    let mut t = t!();
    t.setup_admin().await;
    let (_, _, show, _) = t.seed().await;
    t.post_ok(
        "/admin/users",
        json!({"name": "viewer", "password": "pw reweiv 2026"}),
    )
    .await;
    let viewer = t.login("viewer", "pw reweiv 2026").await;
    let hdr = [
        ("x-tachyon-client", "Tachyon Web"),
        ("x-forwarded-for", "203.0.113.7"),
    ];
    let mut ids = vec![];
    for _ in 0..2 {
        let (s, play) = t
            .send(
                "POST",
                &format!("/titles/{}/play", show.0),
                Some(json!({})),
                Some(&viewer),
                &hdr,
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{play}");
        ids.push(play["id"].as_str().unwrap().to_owned());
    }
    let live = t.get("/admin/sessions").await;
    let list = live["sessions"].as_array().unwrap();
    assert_eq!(list.len(), 1, "{live}");
    assert_eq!(list[0]["id"], ids[1].as_str());
    let closed: bool = sqlx::query_scalar(
        "SELECT a.ended_at >= b.started_at FROM play_history a, play_history b \
         WHERE a.session_id = $1 AND b.session_id = $2",
    )
    .bind(&ids[0])
    .bind(&ids[1])
    .fetch_one(t.cat.pool())
    .await
    .unwrap();
    assert!(closed, "the replaced play ends when the new one starts");
}
