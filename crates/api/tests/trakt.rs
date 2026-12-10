//! Trakt linking, scrobbling and sync on the v1 routes (against a mock Trakt), against a real
//! Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a note when unset or unreachable).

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
            "tachyon_trakt_{}_{}",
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

// ---- a mock Trakt ---------------------------------------------------------------------------

#[derive(Default)]
struct Mock {
    log: Vec<(String, String, String, Value)>,
    device_polls: u32,
    rate_limits: u32,
    watched_movies: Vec<Value>,
    watched_shows: Vec<Value>,
    watchlist_movies: Vec<Value>,
}

type Shared = Arc<Mutex<Mock>>;

async fn mock_handler(
    State(m): State<Shared>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let path = uri.path().to_string();
    let mut m = m.lock().unwrap();
    m.log
        .push((method.to_string(), path.clone(), auth, body.clone()));
    let ok = |v: Value| (StatusCode::OK, axum::Json(v)).into_response();
    match (method.as_str(), path.as_str()) {
        ("POST", "/oauth/device/code") => ok(
            json!({ "device_code": "dev123", "user_code": "ABCD1234", "verification_url": "https://trakt.tv/activate", "expires_in": 600, "interval": 5 }),
        ),
        ("POST", "/oauth/device/token") => {
            m.device_polls += 1;
            if m.device_polls < 2 {
                StatusCode::BAD_REQUEST.into_response()
            } else {
                ok(
                    json!({ "access_token": "acc1", "refresh_token": "ref1", "expires_in": 7200, "created_at": 0 }),
                )
            }
        }
        ("POST", "/oauth/token") => {
            ok(json!({ "access_token": "acc2", "refresh_token": "ref2", "expires_in": 7200 }))
        }
        ("POST", "/oauth/revoke") => ok(json!({})),
        ("GET", "/users/settings") => ok(json!({ "user": { "username": "joe_t" } })),
        ("POST", p) if p.starts_with("/scrobble/") => {
            if m.rate_limits > 0 {
                m.rate_limits -= 1;
                return (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "7")], "").into_response();
            }
            ok(json!({ "id": 1 }))
        }
        ("GET", "/sync/watched/movies") => ok(Value::Array(m.watched_movies.clone())),
        ("GET", "/sync/watched/shows") => ok(Value::Array(m.watched_shows.clone())),
        ("GET", "/sync/watchlist/movies") => ok(Value::Array(m.watchlist_movies.clone())),
        ("GET", "/sync/watchlist/shows") => ok(json!([])),
        ("POST", "/sync/history") => {
            let mut movies = 0;
            let mut episodes = 0;
            for mv in body["movies"].as_array().into_iter().flatten() {
                m.watched_movies.push(json!({ "plays": 1, "last_watched_at": mv["watched_at"], "movie": { "ids": mv["ids"] } }));
                movies += 1;
            }
            for sh in body["shows"].as_array().into_iter().flatten() {
                let seasons: Vec<Value> = sh["seasons"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|s| {
                        episodes += s["episodes"].as_array().map_or(0, Vec::len);
                        json!({ "number": s["number"], "episodes": s["episodes"].as_array().unwrap().iter().map(|e| json!({ "number": e["number"], "plays": 1, "last_watched_at": e["watched_at"] })).collect::<Vec<_>>() })
                    })
                    .collect();
                m.watched_shows
                    .push(json!({ "show": { "ids": sh["ids"] }, "seasons": seasons }));
            }
            ok(json!({ "added": { "movies": movies, "episodes": episodes } }))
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
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (url, shared)
}

