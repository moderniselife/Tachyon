//! Plex watch history sync on the v1 routes (against a mock plex.tv and Plex server), against a
//! real Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a note when unset or unreachable).

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, Uri};
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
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
            "tachyon_plexw_{}_{}",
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

// ---- a mock plex.tv (and one Plex server) ----------------------------------------------------

#[derive(Default)]
struct Mock {
    url: String,
    log: Vec<(String, String)>,
    pin_polls: u32,
    scrobbled: Vec<String>,
}

type Shared = Arc<Mutex<Mock>>;

fn meta(items: Value) -> Value {
    json!({ "MediaContainer": { "size": items.as_array().map_or(0, Vec::len), "totalSize": items.as_array().map_or(0, Vec::len), "Metadata": items } })
}

async fn mock_handler(
    State(m): State<Shared>,
    method: Method,
    uri: Uri,
    _headers: HeaderMap,
    body: Bytes,
) -> Response {
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let path = uri.path().to_string();
    let query = uri.query().unwrap_or("").to_string();
    let mut m = m.lock().unwrap();
    m.log.push((method.to_string(), format!("{path}?{query}")));
    let ok = |v: Value| (StatusCode::OK, axum::Json(v)).into_response();
    match (method.as_str(), path.as_str()) {
        ("POST", "/api/v2/pins") => ok(json!({ "id": 77, "code": "PINCODE" })),
        ("GET", "/api/v2/pins/77") => {
            m.pin_polls += 1;
            if m.pin_polls < 2 {
                ok(json!({ "id": 77, "code": "PINCODE", "authToken": null }))
            } else {
                ok(json!({ "id": 77, "code": "PINCODE", "authToken": "usertok" }))
            }
        }
        ("GET", "/api/v2/user") => {
            ok(json!({ "id": 4242, "uuid": "uuid-joe", "username": "joe_plex" }))
        }
        ("GET", "/api/v2/resources") => {
            let url = m.url.clone();
            ok(
                json!([{ "name": "Friend's Plex", "provides": "server", "owned": false, "accessToken": "srvtok",
                "clientIdentifier": "machine1", "connections": [{ "protocol": "http", "uri": url, "local": true }] }]),
            )
        }
        // the Plex server
        ("GET", "/identity") => {
            ok(json!({ "MediaContainer": { "machineIdentifier": "machine1" } }))
        }
        ("GET", "/library/sections") => ok(
            json!({ "MediaContainer": { "Directory": [{ "key": "2", "type": "show" }, { "key": "9", "type": "artist" }] } }),
        ),
        ("GET", "/library/sections/2/all") => {
            if query.contains("viewCount") {
                ok(meta(
                    json!([{ "type": "episode", "guid": "plex://episode/e2", "grandparentGuid": "plex://show/s100", "parentIndex": 1, "index": 2, "viewCount": 1, "lastViewedAt": 1700000000 }]),
                ))
            } else {
                ok(meta(
                    json!([{ "type": "episode", "guid": "plex://episode/e3", "grandparentGuid": "plex://show/s100", "parentIndex": 1, "index": 3, "viewOffset": 120000, "lastViewedAt": 1700000500 }]),
                ))
            }
        }
        // plex.tv metadata
        ("GET", "/library/metadata/matches") => {
            if query.contains("603") {
                ok(meta(json!([{ "ratingKey": "m603", "type": "movie" }])))
            } else {
                ok(meta(json!([])))
            }
        }
        ("GET", "/library/metadata/m550") => ok(meta(
            json!([{ "ratingKey": "m550", "type": "movie", "Guid": [{ "id": "tmdb://550" }] }]),
        )),
        ("GET", "/library/metadata/m603") => ok(meta(
            json!([{ "ratingKey": "m603", "type": "movie", "Guid": [{ "id": "tmdb://603" }] }]),
        )),
        ("GET", "/library/metadata/m999") => ok(meta(
            json!([{ "ratingKey": "m999", "type": "movie", "Guid": [{ "id": "tmdb://999" }] }]),
        )),
        ("GET", "/library/metadata/s100") => ok(meta(
            json!([{ "ratingKey": "s100", "type": "show", "Guid": [{ "id": "tvdb://100" }] }]),
        )),
        ("GET", "/library/metadata/e1") => ok(meta(
            json!([{ "ratingKey": "e1", "type": "episode", "grandparentRatingKey": "s100", "parentIndex": 1, "index": 1 }]),
        )),
        ("GET", "/library/metadata/s100/children") => ok(meta(
            json!([{ "ratingKey": "se1", "type": "season", "index": 1 }]),
        )),
        ("GET", "/library/metadata/se1/children") => ok(meta(json!([
            { "ratingKey": "e1", "type": "episode", "index": 1 }, { "ratingKey": "e2", "type": "episode", "index": 2 },
            { "ratingKey": "e3", "type": "episode", "index": 3 }, { "ratingKey": "e4", "type": "episode", "index": 4 }]))),
        // Discover
        ("GET", p) if p.starts_with("/library/metadata/") && p.ends_with("/userState") => {
            ok(json!({ "MediaContainer": { "UserState": [{ "viewCount": 0 }] } }))
        }
        ("GET", "/actions/scrobble") => {
            let key = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("key="))
                .unwrap_or("")
                .to_string();
            m.scrobbled.push(key);
            StatusCode::OK.into_response()
        }
        // community GraphQL
        ("POST", "/api") => {
            let q = body["query"].as_str().unwrap_or("");
            if q.contains("watchHistory") {
                assert_eq!(body["variables"]["id"], "uuid-joe");
                ok(json!({ "data": { "user": { "watchHistory": {
                    "nodes": [
                        { "id": "a2", "date": "2025-02-01T10:00:00Z", "metadataItem": { "id": "e1", "type": "EPISODE" } },
                        { "id": "a1", "date": "2025-01-01T10:00:00Z", "metadataItem": { "id": "m550", "type": "MOVIE" } },
                        { "id": "a0", "date": "2024-12-01T10:00:00Z", "metadataItem": { "id": "m999", "type": "MOVIE" } }
                    ],
                    "pageInfo": { "hasNextPage": false, "endCursor": null } } } } }))
            } else {
                ok(json!({ "data": {} }))
            }
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn start_mock() -> (String, Shared) {
    let shared: Shared = Default::default();
    let app = Router::new()
        .fallback(mock_handler)
        .with_state(shared.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    shared.lock().unwrap().url = url.clone();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (url, shared)
}

async fn profile(t: &T) -> i64 {
    sqlx::query_scalar("SELECT id FROM profiles ORDER BY id LIMIT 1")
        .fetch_one(t.cat.pool())
        .await
        .unwrap()
}

async fn state_of(t: &T, p: i64, title: TitleId) -> Option<(bool, i64)> {
    sqlx::query_as(
        "SELECT played, position_ms FROM watch_state WHERE profile_id = $1 AND title_id = $2",
    )
    .bind(p)
    .bind(title.0)
    .fetch_optional(t.cat.pool())
    .await
    .unwrap()
}

async fn wait_sync(t: &T) -> Value {
    for _ in 0..100 {
        let (_, v) = t.call("GET", "/plex-watch/status", None).await;
        if v["linked"] == true && v["syncing"] == false && !v["lastSync"].is_null() {
            return v;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("the sync didn't finish");
}

#[tokio::test]
async fn links_reads_history_and_servers_sends_watches_and_imports_an_old_database() {
    let Some(t) = T::new().await else { return };
    let (url, mock) = start_mock().await;
    sqlx::query("INSERT INTO settings (key, value) VALUES ('plex_watch', $1)")
        .bind(json!({ "plexTv": url, "clients": url, "metadata": url, "discover": url, "community": format!("{url}/api") }))
        .execute(t.cat.pool())
        .await
        .unwrap();
    let c = &t.cat;
    let lib = c
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let fight = c
        .upsert_movie(&NewTitle {
            library_id: Some(lib),
            tmdb_id: Some(550),
            ..NewTitle::new("Fight Club")
        })
        .await
        .unwrap();
    let matrix = c
        .upsert_movie(&NewTitle {
            library_id: Some(lib),
            tmdb_id: Some(603),
            ..NewTitle::new("The Matrix")
        })
        .await
        .unwrap();
    let tv = c
        .upsert_library("TV", LibraryKind::Shows, &json!({}))
        .await
        .unwrap();
    let show = c
        .upsert_show(&NewTitle {
            library_id: Some(tv),
            tvdb_id: Some(100),
            ..NewTitle::new("A Show")
        })
        .await
        .unwrap();
    let season = c
        .upsert_season(show, 1, &NewTitle::new("Season 1"))
        .await
        .unwrap();
    let mut eps = Vec::new();
    for n in 1..=4 {
        eps.push(
            c.upsert_episode(season, n, &NewTitle::new(""))
                .await
                .unwrap(),
        );
    }
    let p = profile(&t).await;

    let (s, v) = t.call("GET", "/plex-watch/status", None).await;
    assert_eq!((s, v["linked"].as_bool()), (StatusCode::OK, Some(false)));
    let (s, v) = t.call("POST", "/plex-watch/link/start", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["url"].as_str().unwrap().contains("PINCODE"));
    assert_eq!(
        t.call("POST", "/plex-watch/link/poll", None).await.1["status"],
        "pending"
    );
    let (_, v) = t.call("POST", "/plex-watch/link/poll", None).await;
    assert_eq!(
        (v["status"].as_str(), v["username"].as_str()),
        (Some("linked"), Some("joe_plex"))
    );
    assert!(!v.to_string().contains("usertok"));

    let v = wait_sync(&t).await;
    assert!(v["error"].is_null(), "{v}");
    assert!(!v.to_string().contains("usertok") && !v.to_string().contains("srvtok"));
    let last = &v["lastSync"];
    assert_eq!(last["history"]["read"], 3, "{last}");
    assert_eq!(last["history"]["watched"], 2, "{last}");
    assert_eq!(last["history"]["notInLibrary"], 1, "{last}");
    assert_eq!(last["servers"][0]["reachable"], true, "{last}");
    assert_eq!(last["servers"][0]["watched"], 1, "{last}");
    assert_eq!(last["servers"][0]["inProgress"], 1, "{last}");
    assert_eq!(state_of(&t, p, fight).await, Some((true, 0)));
    assert_eq!(state_of(&t, p, eps[0]).await, Some((true, 0)));
    assert_eq!(state_of(&t, p, eps[1]).await, Some((true, 0)));
    assert_eq!(state_of(&t, p, eps[2]).await, Some((false, 120000)));
    assert_eq!(state_of(&t, p, eps[3]).await, None);
    // the show was expanded once: e2/e3 (and e4) were never looked up one by one
    let log = mock.lock().unwrap().log.clone();
    assert!(
        !log.iter()
            .any(|(_, p)| p.starts_with("/library/metadata/e2?")
                || p.starts_with("/library/metadata/e3?")),
        "{log:?}"
    );

    // watched here after linking -> marked watched on Plex; what Plex had stays unsent
    sqlx::query("INSERT INTO watch_state (profile_id, title_id, played, play_count, last_played, updated_at) VALUES ($1, $2, true, 1, now(), now() + interval '1 second')")
        .bind(p)
        .bind(matrix.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    tachyon_api::plexsync::background_tick(t.cat.pool()).await;
    assert_eq!(mock.lock().unwrap().scrobbled, vec!["m603".to_string()]);
    tachyon_api::plexsync::background_tick(t.cat.pool()).await;
    assert_eq!(mock.lock().unwrap().scrobbled.len(), 1, "sent once");

    // an old Plex database: the owner (account 1, same name) and a friend
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("com.plexapp.plugins.library.db");
    {
        use sqlx::ConnectOptions;
        let mut db = sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true)
            .connect()
            .await
            .unwrap();
        for q in [
            "CREATE TABLE accounts (id INTEGER PRIMARY KEY, name TEXT)",
            "CREATE TABLE metadata_items (id INTEGER PRIMARY KEY, parent_id INTEGER, guid TEXT, metadata_type INTEGER, \"index\" INTEGER)",
            "CREATE TABLE metadata_item_settings (id INTEGER PRIMARY KEY, account_id INTEGER, guid TEXT, view_offset INTEGER, view_count INTEGER, last_viewed_at INTEGER)",
            "CREATE TABLE metadata_item_views (id INTEGER PRIMARY KEY, account_id INTEGER, guid TEXT, metadata_type INTEGER, grandparent_guid TEXT, parent_index INTEGER, \"index\" INTEGER)",
            "INSERT INTO accounts VALUES (1, 'Joe_Plex'), (55, 'friend')",
            "INSERT INTO metadata_items VALUES (1, NULL, 'plex://show/s100', 2, NULL), (2, 1, 'plex://season/se1', 3, 1), (3, 2, 'plex://episode/e4', 4, 4)",
            "INSERT INTO metadata_item_settings VALUES (1, 1, 'plex://episode/e4', 0, 2, 1600000000), (2, 55, 'plex://movie/m603', 0, 1, 1600000000), (3, 1, 'com.plexapp.agents.none://x', 0, 1, 1)",
        ] {
            sqlx::query(q).execute(&mut db).await.unwrap();
        }
    }
    let (s, v) = t
        .call(
            "POST",
            "/admin/plex-history/import",
            Some(json!({ "path": path.display().to_string() })),
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    let mut done = Value::Null;
    for _ in 0..100 {
        let (_, v) = t.call("GET", "/admin/plex-history", None).await;
        if v["import"]["running"] == false {
            done = v;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(done["import"]["result"]["plays"], 2, "{done}");
    let owner = done["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == 1)
        .unwrap()
        .clone();
    assert_eq!(owner["profile"]["id"], p, "matched by name: {done}");
    let friend = done["accounts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == 55)
        .unwrap()
        .clone();
    assert!(friend["profile"].is_null());
    // the linked owner's rows arrive with its next sync
    tachyon_api::plexsync::sync_profile(t.cat.pool(), p)
        .await
        .unwrap();
    assert_eq!(state_of(&t, p, eps[3]).await, Some((true, 0)));
    let (_, v) = t.call("GET", "/plex-watch/status", None).await;
    assert_eq!(v["oldDatabase"]["watched"], 1, "{v}");
    assert!(v["oldDatabase"]["appliedAt"].is_string(), "{v}");
    // a bad path is refused up front
    let (s, _) = t
        .call(
            "POST",
            "/admin/plex-history/import",
            Some(json!({ "path": "/nope/x.db" })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (s, _) = t.call("DELETE", "/plex-watch/link", None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, v) = t.call("GET", "/plex-watch/status", None).await;
    assert_eq!(v["linked"], false);
    t.finish().await;
}
