//! Friends' Plex servers through the API: the account link, picking libraries, importing, the
//! version list, playing from a friend with the stream limit, against a mock plex.tv and friend
//! server and a real Postgres (`TACHYON_TEST_DATABASE_URL`; skipped when unset).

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
use tachyon_plexfriends::testkit::*;
use tachyon_plexfriends::PlexFriends;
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
    async fn new(mock: &MockPlex) -> Option<Self> {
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
            "tachyon_friends_api_{}_{}",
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
        let friends = PlexFriends::new(cat.pool().clone(), Some(mock.tv_bases()))
            .await
            .unwrap();
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks),
        )
        .with_plex_friends(friends);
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

    async fn call_as(
        &self,
        token: &str,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if !token.is_empty() {
            req = req.header("authorization", format!("Bearer {token}"));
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
        self.call_as(&self.token, method, path, body).await
    }
}

fn lib() -> MockLibrary {
    MockLibrary {
        movies: vec![
            movie(1, "Heat", 1995, 949),
            movie(2, "Only Theirs", 2001, 2002),
        ],
        ..Default::default()
    }
}

async fn setup(t: &T) {
    let (st, v) = t
        .call(
            "PUT",
            "/admin/plex/token",
            Some(json!({"token": ACCOUNT_TOKEN})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["username"], "joe");
    let (st, _) = t
        .call(
            "PUT",
            &format!("/admin/plex/servers/{MACHINE}"),
            Some(json!({"enabled": true})),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = t
        .call(
            "PUT",
            &format!("/admin/plex/servers/{MACHINE}/libraries/1"),
            Some(json!({"enabled": true})),
        )
        .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (_, w) = t
        .call(
            "POST",
            &format!("/admin/plex/servers/{MACHINE}/import"),
            None,
        )
        .await;
    assert_eq!(w["started"], true);
    for _ in 0..100 {
        let (_, o) = t.call("GET", "/admin/plex", None).await;
        if o["servers"][0]["itemsImported"] == 2 {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("import did not finish");
}

#[tokio::test]
async fn a_nul_in_a_server_id_is_a_400_not_a_500() {
    let mock = MockPlex::spawn(lib()).await;
    let Some(t) = T::new(&mock).await else { return };
    setup(&t).await;
    for (m, path) in [
        ("POST", "/admin/plex/servers/%00/import"),
        ("POST", "/admin/plex/servers/%00/libraries"),
        ("PUT", "/admin/plex/servers/%00"),
        ("PUT", "/admin/plex/servers/x/libraries/%00"),
    ] {
        let (st, _) = t.call(m, path, Some(json!({"enabled": true}))).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{m} {path}");
    }
    t.finish().await;
}

#[tokio::test]
async fn the_admin_sees_servers_and_never_a_token() {
    let mock = MockPlex::spawn(lib()).await;
    let Some(t) = T::new(&mock).await else { return };
    let (st, o) = t.call("GET", "/admin/plex", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(o["linked"], false);
    let (st, p) = t.call("POST", "/admin/plex/pin", None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(p["authUrl"].as_str().unwrap().contains("code=ABCD"));
    let (_, s) = t
        .call("GET", &format!("/admin/plex/pin/{}", p["id"]), None)
        .await;
    assert_eq!(s["state"], "pending");
    mock.approve_pin();
    let (_, s) = t
        .call("GET", &format!("/admin/plex/pin/{}", p["id"]), None)
        .await;
    assert_eq!(s["state"], "linked");
    let (_, o) = t.call("GET", "/admin/plex", None).await;
    assert_eq!(o["servers"].as_array().unwrap().len(), 2);
    assert_eq!(o["options"]["maxStreams"], 2);
    let text = o.to_string();
    assert!(
        !text.contains(ACCOUNT_TOKEN)
            && !text.contains(SERVER_TOKEN)
            && !text.contains("127.0.0.1")
    );
    // your own server cannot be enabled as a friend's; a bad token is refused
    let (st, _) = t
        .call(
            "PUT",
            "/admin/plex/servers/machine-mine",
            Some(json!({"enabled": true})),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = t
        .call("PUT", "/admin/plex/token", Some(json!({"token": "bad"})))
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = t
        .call("PUT", "/admin/plex/options", Some(json!({"maxStreams": 0})))
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = t
        .call(
            "PUT",
            "/admin/plex/options",
            Some(json!({"maxStreams": 1, "friendTitles": "mixed"})),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = t.call("DELETE", "/admin/plex/account", None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    t.finish().await;
}

#[tokio::test]
async fn friend_versions_are_more_ways_to_watch_and_play_within_the_stream_limit() {
    let mock = MockPlex::spawn(lib()).await;
    let Some(t) = T::new(&mock).await else { return };
    let c = &t.cat;
    let disk = c
        .upsert_source("disk", SourceKind::Local, &json!({"root": "/tmp/x"}))
        .await
        .unwrap();
    let movies = c
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let heat = c
        .upsert_movie(&NewTitle {
            library_id: Some(movies),
            year: Some(1995),
            tmdb_id: Some(949),
            ..NewTitle::new("Heat")
        })
        .await
        .unwrap();
    let f = c
        .upsert_file(
            disk,
            "Heat.mkv",
            4_000_000_000,
            None,
            None,
            &json!({"resolution": 1080}),
        )
        .await
        .unwrap();
    c.attach_file_to_title(f, heat).await.unwrap();
    setup(&t).await;

    // yours is the version; the friend's is another way to watch, with its server's name
    let (_, d) = t.call("GET", &format!("/titles/{}", heat.0), None).await;
    assert_eq!(d["versions"].as_array().unwrap().len(), 1);
    let more = d["moreVersions"].as_array().unwrap();
    assert_eq!(more.len(), 1, "{d}");
    assert_eq!(more[0]["friendServer"], "Sam's Plex");
    let fid = more[0]["fileId"].as_str().unwrap().to_owned();
    // default play is yours
    let (st, p) = t
        .call("POST", &format!("/titles/{}/play", heat.0), None)
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(p["fileId"], f.0.to_string());
    // a friend-only title is in "From friends" and plays from the friend
    let theirs: i64 = sqlx::query_scalar("SELECT id FROM titles WHERE name = 'Only Theirs'")
        .fetch_one(c.pool())
        .await
        .unwrap();
    let (_, libs) = t.call("GET", "/libraries", None).await;
    assert!(libs
        .as_array()
        .unwrap()
        .iter()
        .any(|l| l["name"] == "From friends"));
    let (st, p) = t
        .call("POST", &format!("/titles/{theirs}/play"), None)
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["sourceLabel"], "Playing from Sam's Plex");
    assert!(
        p["url"].as_str().unwrap().starts_with("/stream/plex-"),
        "{p}"
    );
    assert!(!p.to_string().contains(SERVER_TOKEN));
    let sid = p["id"].as_str().unwrap().to_owned();
    // limit 2: Heat's friend copy takes the second slot, a third stream is refused with a clear message
    let (st, _) = t
        .call(
            "POST",
            &format!("/titles/{}/play", heat.0),
            Some(json!({"fileId": fid})),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let (st, e) = t
        .call("POST", &format!("/titles/{theirs}/play"), None)
        .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE, "{e}");
    assert!(e.to_string().contains("Sam's Plex is already streaming"));
    // stopping gives the slot back
    let (st, _) = t
        .call(
            "POST",
            &format!("/sessions/{sid}/stop"),
            Some(json!({"positionMs": 1000})),
        )
        .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, _) = t
        .call("POST", &format!("/titles/{theirs}/play"), None)
        .await;
    assert_eq!(st, StatusCode::OK);
    // the friend goes offline: a clear message, and Heat falls back to yours
    mock.set_online(false);
    let (st, e) = t
        .call("POST", &format!("/titles/{theirs}/play"), None)
        .await;
    assert!(st.is_server_error(), "{e}");
    assert!(e.to_string().contains("not answering") || e.to_string().contains("already streaming"));
    let (st, p) = t
        .call("POST", &format!("/titles/{}/play", heat.0), None)
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(p["fileId"], f.0.to_string());
    t.finish().await;
}