async fn configure(t: &T, url: &str) {
    let (s, v) = t.call("PUT", "/admin/trakt/config", Some(json!({ "enabled": true, "clientId": "cid", "clientSecret": "csecret", "baseUrl": url }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["hasSecret"], true);
    assert!(v.get("clientSecret").is_none());
}

async fn profile(t: &T) -> i64 {
    sqlx::query_scalar("SELECT id FROM profiles ORDER BY id LIMIT 1")
        .fetch_one(t.cat.pool())
        .await
        .unwrap()
}

async fn link_directly(t: &T, expires_in_s: i64) -> i64 {
    let p = profile(t).await;
    sqlx::query("INSERT INTO trakt_links (profile_id, access_token, refresh_token, expires_at, username) VALUES ($1, 'acc0', 'ref0', now() + make_interval(secs => $2), 'joe_t')")
        .bind(p)
        .bind(expires_in_s as f64)
        .execute(t.cat.pool())
        .await
        .unwrap();
    p
}

async fn playable_movie(t: &T, name: &str, tmdb: i64, imdb: Option<&str>) -> TitleId {
    let c = &t.cat;
    let lib = c
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    c.upsert_movie(&NewTitle {
        library_id: Some(lib),
        year: Some(1999),
        tmdb_id: Some(tmdb),
        imdb_id: imdb.map(str::to_owned),
        ..NewTitle::new(name)
    })
    .await
    .unwrap()
}

async fn queue_len(t: &T) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM trakt_queue")
        .fetch_one(t.cat.pool())
        .await
        .unwrap()
}

fn calls(m: &Shared, path: &str) -> Vec<(String, Value)> {
    m.lock()
        .unwrap()
        .log
        .iter()
        .filter(|c| c.1 == path)
        .map(|c| (c.2.clone(), c.3.clone()))
        .collect()
}

// ---- tests ----------------------------------------------------------------------------------

#[tokio::test]
async fn device_flow_links_reports_status_and_disconnects() {
    let Some(t) = T::new().await else { return };
    let (url, mock) = start_mock().await;
    let (s, v) = t.call("GET", "/trakt/status", None).await;
    assert_eq!(
        (s, v["configured"].as_bool(), v["linked"].as_bool()),
        (StatusCode::OK, Some(false), Some(false))
    );
    assert_eq!(
        t.call("POST", "/trakt/link/start", None).await.0,
        StatusCode::NOT_FOUND,
        "nothing works until an admin sets the app"
    );

    configure(&t, &url).await;
    let (_, v) = t.call("POST", "/trakt/link/start", None).await;
    assert_eq!(
        (
            v["userCode"].as_str(),
            v["verificationUrl"].as_str(),
            v["interval"].as_i64()
        ),
        (Some("ABCD1234"), Some("https://trakt.tv/activate"), Some(5))
    );
    assert_eq!(
        t.call("POST", "/trakt/link/poll", None).await.1["status"],
        "pending"
    );
    let (s, v) = t.call("POST", "/trakt/link/poll", None).await;
    assert_eq!((s, v["status"].as_str()), (StatusCode::OK, Some("linked")));
    assert!(!v.to_string().contains("acc1"));

    let (_, v) = t.call("GET", "/trakt/status", None).await;
    assert_eq!(
        (
            v["linked"].as_bool(),
            v["username"].as_str(),
            v["scrobble"].as_bool(),
            v["syncWatchlist"].as_bool()
        ),
        (Some(true), Some("joe_t"), Some(true), Some(false))
    );
    assert!(
        !v.to_string().contains("acc1") && !v.to_string().contains("ref1"),
        "tokens are never returned"
    );
    let (_, v) = t
        .call(
            "PUT",
            "/trakt/prefs",
            Some(json!({ "scrobble": false, "syncWatchlist": true })),
        )
        .await;
    assert_eq!(
        (v["scrobble"].as_bool(), v["syncWatchlist"].as_bool()),
        (Some(false), Some(true))
    );

    // the admin view hides the secret too
    let (_, v) = t.call("GET", "/admin/trakt/config", None).await;
    assert!(!v.to_string().contains("csecret"));
    let (_, v) = t.call("POST", "/admin/trakt/test", Some(json!({}))).await;
    assert_eq!(v["ok"], true);

    assert_eq!(
        t.call("DELETE", "/trakt/link", None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(calls(&mock, "/oauth/revoke").len(), 1);
    assert_eq!(
        t.call("GET", "/trakt/status", None).await.1["linked"],
        false
    );
    t.finish().await;
}

#[tokio::test]
async fn scrobbles_queue_dedupe_retry_after_429_and_refresh_tokens() {
    let Some(t) = T::new().await else { return };
    let (url, mock) = start_mock().await;
    configure(&t, &url).await;
    let pool = t.cat.pool();
    let p = link_directly(&t, -60).await; // already expired: refreshed before the first send
    let matrix = playable_movie(&t, "The Matrix", 603, Some("tt0133093")).await;
    let dur = Some(8_160_000);

    assert!(tachyon_api::trakt::record(
        pool,
        p,
        matrix.0,
        tachyon_api::trakt::Phase::Start,
        816_000,
        dur
    )
    .await
    .unwrap());
    assert!(
        !tachyon_api::trakt::record(
            pool,
            p,
            matrix.0,
            tachyon_api::trakt::Phase::Start,
            826_000,
            dur
        )
        .await
        .unwrap(),
        "progress reports while playing aren't resent"
    );
    assert_eq!(queue_len(&t).await, 1);

    // Trakt rate limits once: the row stays, with its attempt counted and a delay
    mock.lock().unwrap().rate_limits = 1;
    assert_eq!(tachyon_api::trakt::process_queue(pool).await, 0);
    assert_eq!(queue_len(&t).await, 1);
    let (attempts, wait): (i32, f64) = sqlx::query_as(
        "SELECT attempts, extract(epoch FROM next_attempt_at - now())::float8 FROM trakt_queue",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(attempts, 1);
    assert!(
        (4.0..=7.5).contains(&wait),
        "Retry-After 7 honoured, got {wait}"
    );
    assert_eq!(
        tachyon_api::trakt::process_queue(pool).await,
        0,
        "not due yet"
    );

    // later rows wait behind it, so a stop can't overtake the start
    assert!(tachyon_api::trakt::record(
        pool,
        p,
        matrix.0,
        tachyon_api::trakt::Phase::Pause,
        1_000_000,
        dur
    )
    .await
    .unwrap());
    assert_eq!(tachyon_api::trakt::process_queue(pool).await, 0);

    sqlx::query("UPDATE trakt_queue SET next_attempt_at = now()")
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(tachyon_api::trakt::process_queue(pool).await, 2);
    assert_eq!(queue_len(&t).await, 0);

    let refreshes = calls(&mock, "/oauth/token");
    assert_eq!(refreshes.len(), 1, "an expired token is refreshed once");
    assert_eq!(refreshes[0].1["refresh_token"], "ref0");
    let starts = calls(&mock, "/scrobble/start");
    assert_eq!(starts.len(), 2, "one 429, one delivered");
    assert!(starts.iter().all(|(auth, _)| auth == "Bearer acc2"));
    assert_eq!(starts[1].1["movie"]["ids"]["tmdb"], 603);
    assert_eq!(starts[1].1["movie"]["ids"]["imdb"], "tt0133093");
    assert_eq!(starts[1].1["progress"], 10.0);
    assert_eq!(calls(&mock, "/scrobble/pause").len(), 1);

    // a stop always goes, and resets the dedupe
    assert!(tachyon_api::trakt::record(
        pool,
        p,
        matrix.0,
        tachyon_api::trakt::Phase::Stop,
        8_000_000,
        dur
    )
    .await
    .unwrap());
    assert!(tachyon_api::trakt::record(
        pool,
        p,
        matrix.0,
        tachyon_api::trakt::Phase::Start,
        0,
        dur
    )
    .await
    .unwrap());
    assert_eq!(tachyon_api::trakt::process_queue(pool).await, 2);
    assert_eq!(
        calls(&mock, "/scrobble/stop")[0].1["progress"]
            .as_f64()
            .map(|f| f.round()),
        Some(98.0)
    );

    // off means off; unknown durations are skipped; an unlinked profile costs nothing
    sqlx::query("UPDATE trakt_links SET scrobble = false")
        .execute(pool)
        .await
        .unwrap();
    assert!(!tachyon_api::trakt::record(
        pool,
        p,
        matrix.0,
        tachyon_api::trakt::Phase::Stop,
        1,
        dur
    )
    .await
    .unwrap());
    sqlx::query("UPDATE trakt_links SET scrobble = true")
        .execute(pool)
        .await
        .unwrap();
    assert!(!tachyon_api::trakt::record(
        pool,
        p,
        matrix.0,
        tachyon_api::trakt::Phase::Stop,
        1,
        None
    )
    .await
    .unwrap());
    assert!(!tachyon_api::trakt::record(
        pool,
        p + 1000,
        matrix.0,
        tachyon_api::trakt::Phase::Stop,
        1,
        dur
    )
    .await
    .unwrap());
    t.finish().await;
}

#[tokio::test]
async fn episodes_scrobble_with_show_ids_and_numbers() {
    let Some(t) = T::new().await else { return };
    let (url, mock) = start_mock().await;
    configure(&t, &url).await;
    let c = &t.cat;
    let lib = c
        .upsert_library("Shows", LibraryKind::Shows, &json!({}))
        .await
        .unwrap();
    let show = c
        .upsert_show(&NewTitle {
            library_id: Some(lib),
            year: Some(2008),
            tmdb_id: Some(1396),
            tvdb_id: Some(81189),
            ..NewTitle::new("Breaking Bad")
        })
        .await
        .unwrap();
    let season = c.upsert_season(show, 2, &NewTitle::new("")).await.unwrap();
    let ep = c
        .upsert_episode(season, 5, &NewTitle::new("Breakage"))
        .await
        .unwrap();
    let p = link_directly(&t, 7200).await;
    assert!(tachyon_api::trakt::record(
        c.pool(),
        p,
        ep.0,
        tachyon_api::trakt::Phase::Pause,
        600_000,
        Some(2_400_000)
    )
    .await
    .unwrap());
    assert_eq!(tachyon_api::trakt::process_queue(c.pool()).await, 1);
    let sent = calls(&mock, "/scrobble/pause");
    assert_eq!(sent[0].0, "Bearer acc0");
    assert_eq!(sent[0].1["show"]["ids"]["tvdb"], 81189);
    assert_eq!(sent[0].1["show"]["title"], "Breaking Bad");
    assert_eq!(
        (
            sent[0].1["episode"]["season"].as_i64(),
            sent[0].1["episode"]["number"].as_i64()
        ),
        (Some(2), Some(5))
    );
    assert_eq!(sent[0].1["progress"], 25.0);
    t.finish().await;
}

#[tokio::test]
async fn sync_imports_exports_and_is_idempotent() {
    let Some(t) = T::new().await else { return };
    let (url, mock) = start_mock().await;
    configure(&t, &url).await;
    let c = &t.cat;
    let pool = c.pool();
    let p = link_directly(&t, 7200).await;
    let lib = c
        .upsert_library("All", LibraryKind::Mixed, &json!({}))
        .await
        .unwrap();
    let a = c
        .upsert_movie(&NewTitle {
            library_id: Some(lib),
            year: Some(1999),
            tmdb_id: Some(603),
            ..NewTitle::new("The Matrix")
        })
        .await
        .unwrap();
    let b = c
        .upsert_movie(&NewTitle {
            library_id: Some(lib),
            year: Some(2003),
            tmdb_id: Some(604),
            imdb_id: Some("tt0234215".into()),
            ..NewTitle::new("Reloaded")
        })
        .await
        .unwrap();
    let wl = c
        .upsert_movie(&NewTitle {
            library_id: Some(lib),
            year: Some(2010),
            imdb_id: Some("tt1375666".into()),
            ..NewTitle::new("Inception")
        })
        .await
        .unwrap();
    let show = c
        .upsert_show(&NewTitle {
            library_id: Some(lib),
            year: Some(2008),
            tvdb_id: Some(81189),
            ..NewTitle::new("Breaking Bad")
        })
        .await
        .unwrap();
    let season = c.upsert_season(show, 1, &NewTitle::new("")).await.unwrap();
    let e1 = c
        .upsert_episode(season, 1, &NewTitle::new("Pilot"))
        .await
        .unwrap();
    let e2 = c
        .upsert_episode(season, 2, &NewTitle::new("Cat's in the Bag"))
        .await
        .unwrap();
    // locally watched: Reloaded and S1E2; Trakt has The Matrix and S1E1 (and a film that isn't here)
    c.set_watch_state(ProfileId(p), b, 0, true).await.unwrap();
    c.set_watch_state(ProfileId(p), e2, 0, true).await.unwrap();
    {
        let mut m = mock.lock().unwrap();
        m.watched_movies = vec![
            json!({ "plays": 2, "last_watched_at": "2024-05-01T10:00:00.000Z", "movie": { "ids": { "trakt": 1, "tmdb": 603, "imdb": "tt0133093" } } }),
            json!({ "plays": 1, "last_watched_at": "2024-05-02T10:00:00.000Z", "movie": { "ids": { "trakt": 2, "tmdb": 99999 } } }),
        ];
        m.watched_shows = vec![
            json!({ "show": { "ids": { "tvdb": 81189, "tmdb": 1396 } }, "seasons": [{ "number": 1, "episodes": [{ "number": 1, "plays": 1, "last_watched_at": "2024-06-01T10:00:00.000Z" }, { "number": 9, "plays": 1 }] }] }),
        ];
        m.watchlist_movies = vec![
            json!({ "type": "movie", "listed_at": "2024-07-01T00:00:00.000Z", "movie": { "ids": { "imdb": "tt1375666", "tmdb": 27205 } } }),
        ];
    }

    let r = tachyon_api::trakt::sync_profile(pool, p).await.unwrap();
    assert_eq!((r.imported_movies, r.imported_episodes), (1, 1));
    assert_eq!((r.exported_movies, r.exported_episodes), (1, 1));
    assert_eq!(
        (r.watchlist_added, r.not_in_library, r.skipped),
        (0, 2, 0),
        "watchlist is off by default; film 99999 and S1E9 aren't here"
    );
    let played = |t: TitleId| {
        let cat = c.clone();
        async move {
            cat.watch_state(ProfileId(p), t)
                .await
                .unwrap()
                .is_some_and(|w| w.played)
        }
    };
    assert!(played(a).await && played(e1).await);
    let sent = calls(&mock, "/sync/history");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].1["movies"][0]["ids"]["tmdb"], 604);
    assert_eq!(
        sent[1].1["shows"][0]["seasons"][0]["episodes"][0]["number"],
        2
    );

    // again: nothing moves in either direction
    let r2 = tachyon_api::trakt::sync_profile(pool, p).await.unwrap();
    assert_eq!(
        (
            r2.imported_movies,
            r2.imported_episodes,
            r2.exported_movies,
            r2.exported_episodes
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(
        calls(&mock, "/sync/history").len(),
        2,
        "no empty history posts"
    );

    // the watchlist, when the profile wants it
    sqlx::query("UPDATE trakt_links SET sync_watchlist = true")
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(
        tachyon_api::trakt::sync_profile(pool, p)
            .await
            .unwrap()
            .watchlist_added,
        1
    );
    assert_eq!(
        tachyon_api::trakt::sync_profile(pool, p)
            .await
            .unwrap()
            .watchlist_added,
        0
    );
    let on_list: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM user_watchlist WHERE profile_id = $1 AND title_id = $2)",
    )
    .bind(p)
    .bind(wl.0)
    .fetch_one(pool)
    .await
    .unwrap();
    assert!(on_list);

    // and through the route: 202, then the result shows on the status
    let (s, _) = t.call("POST", "/trakt/sync", None).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let mut v = Value::Null;
    for _ in 0..100 {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        v = t.call("GET", "/trakt/status", None).await.1;
        if v["syncing"] == false && v["lastSync"].is_object() {
            break;
        }
    }
    assert_eq!(v["lastSync"]["importedMovies"], 0, "{v}");
    assert!(v["lastSyncAt"].is_string());
    t.finish().await;
}
