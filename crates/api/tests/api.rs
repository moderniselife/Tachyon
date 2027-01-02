//! End-to-end tests of the v1 routes against a real Postgres (`TACHYON_TEST_DATABASE_URL`,
//! same convention as the catalog tests: skipped with a note when unset or unreachable).

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::{auth::Tokens, router, ApiState, MediaHooks};
use tachyon_catalog::*;
use tachyon_metadata::ArtStore;
use tower::ServiceExt;

static N: AtomicU32 = AtomicU32::new(0);

/// Titles the API asked to prepare for playing (`warm_title`), from every test in this file.
static WARMED: std::sync::Mutex<Vec<i64>> = std::sync::Mutex::new(Vec::new());

struct Hooks(Option<Arc<tachyon_playback::PlaybackService>>);
impl MediaHooks for Hooks {
    fn warm_title(&self, title: i64) {
        WARMED.lock().unwrap().push(title);
    }

    fn is_ready(&self, _source: &str, path: &str) -> bool {
        path.contains("E01") || path.contains("E02")
    }

    fn metadata_progress(&self) -> Option<(u64, u64)> {
        Some((3, 10))
    }

    fn playback(&self) -> Option<Arc<tachyon_playback::PlaybackService>> {
        self.0.clone()
    }
}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: Option<String>,
    art: ArtStore,
    viewers: Arc<tachyon_api::viewers::Viewers>,
    _art_dir: tempfile::TempDir,
}

impl T {
    async fn new() -> Option<Self> {
        Self::with(None).await
    }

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
            "tachyon_api_{}_{}",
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
        let art_dir = tempfile::tempdir().unwrap();
        let art = ArtStore::new(art_dir.path()).unwrap();
        let viewers = Arc::new(tachyon_api::viewers::Viewers::default());
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks(playback)),
        )
        .with_art(art.clone())
        .with_viewers(viewers.clone());
        let app = Router::new().nest("/api/v1", router(state));
        Some(Self {
            app,
            cat,
            admin,
            name,
            token: None,
            art,
            viewers,
            _art_dir: art_dir,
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

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if let Some(t) = &self.token {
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
        let v = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        (status, v)
    }

    async fn get(&self, path: &str) -> Value {
        let (s, v) = self.call("GET", path, None).await;
        assert_eq!(s, StatusCode::OK, "GET {path}: {v}");
        v
    }

    /// A show with 2 seasons x 3 episodes, an anime with absolute numbers, and 2 movies.
    async fn seed(&self) -> (LibraryId, TitleId, TitleId) {
        let c = &self.cat;
        let src = c
            .upsert_source("webdav", SourceKind::Http, &json!({}))
            .await
            .unwrap();
        let shows = c
            .upsert_library("Shows", LibraryKind::Shows, &json!({}))
            .await
            .unwrap();
        let movies = c
            .upsert_library("Movies", LibraryKind::Movies, &json!({}))
            .await
            .unwrap();
        let show = c
            .upsert_show(&NewTitle {
                library_id: Some(shows),
                year: Some(2005),
                overview: Some("Paper company.".into()),
                metadata: Some(json!({"status": "Ended"})),
                ..NewTitle::new("The Office")
            })
            .await
            .unwrap();
        for s in 1..=2 {
            let season = c
                .upsert_season(show, s, &NewTitle::new(format!("Season {s}")))
                .await
                .unwrap();
            for e in 1..=3 {
                let ep = c
                    .upsert_episode(season, e, &NewTitle::new(format!("Episode {s}.{e}")))
                    .await
                    .unwrap();
                let path = format!("shows/The Office/Season {s}/The.Office.S0{s}E0{e}.mkv");
                let f = c
                    .upsert_file(src, &path, 1_000_000 * e as i64, None, None, &json!({}))
                    .await
                    .unwrap();
                c.attach_file_to_title(f, ep).await.unwrap();
                sqlx::query("UPDATE files SET duration_ms = 1320000 WHERE id = $1")
                    .bind(f.0)
                    .execute(c.pool())
                    .await
                    .unwrap();
            }
        }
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
        sqlx::query("UPDATE files SET duration_ms = 8160000 WHERE id = $1")
            .bind(f.0)
            .execute(c.pool())
            .await
            .unwrap();
        // A movie with no files must not be listed.
        c.upsert_movie(&NewTitle {
            library_id: Some(movies),
            ..NewTitle::new("Ghost Film")
        })
        .await
        .unwrap();
        (shows, show, movie)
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
async fn auth_flow() {
    let mut t = t!();
    let (s, _) = t.call("GET", "/home", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(t.get("/auth/setup").await["needed"], true);
    let (s, _) = t
        .call(
            "POST",
            "/auth/setup",
            Some(json!({"username": "joe", "password": "short"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) = t
        .call(
            "POST",
            "/auth/setup",
            Some(json!({"username": "joe", "password": "correct horse"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["user"]["admin"], true);
    assert_eq!(v["profiles"][0]["name"], "joe");
    let (s, _) = t
        .call(
            "POST",
            "/auth/setup",
            Some(json!({"username": "x", "password": "another one"})),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = t
        .call(
            "POST",
            "/auth/login",
            Some(json!({"username": "joe", "password": "wrong pass"})),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = t
        .call(
            "POST",
            "/auth/login",
            Some(json!({"username": "nobody", "password": "wrong pass"})),
        )
        .await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, v) = t
        .call(
            "POST",
            "/auth/login",
            Some(json!({"username": "JOE", "password": "correct horse"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    t.token = Some(v["token"].as_str().unwrap().to_owned());
    assert_eq!(t.get("/auth/me").await["user"]["name"], "joe");
    t.token = Some("garbage".into());
    let (s, v) = t.call("GET", "/home", None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    assert_eq!(v["error"]["code"], "unauthorized");
    t.finish().await;
}

#[tokio::test]
async fn sessions_survive_a_server_restart() {
    let mut t = t!();
    let (_, show, _) = t.seed().await;
    let (_, v) = t
        .call(
            "POST",
            "/auth/setup",
            Some(json!({"username": "joe", "password": "correct horse"})),
        )
        .await;
    t.token = Some(v["token"].as_str().unwrap().to_owned());
    let (s, p) = t
        .call("POST", &format!("/titles/{}/play", show.0), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    let sid = p["id"].as_str().unwrap().to_owned();

    // the restart: the same database, nothing in memory
    let restart = |t: &mut T| {
        let state = ApiState::new(
            t.cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks(None)),
        )
        .with_viewers(t.viewers.clone());
        t.app = Router::new().nest("/api/v1", router(state.clone()));
        state
    };
    let state = restart(&mut t);
    assert!(state.automation_sessions().is_empty());

    let user: i64 = sqlx::query_scalar("SELECT id FROM users WHERE name = 'joe'")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    let other = t
        .cat
        .upsert_profile(tachyon_catalog::UserId(user), "other")
        .await
        .unwrap();
    let as_other = Request::builder()
        .method("POST")
        .uri(format!("/api/v1/sessions/{sid}/progress"))
        .header(
            "authorization",
            format!("Bearer {}", t.token.as_deref().unwrap()),
        )
        .header("x-tachyon-profile", other.0.to_string())
        .header("content-type", "application/json")
        .body(Body::from(json!({"positionMs": 900000}).to_string()))
        .unwrap();
    let res = t.app.clone().oneshot(as_other).await.unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert!(state.automation_sessions().is_empty());

    let progress = format!("/sessions/{sid}/progress");
    let (s, v) = t
        .call("POST", &progress, Some(json!({"positionMs": 600000})))
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    let at: i64 = sqlx::query_scalar("SELECT position_ms FROM watch_state")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(at, 600000);
    let live = state.automation_sessions();
    assert_eq!(live.len(), 1, "back in Now Playing");

    // the row follows along, once a minute
    let saved = || {
        sqlx::query_as::<_, (i64, i64)>(
            "SELECT furthest_ms, (meta->>'position_ms')::bigint FROM play_sessions",
        )
        .fetch_one(t.cat.pool())
    };
    assert_eq!(saved().await.unwrap(), (600000, 600000));
    t.call("POST", &progress, Some(json!({"positionMs": 610000})))
        .await;
    assert_eq!(saved().await.unwrap(), (600000, 600000), "not every report");
    state.saved_longer(Duration::from_secs(61));
    t.call("POST", &progress, Some(json!({"positionMs": 620000})))
        .await;
    assert_eq!(saved().await.unwrap(), (620000, 620000));

    // stopping after another restart works, and then it is gone for good
    restart(&mut t);
    let (s, v) = t
        .call(
            "POST",
            &format!("/sessions/{sid}/stop"),
            Some(json!({"positionMs": 630000})),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    restart(&mut t);
    let (s, _) = t
        .call("POST", &progress, Some(json!({"positionMs": 1})))
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    t.finish().await;
}

#[tokio::test]
async fn browse_play_and_resume() {
    let mut t = t!();
    let (shows, show, movie) = t.seed().await;
    let (_, v) = t
        .call(
            "POST",
            "/auth/setup",
            Some(json!({"username": "joe", "password": "correct horse"})),
        )
        .await;
    t.token = Some(v["token"].as_str().unwrap().to_owned());

    let libs = t.get("/libraries").await;
    assert_eq!(libs.as_array().unwrap().len(), 2);
    assert_eq!(
        libs[1]["count"], 2,
        "ghost film still counted in the library total"
    );

    let page = t.get("/libraries/2/titles").await;
    let names: Vec<&str> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["The Matrix"], "no-file titles are hidden");
    assert_eq!(page["items"][0]["meta"], "1999 · 2h 16m");
    assert!(page["nextCursor"].is_null());

    // Binge ready needs every episode TMDB lists to be here.
    sqlx::query("UPDATE titles t SET metadata = metadata || jsonb_build_object('tmdbEpisodes', (SELECT count(*) FROM titles s JOIN titles e ON e.parent_id = s.id WHERE s.parent_id = t.id AND s.season_number > 0 AND e.playable)) WHERE kind = 'show'").execute(t.cat.pool()).await.unwrap();
    let page = t
        .get(&format!("/libraries/{}/titles?limit=1", shows.0))
        .await;
    assert_eq!(page["items"][0]["title"], "The Office");
    assert_eq!(page["items"][0]["meta"], "6 eps");
    assert_eq!(
        page["items"][0]["badge"], "binge-ready",
        "added just now, but it aired years ago: not a new series"
    );
    assert!(page["items"][0]["art"]["bg"]
        .as_str()
        .unwrap()
        .starts_with('#'));
    let (s, _) = t.call("GET", "/libraries/1/titles?filter=nope", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    for f in ["unwatched", "in-progress", "binge-ready", "returning"] {
        t.get(&format!("/libraries/1/titles?filter={f}&sort=title"))
            .await;
    }

    let d = t.get(&format!("/titles/{}", show.0)).await;
    assert_eq!(d["seasonCount"], 2);
    assert_eq!(d["episodeCount"], 6);
    assert_eq!(d["readyCount"], 4, "E01/E02 of both seasons");
    assert_eq!(d["seasons"].as_array().unwrap().len(), 2);
    assert_eq!(d["next"]["code"], "S01 E01");
    assert_eq!(d["next"]["ready"], true);
    assert_eq!(d["next"]["showTitle"], "The Office");

    let season1 = d["seasons"][0]["id"].as_str().unwrap().to_owned();
    let eps = t.get(&format!("/titles/{season1}/children")).await;
    assert_eq!(eps.as_array().unwrap().len(), 3);
    assert_eq!(eps[2]["code"], "S01 E03");
    assert_eq!(eps[2]["ready"], false);

    // Play the show: starts S01E01 with the next episode queued.
    let (s, p) = t
        .call("POST", &format!("/titles/{}/play", show.0), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(p["title"]["code"], "S01 E01");
    assert_eq!(p["next"]["code"], "S01 E02");
    assert_eq!(p["container"], "mkv");
    assert_eq!(p["startMs"], 0);
    assert!(p["url"]
        .as_str()
        .unwrap()
        .starts_with("/stream/webdav/shows/The%20Office/"));
    assert!(p["url"].as_str().unwrap().contains("?token="));
    let sid = p["id"].as_str().unwrap().to_owned();
    // whoever pressed Play counts as watching that file, from now until they stop
    let watching = |d: Duration| {
        t.viewers
            .any(d, |source, path| source == "webdav" && path.contains("E0"))
    };
    let (soon, minute) = (Duration::from_millis(1), Duration::from_secs(60));
    assert!(watching(minute));
    tokio::time::sleep(Duration::from_millis(20)).await;
    let (s, _) = t
        .call(
            "POST",
            &format!("/sessions/{sid}/progress"),
            Some(json!({"positionMs": 600000, "paused": true})),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(!watching(soon), "a paused film is not being watched");

    let (s, _) = t
        .call(
            "POST",
            &format!("/sessions/{sid}/progress"),
            Some(json!({"positionMs": 600000})),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = t
        .call(
            "POST",
            &format!("/sessions/{sid}/stop"),
            Some(json!({"positionMs": 610000})),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = t
        .call(
            "POST",
            &format!("/sessions/{sid}/progress"),
            Some(json!({"positionMs": 1})),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND, "stopped sessions are gone");
    assert!(!watching(minute));

    // Titles still waiting for art stay off home's recently-added rows.
    let bare = t.get("/home").await;
    assert_eq!(
        bare["rows"].as_array().unwrap().len(),
        1,
        "only continue watching: {bare}"
    );
    // Home: continue watching shows S01E01 at 610s, hero is the show. (Home lists titles with art.)
    sqlx::query("UPDATE titles SET metadata = metadata || '{\"poster\": \"/art/p\"}'::jsonb WHERE kind IN ('movie', 'show')").execute(t.cat.pool()).await.unwrap();
    let home = t.get("/home").await;
    assert_eq!(home["hero"]["title"], "The Office");
    assert_eq!(home["hero"]["next"]["code"], "S01 E01");
    assert_eq!(home["hero"]["next"]["positionMs"], 610000);
    assert_eq!(home["hero"]["overview"], "Paper company.");
    assert_eq!(home["rows"][0]["id"], "continue");
    let next: i64 = home["rows"][0]["items"][0]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        WARMED.lock().unwrap().contains(&next),
        "Home prepares the first of Continue watching for playing"
    );
    let prog = home["rows"][0]["items"][0]["progress"].as_f64().unwrap();
    assert!((prog - 610.0 / 1320.0).abs() < 1e-6);
    assert_eq!(
        home["rows"].as_array().unwrap().len(),
        3,
        "continue + 2 recently added"
    );

    // Resume picks up the position; finishing marks watched and moves on to E02.
    let (_, p) = t
        .call("POST", &format!("/titles/{}/play", show.0), None)
        .await;
    assert_eq!(p["startMs"], 610000);
    let sid = p["id"].as_str().unwrap().to_owned();
    t.call(
        "POST",
        &format!("/sessions/{sid}/stop"),
        Some(json!({"positionMs": 1300000})),
    )
    .await;
    let next = t.get(&format!("/titles/{}/next", show.0)).await;
    assert_eq!(next["code"], "S01 E02");
    let home = t.get("/home").await;
    assert_eq!(
        home["rows"][0]["items"][0]["code"], "S01 E02",
        "up next after a finished episode"
    );

    // Watched / unwatched for a whole show.
    let (s, _) = t
        .call("POST", &format!("/titles/{}/watched", show.0), None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let eps = t.get(&format!("/titles/{season1}/children")).await;
    assert!(eps.as_array().unwrap().iter().all(|e| e["watched"] == true));
    let unwatched = t
        .get(&format!("/libraries/{}/titles?filter=unwatched", shows.0))
        .await;
    assert_eq!(unwatched["items"].as_array().unwrap().len(), 0);
    t.call("DELETE", &format!("/titles/{}/watched", show.0), None)
        .await;
    let unwatched = t
        .get(&format!("/libraries/{}/titles?filter=unwatched", shows.0))
        .await;
    assert_eq!(
        unwatched["items"].as_array().unwrap().len(),
        1,
        "unmarked: unwatched again"
    );

    // Movie play + search + status + 404s.
    let (_, p) = t
        .call("POST", &format!("/titles/{}/play", movie.0), None)
        .await;
    assert_eq!(p["mime"], "video/mp4");
    assert!(p["next"].is_null());
    let hits = t.get("/search?q=matrx").await;
    assert_eq!(hits["items"][0]["title"], "The Matrix");
    // What is left of a misread file name (never matched, no file) is not a result; a film that is
    // matched but has no file yet still is.
    for (name, tmdb) in [("The Matrx", None), ("The Matrix Untold", Some(1_234_567))] {
        t.cat
            .upsert_movie(&NewTitle {
                tmdb_id: tmdb,
                ..NewTitle::new(name)
            })
            .await
            .unwrap();
    }
    let hits = t.get("/search?q=matrix").await;
    let names: Vec<&str> = hits["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["title"].as_str())
        .collect();
    assert!(names.contains(&"The Matrix"), "{names:?}");
    assert!(names.contains(&"The Matrix Untold"), "{names:?}");
    assert!(!names.contains(&"The Matrx"), "{names:?}");
    // What a client types is a client error, never a 500: a NUL in a search, a playlist with one.
    let (s, _) = t.call("GET", "/search?q=%00", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let st = t.get("/status").await;
    assert_eq!(st["totalFiles"], 7);
    assert_eq!(st["sources"][0]["name"], "webdav");
    let (s, _) = t.call("GET", "/titles/999999", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = t.call("GET", "/titles/abc/children", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, v) = t.call("GET", "/nope", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(v["error"]["code"], "not_found");

    // Another user's profile is refused.
    let other = t.cat.create_user("guest", "x", &json!({})).await.unwrap();
    let gp = t.cat.upsert_profile(other, "guest").await.unwrap();
    let req = Request::builder()
        .uri("/api/v1/home")
        .header(
            "authorization",
            format!("Bearer {}", t.token.as_ref().unwrap()),
        )
        .header("x-tachyon-profile", gp.0.to_string())
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        t.app.clone().oneshot(req).await.unwrap().status(),
        StatusCode::FORBIDDEN
    );
    t.finish().await;
}

fn test_png(w: u32, h: u32) -> Vec<u8> {
    let mut img = image::RgbImage::new(w, h);
    for (x, y, p) in img.enumerate_pixels_mut() {
        *p = image::Rgb([(x % 256) as u8, (y % 256) as u8, 120]);
    }
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

#[tokio::test]
async fn art_route_serves_cacheable_resized_images_and_palette() {
    let mut t = t!();
    let (_, _, movie) = t.seed().await;
    let (_, v) = t
        .call(
            "POST",
            "/auth/setup",
            Some(json!({"username": "joe", "password": "correct horse"})),
        )
        .await;
    let token = v["token"].as_str().unwrap().to_owned();
    t.token = Some(token.clone());

    let key = t.art.put(&test_png(1000, 1500)).await.unwrap();
    let url = format!("/api/v1/art/{key}");
    sqlx::query("UPDATE titles SET metadata = metadata || $2 WHERE id = $1")
        .bind(movie.0)
        .bind(json!({"poster": url, "bg": "#112233", "ink": "#FFF4E6"}))
        .execute(t.cat.pool())
        .await
        .unwrap();

    // The picked palette wins over the hashed one, and the art URL is passed through.
    let d = t.get(&format!("/titles/{}", movie.0)).await;
    assert_eq!(d["art"]["bg"], "#112233");
    assert_eq!(d["art"]["ink"], "#FFF4E6");
    assert_eq!(d["art"]["poster"], url);

    let raw = |uri: String, auth: bool, inm: Option<&str>| {
        let app = t.app.clone();
        let token = token.clone();
        let inm = inm.map(str::to_owned);
        async move {
            let mut req = Request::builder().uri(uri);
            if auth {
                req = req.header("authorization", format!("Bearer {token}"));
            }
            if let Some(i) = inm {
                req = req.header("if-none-match", i);
            }
            let res = app.oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
            let (parts, body) = res.into_parts();
            (parts, body.collect().await.unwrap().to_bytes())
        }
    };

    let (p, body) = raw(format!("/api/v1/art/{key}?w=300"), true, None).await;
    assert_eq!(p.status, StatusCode::OK);
    assert_eq!(p.headers["content-type"], "image/jpeg");
    assert_eq!(
        p.headers["cache-control"],
        "public, max-age=31536000, immutable"
    );
    let etag = p.headers["etag"].to_str().unwrap().to_owned();
    let img = image::load_from_memory(&body).unwrap();
    assert_eq!((img.width(), img.height()), (320, 480), "snapped up to 320");

    // Conditional request, and the token in the query string for <img> tags.
    let (p, body) = raw(format!("/api/v1/art/{key}?w=300"), true, Some(&etag)).await;
    assert_eq!(p.status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
    let (p, _) = raw(
        format!("/api/v1/art/{key}?w=300&token={token}"),
        false,
        None,
    )
    .await;
    assert_eq!(p.status, StatusCode::OK);
    let (p, body) = raw(format!("/api/v1/art/{key}?token={token}"), false, None).await;
    assert_eq!(
        (p.status, p.headers["content-type"].to_str().unwrap()),
        (StatusCode::OK, "image/png")
    );
    assert_eq!(
        body.len(),
        test_png(1000, 1500).len(),
        "no width serves the original"
    );

    // Auth and unknown keys.
    let (p, _) = raw(format!("/api/v1/art/{key}"), false, None).await;
    assert_eq!(p.status, StatusCode::UNAUTHORIZED);
    let (p, _) = raw(format!("/api/v1/art/{}", "0".repeat(40)), true, None).await;
    assert_eq!(p.status, StatusCode::NOT_FOUND);
    let (p, _) = raw("/api/v1/art/..%2F..%2Fetc%2Fpasswd".into(), true, None).await;
    assert_eq!(p.status, StatusCode::NOT_FOUND);

    // Status carries the metadata progress.
    let st = t.get("/status").await;
    assert_eq!(
        (st["metadataDone"].as_u64(), st["metadataTotal"].as_u64()),
        (Some(3), Some(10))
    );
    t.finish().await;
}

// ---- playback decisions ----

struct FakeBackend;

#[async_trait::async_trait]
impl tachyon_playback::Backend for FakeBackend {
    fn loopback_url(&self, source: &str, path: &str) -> String {
        format!("http://127.0.0.1:9/stream/{source}/{path}")
    }
    async fn keyframes(&self, _source: &str, _path: &str) -> Option<Vec<f64>> {
        Some((0..400).map(|i| i as f64 * 2.0).collect())
    }
    async fn list_dir(&self, _source: &str, dir: &str) -> Option<Vec<String>> {
        dir.contains("Subbed").then(|| {
            vec![
                "Subbed Film (2020).mkv".into(),
                "Subbed Film (2020).en.srt".into(),
                "poster.jpg".into(),
            ]
        })
    }
    async fn fetch(&self, _s: &str, _p: &str, _m: usize) -> anyhow::Result<bytes::Bytes> {
        Ok(bytes::Bytes::from_static(
            b"1\n00:00:01,000 --> 00:00:02,000\nhi\n",
        ))
    }
}

fn stream(idx: i32, kind: StreamKind, codec: &str) -> StreamInfo {
    StreamInfo {
        idx,
        kind,
        codec: Some(codec.into()),
        language: None,
        channels: None,
        bitrate: None,
        width: None,
        height: None,
        hdr: None,
        is_default: idx <= 1,
        pix_fmt: None,
    }
}

fn browser_profile() -> Value {
    json!({"containers": ["mp4", "webm"], "videoCodecs": ["h264"], "audioCodecs": ["aac", "opus"], "maxHeight": 1080, "hdr": false, "subtitles": ["vtt"], "hls": true})
}

#[tokio::test]
async fn play_decides_per_client_profile() {
    // a stand-in ffprobe, for the file nobody has probed yet
    let dir = std::env::temp_dir().join(format!("tachyon-api-playback-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ffprobe = dir.join("ffprobe");
    std::fs::write(
        &ffprobe,
        "#!/bin/sh\necho '{\"streams\":[{\"index\":0,\"codec_name\":\"h264\",\"codec_type\":\"video\",\"width\":1920,\"height\":1080,\"disposition\":{\"default\":1}},{\"index\":1,\"codec_name\":\"dts\",\"codec_type\":\"audio\",\"channels\":6,\"disposition\":{\"default\":1}}],\"format\":{\"format_name\":\"matroska,webm\",\"duration\":\"600.0\"}}'\n",
    )
    .unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&ffprobe, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut cfg = tachyon_playback::PlaybackConfig::new(
        tachyon_playback::ffmpeg::FfmpegConfig::software("ffmpeg"),
        ffprobe.to_string_lossy().into_owned(),
        dir.join("t"),
    );
    cfg.max_transcodes = 1;
    let pb = tachyon_playback::PlaybackService::new(cfg, Arc::new(FakeBackend));
    let mut t = match T::with(Some(pb.clone())).await {
        Some(t) => t,
        None => return,
    };
    let (_, v) = t
        .call(
            "POST",
            "/auth/setup",
            Some(json!({"username": "joe", "password": "correct horse"})),
        )
        .await;
    t.token = Some(v["token"].as_str().unwrap().to_owned());
    let c = t.cat.clone();
    let src = c
        .upsert_source("local", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let lib = c
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let add = |name: &'static str,
               file: &'static str,
               streams: Vec<StreamInfo>,
               container: &'static str| {
        let c = c.clone();
        async move {
            let m = c
                .upsert_movie(&NewTitle {
                    library_id: Some(lib),
                    ..NewTitle::new(name)
                })
                .await
                .unwrap();
            let f = c
                .upsert_file(src, file, 1_000_000, None, None, &json!({}))
                .await
                .unwrap();
            c.attach_file_to_title(f, m).await.unwrap();
            if !streams.is_empty() {
                c.record_probe(f, 600_000, container, &streams)
                    .await
                    .unwrap();
            } else {
                sqlx::query("UPDATE files SET duration_ms = 600000 WHERE id = $1")
                    .bind(f.0)
                    .execute(c.pool())
                    .await
                    .unwrap();
            }
            (m, f)
        }
    };
    let mut hevc = vec![
        stream(0, StreamKind::Video, "hevc"),
        stream(1, StreamKind::Audio, "A_AC3"),
        stream(2, StreamKind::Audio, "aac"),
        stream(3, StreamKind::Subtitle, "S_TEXT/UTF8"),
        stream(4, StreamKind::Subtitle, "hdmv_pgs_subtitle"),
    ];
    hevc[0].height = Some(1080);
    hevc[1].channels = Some(6);
    hevc[3].language = Some("eng".into());
    let (m_hevc, _) = add("Hevc Film", "movies/Hevc Film (2020).mkv", hevc, "mkv").await;
    let (m_remux, _) = add(
        "Remux Film",
        "movies/Remux Film (2020).mkv",
        vec![
            stream(0, StreamKind::Video, "h264"),
            stream(1, StreamKind::Audio, "aac"),
        ],
        "mkv",
    )
    .await;
    let (m_direct, _) = add(
        "Direct Film",
        "movies/Direct Film (2020).mp4",
        vec![
            stream(0, StreamKind::Video, "h264"),
            stream(1, StreamKind::Audio, "aac"),
        ],
        "mp4",
    )
    .await;
    let (m_subbed, _) = add(
        "Subbed Film",
        "movies/Subbed/Subbed Film (2020).mkv",
        vec![
            stream(0, StreamKind::Video, "h264"),
            stream(1, StreamKind::Audio, "aac"),
        ],
        "mkv",
    )
    .await;
    let ten_bit = |known: bool| {
        let mut v = stream(0, StreamKind::Video, "h264");
        v.pix_fmt = known.then(|| "yuv420p10le".to_string());
        vec![v, stream(1, StreamKind::Audio, "aac")]
    };
    let (m_ten, _) = add("Ten Bit", "movies/Ten Bit (2020).mkv", ten_bit(true), "mkv").await;
    let (m_named, _) = add(
        "Named Ten",
        "movies/Named Ten (2020) [1080p][Hi10P].mkv",
        ten_bit(false),
        "mkv",
    )
    .await;
    let (m_flac, _) = add(
        "Flac Film",
        "movies/Flac Film (2020).mkv",
        vec![
            stream(0, StreamKind::Video, "h264"),
            stream(1, StreamKind::Audio, "flac"),
            stream(2, StreamKind::Subtitle, "pgs"),
        ],
        "mkv",
    )
    .await;
    // 5.1 AAC in an MP4: a console plays it as it is, and downmixes it itself (dialogue 8 dB quieter)
    let surround = {
        let mut a = stream(1, StreamKind::Audio, "aac");
        a.channels = Some(6);
        vec![stream(0, StreamKind::Video, "h264"), a]
    };
    let (m_surround, f_surround) = add(
        "Surround Film",
        "movies/Surround Film (2020).mp4",
        surround,
        "mp4",
    )
    .await;
    let (m_new, f_new) = add(
        "Unprobed Film",
        "movies/Unprobed Film (2020).mkv",
        vec![],
        "mkv",
    )
    .await;

    // No body: the original behaviour, whatever the file is
    let (s, p) = t
        .call("POST", &format!("/titles/{}/play", m_hevc.0), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(p["method"], "direct");
    assert!(p["hlsUrl"].is_null());
    assert!(p["url"]
        .as_str()
        .unwrap()
        .starts_with("/stream/local/movies/Hevc%20Film"));
    assert_eq!(p["reasons"], json!([]));

    assert!(p.get("note").is_none(), "nothing is converted");

    // The Xbox: FLAC and a PGS track (the picture is copied, only the sound converted), and 10-bit H.264, known
    // from the probe or, for files probed before that was kept, from the name
    let console = json!({"containers": ["mp4", "mkv", "ts"], "videoCodecs": ["h264", "mpeg2", "hevc"], "audioCodecs": ["aac", "mp3", "pcm", "ac3"],
        "maxHeight": 2160, "hdr": true, "subtitles": ["srt", "ass", "vtt"], "hls": true, "hardwareH264Only": true});
    for (title, method, note) in [
        (m_flac, "remux", "Converting the sound: this device can't play FLAC in a video. The picture is untouched."),
        (m_ten, "transcode", "Converting this video because this device can't play 10-bit H.264 video."),
        (m_named, "transcode", "Converting this video because this device can't play 10-bit H.264 video."),
    ] {
        let (s, p) = t
            .call("POST", &format!("/titles/{}/play", title.0), Some(json!({"profile": console})))
            .await;
        assert_eq!(s, StatusCode::OK, "{p}");
        assert_eq!((p["method"].as_str().unwrap(), p["note"].as_str().unwrap()), (method, note));
        pb.stop(p["id"].as_str().unwrap()).await;
    }

    // The same file for an app that plays stereo (the default in every app): the server mixes the
    // surround down, picture copied, and tells the player the loudness that now comes out
    sqlx::query("INSERT INTO file_loudness (file_id, integrated_lufs, true_peak_db) VALUES ($1, -26.0, -3.0)")
        .bind(f_surround.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (s, p) = t
        .call(
            "POST",
            &format!("/titles/{}/play", m_surround.0),
            Some(json!({"profile": console})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(
        p["method"], "direct",
        "5.1 as it is when the app did not ask for stereo"
    );
    assert_eq!(p["loudness"]["integratedLufs"], -26.0);
    let mut stereo = console.clone();
    stereo["maxAudioChannels"] = json!(2);
    let (s, p) = t
        .call(
            "POST",
            &format!("/titles/{}/play", m_surround.0),
            Some(json!({"profile": stereo})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(p["method"], "remux", "{p}");
    assert_eq!(
        p["note"],
        "Mixing the surround sound down to stereo so voices are louder. The picture is untouched."
    );
    // measured -26 LUFS 5.1 to stereo: +5 dB (20 - 26 - 1), so the player is told -21 and asks for nothing more
    assert_eq!(p["loudness"]["integratedLufs"], -21.0, "{p}");
    pb.stop(p["id"].as_str().unwrap()).await;

    // HEVC + AC-3 for a browser: transcode, with reasons, HLS url and subtitles
    let (s, p) = t
        .call(
            "POST",
            &format!("/titles/{}/play", m_hevc.0),
            Some(json!({"profile": browser_profile()})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(p["method"], "transcode");
    let id = p["id"].as_str().unwrap();
    assert_eq!(p["hlsUrl"], format!("/api/v1/hls/{id}/master.m3u8"));
    assert_eq!(p["url"], p["hlsUrl"]);
    assert!(p["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r.as_str().unwrap().contains("video codec hevc")));
    let subs = p["subtitles"].as_array().unwrap();
    assert_eq!(
        subs.len(),
        1,
        "text subtitles only; PGS is selected by index to be burned in: {subs:?}"
    );
    assert_eq!(subs[0]["index"], 3);
    assert_eq!(subs[0]["language"], "eng");
    assert_eq!(subs[0]["codec"], "subrip");
    assert_eq!(subs[0]["external"], false);
    assert_eq!(subs[0]["url"], format!("/api/v1/subtitles/{id}/3.vtt"));
    assert_eq!(p["tracks"].as_array().unwrap().len(), 5);
    // The master playlist is served without a token (the session id is the credential)
    let res = t
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/hls/{id}/index.m3u8"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(
        body.contains("#EXT-X-PLAYLIST-TYPE:VOD") && body.contains("0.m4s"),
        "{body}"
    );

    // A second transcode is refused while the first is live
    let (s, e) = t
        .call(
            "POST",
            &format!("/titles/{}/play", m_hevc.0),
            Some(json!({"profile": browser_profile()})),
        )
        .await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "{e}");
    assert_eq!(e["error"]["code"], "unavailable");
    // ...but stopping frees the slot
    let (s, _) = t
        .call(
            "POST",
            &format!("/sessions/{id}/stop"),
            Some(json!({"positionMs": 0})),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, p) = t
        .call(
            "POST",
            &format!("/titles/{}/play", m_hevc.0),
            Some(json!({"profile": browser_profile()})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    pb.stop(p["id"].as_str().unwrap()).await;

    // MKV with H.264 + AAC: remux (the hevc session above is a transcode; this is not)
    let (s, p) = t
        .call(
            "POST",
            &format!("/titles/{}/play", m_remux.0),
            Some(json!({"profile": browser_profile()})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(p["method"], "remux");
    assert_eq!(
        p["reasons"][0],
        "container mkv is not supported by the client"
    );
    assert_eq!(p["mime"], "application/vnd.apple.mpegurl");

    // MP4 with H.264 + AAC: direct, and the same url as ever
    let (_, p) = t
        .call(
            "POST",
            &format!("/titles/{}/play", m_direct.0),
            Some(json!({"profile": browser_profile()})),
        )
        .await;
    assert_eq!(p["method"], "direct");
    assert!(p["hlsUrl"].is_null() && p["url"].as_str().unwrap().starts_with("/stream/"));

    // A client that plays MKV natively, and startMs
    let mut native = browser_profile();
    native["containers"] = json!(["mkv", "mp4"]);
    let (_, p) = t
        .call(
            "POST",
            &format!("/titles/{}/play", m_remux.0),
            Some(json!({"profile": native, "startMs": 90000})),
        )
        .await;
    assert_eq!(p["method"], "direct");
    assert_eq!(p["startMs"], 90000);

    // Switching the audio track starts a new HLS session even for a direct-playable file
    let (_, p) = t
        .call(
            "POST",
            &format!("/titles/{}/play", m_hevc.0),
            Some(json!({"profile": native_all(), "audioIndex": 2})),
        )
        .await;
    assert_eq!(p["method"], "remux", "{p}");
    assert!(p["reasons"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r.as_str().unwrap().contains("audio track 2")));

    // Burning in the PGS track for a client that can't render it
    let (_, p) = t
        .call(
            "POST",
            &format!("/titles/{}/play", m_hevc.0),
            Some(json!({"profile": native_all(), "subtitleIndex": 4})),
        )
        .await;
    assert_eq!(p["method"], "transcode", "{p}");
    assert!(p["reasons"].as_array().unwrap().iter().any(|r| r
        .as_str()
        .unwrap()
        .contains("PGS subtitles must be burned in")));
    pb.stop(p["id"].as_str().unwrap()).await;

    // Sidecar subtitle next to the file
    let (_, p) = t
        .call(
            "POST",
            &format!("/titles/{}/play", m_subbed.0),
            Some(json!({"profile": browser_profile()})),
        )
        .await;
    let subs = p["subtitles"].as_array().unwrap();
    assert_eq!(subs.len(), 1);
    assert_eq!(
        (
            subs[0]["index"].as_i64(),
            subs[0]["external"].as_bool(),
            subs[0]["language"].as_str()
        ),
        (Some(1000), Some(true), Some("eng"))
    );
    let sid = p["id"].as_str().unwrap();
    let res = t
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1/subtitles/{sid}/1000.vtt"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(
        body.starts_with("WEBVTT") && body.contains("00:00:01.000 --> 00:00:02.000"),
        "{body}"
    );

    // Never probed: probed on demand with ffprobe, and the tracks are stored for next time
    assert!(t.cat.streams(f_new).await.unwrap().is_empty());
    let (s, p) = t
        .call(
            "POST",
            &format!("/titles/{}/play", m_new.0),
            Some(json!({"profile": browser_profile()})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(
        p["method"], "remux",
        "dts audio is converted, H.264 is copied: {p}"
    );
    assert_eq!(p["tracks"].as_array().unwrap().len(), 2);
    let stored = t.cat.streams(f_new).await.unwrap();
    assert_eq!(stored.len(), 2);
    assert_eq!(stored[1].channels, Some(6));
    assert!(t
        .cat
        .files_needing_probe(10)
        .await
        .unwrap()
        .iter()
        .all(|f| f.id != f_new));

    // Garbage body
    let (s, _) = t
        .call(
            "POST",
            &format!("/titles/{}/play", m_direct.0),
            Some(json!({"profile": {"containers": 5}})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    t.finish().await;
    let _ = std::fs::remove_dir_all(&dir);
}

fn native_all() -> Value {
    json!({"containers": ["mkv", "mp4"], "videoCodecs": ["h264", "hevc"], "audioCodecs": ["aac", "ac3"], "hdr": true, "subtitles": ["vtt"], "hls": true})
}

#[tokio::test]
async fn parental_limits_and_profile_pins() {
    let mut t = t!();
    let (shows, show, movie) = t.seed().await;
    let (_, v) = t
        .call(
            "POST",
            "/auth/setup",
            Some(json!({"username": "joe", "password": "correct horse"})),
        )
        .await;
    let adult_token = v["token"].as_str().unwrap().to_owned();
    let adult = v["profiles"][0]["id"].as_str().unwrap().to_owned();
    t.token = Some(adult_token.clone());
    for (id, r) in [(movie.0, "R"), (show.0, "TV-PG")] {
        sqlx::query("UPDATE titles SET metadata = metadata || jsonb_build_object('contentRating', $2::text) WHERE id = $1").bind(id).bind(r).execute(t.cat.pool()).await.unwrap();
    }
    let user: i64 = sqlx::query_scalar("SELECT id FROM users WHERE name = 'joe'")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    let kid = t
        .cat
        .upsert_profile(tachyon_catalog::UserId(user), "kid")
        .await
        .unwrap()
        .0
        .to_string();

    // limit the kid to PG (age 8): the R film disappears, the TV-PG show stays
    let (s, _) = t
        .call(
            "PUT",
            &format!("/profiles/{kid}/rating"),
            Some(json!({"maxRating": "PG"})),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let as_kid = |path: &str| {
        Request::builder()
            .uri(format!("/api/v1{path}"))
            .header("authorization", format!("Bearer {adult_token}"))
            .header("x-tachyon-profile", kid.clone())
            .body(Body::empty())
            .unwrap()
    };
    let res = t
        .app
        .clone()
        .oneshot(as_kid("/libraries/2/titles"))
        .await
        .unwrap();
    let body: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(
        body["items"].as_array().unwrap().len(),
        0,
        "R film hidden: {body}"
    );
    let res = t
        .app
        .clone()
        .oneshot(as_kid(&format!("/libraries/{}/titles", shows.0)))
        .await
        .unwrap();
    let body: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["items"][0]["title"], "The Office");
    let res = t
        .app
        .clone()
        .oneshot(as_kid(&format!("/titles/{}", movie.0)))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND, "detail hidden too");
    let res = t
        .app
        .clone()
        .oneshot(as_kid("/search?q=matrix"))
        .await
        .unwrap();
    let body: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["items"].as_array().unwrap().len(), 0, "search too");
    // the adult still sees it
    assert_eq!(
        t.get("/libraries/2/titles").await["items"][0]["title"],
        "The Matrix"
    );

    // a PIN on the adult profile: the kid can't switch to it by header, only with the PIN
    let (s, _) = t
        .call(
            "PUT",
            &format!("/profiles/{adult}/pin"),
            Some(json!({"pin": "12"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "too short");
    let (s, _) = t
        .call(
            "PUT",
            &format!("/profiles/{adult}/pin"),
            Some(json!({"pin": "4321"})),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, me) = t.call("GET", "/auth/me", None).await;
    assert_eq!(me["profiles"][0]["hasPin"], true);
    assert_eq!(me["profiles"][1]["maxRating"], "PG");
    let (_, kv) = t
        .call("POST", "/auth/profile", Some(json!({"profileId": kid})))
        .await;
    let kid_token = kv["token"].as_str().unwrap().to_owned();
    t.token = Some(kid_token.clone());
    let req = Request::builder()
        .uri("/api/v1/home")
        .header("authorization", format!("Bearer {kid_token}"))
        .header("x-tachyon-profile", adult.clone())
        .body(Body::empty())
        .unwrap();
    let res = t.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    let (s, v) = t
        .call(
            "POST",
            "/auth/profile",
            Some(json!({"profileId": adult, "pin": "0000"})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(v["error"]["code"], "wrong_pin", "{v}");
    let (s, v) = t
        .call(
            "POST",
            "/auth/profile",
            Some(json!({"profileId": adult, "pin": "4321"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    // five more wrong PINs lock the profile, even for the right PIN, until the lock passes
    for _ in 0..5 {
        let (s, _) = t
            .call(
                "POST",
                "/auth/profile",
                Some(json!({"profileId": adult, "pin": "1111"})),
            )
            .await;
        assert_eq!(s, StatusCode::FORBIDDEN);
    }
    let (s, locked) = t
        .call(
            "POST",
            "/auth/profile",
            Some(json!({"profileId": adult, "pin": "4321"})),
        )
        .await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{locked}");
    let (s, v) = {
        tokio::time::sleep(std::time::Duration::from_millis(5200)).await;
        t.call(
            "POST",
            "/auth/profile",
            Some(json!({"profileId": adult, "pin": "4321"})),
        )
        .await
    };
    assert_eq!(s, StatusCode::OK, "after the 5 s lock: {v}");
    // the kid can't lift their own limit, even on an admin account, or change the adult PIN
    t.token = Some(kid_token.clone());
    let (s, _) = t
        .call(
            "PUT",
            &format!("/profiles/{kid}/rating"),
            Some(json!({"maxRating": null})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = t
        .call(
            "PUT",
            &format!("/profiles/{adult}/pin"),
            Some(json!({"pin": null})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    t.token = Some(v["token"].as_str().unwrap().to_owned());
    let (s, _) = t
        .call(
            "PUT",
            &format!("/profiles/{kid}/rating"),
            Some(json!({"maxRating": null})),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT, "the adult profile can");
    t.finish().await;
}

/// A stand-in OpenSubtitles: key check, search, login, download link, the file itself.
static OS_DOWNLOADS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

async fn fake_os(
    headers: axum::http::HeaderMap,
    method: axum::http::Method,
    uri: axum::http::Uri,
    body: String,
) -> (StatusCode, String) {
    let port = headers
        .get("host")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("")
        .to_string();
    if uri.path() == "/api/v1/download" && body.contains("\"file_id\":43") {
        return (
            StatusCode::NOT_ACCEPTABLE,
            json!({"message": "You have downloaded your allowed 20 subtitles for 24h.Your quota will be renewed in 00 hours and 59 minutes (2099-01-01 23:59:59 UTC)"}).to_string(),
        );
    }
    if uri.path() == "/api/v1/download" {
        OS_DOWNLOADS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    if uri.path() == "/files/sub.srt" {
        return (
            StatusCode::OK,
            "1\n00:00:01,000 --> 00:00:02,500\nHello there\n".into(),
        );
    }
    if headers.get("api-key").and_then(|v| v.to_str().ok()) != Some("osk") {
        return (
            StatusCode::FORBIDDEN,
            json!({"message": "bad key"}).to_string(),
        );
    }
    let v = match (method.as_str(), uri.path()) {
        ("GET", "/api/v1/subtitles") => {
            let q = uri.query().unwrap_or("");
            assert_eq!(
                q, "languages=en&query=Subtitle+Film",
                "parameters sorted, the title name when no ids"
            );
            json!({"data": [{"attributes": {"language": "en", "release": "Subtitle.Film.1080p", "download_count": 12, "files": [{"file_id": 42}]}}]})
        }
        ("POST", "/api/v1/login") => {
            assert!(body.contains("\"username\":\"me\""));
            json!({"token": "jwt"})
        }
        ("POST", "/api/v1/download") => {
            assert_eq!(
                headers.get("authorization").and_then(|v| v.to_str().ok()),
                Some("Bearer jwt")
            );
            json!({"link": format!("http://{port}/files/sub.srt"), "file_name": "Subtitle.Film.1080p.srt", "remaining": 19})
        }
        _ => return (StatusCode::NOT_FOUND, "{}".into()),
    };
    (StatusCode::OK, v.to_string())
}

#[tokio::test]
async fn opensubtitles_search_and_download_become_tracks() {
    let dir = std::env::temp_dir().join(format!("tachyon-api-os-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = tachyon_playback::PlaybackConfig::new(
        tachyon_playback::ffmpeg::FfmpegConfig::software("ffmpeg"),
        "ffprobe".into(),
        dir.join("t"),
    );
    let pb = tachyon_playback::PlaybackService::new(cfg, Arc::new(FakeBackend));
    let mut t = match T::with(Some(pb.clone())).await {
        Some(t) => t,
        None => return,
    };
    let (_, v) = t
        .call(
            "POST",
            "/auth/setup",
            Some(json!({"username": "joe", "password": "correct horse"})),
        )
        .await;
    t.token = Some(v["token"].as_str().unwrap().to_owned());
    let c = t.cat.clone();
    let src = c
        .upsert_source("local", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let lib = c
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let m = c
        .upsert_movie(&NewTitle {
            library_id: Some(lib),
            ..NewTitle::new("Subtitle Film")
        })
        .await
        .unwrap();
    let f = c
        .upsert_file(
            src,
            "movies/Subtitle Film.mp4",
            1_000,
            None,
            None,
            &json!({}),
        )
        .await
        .unwrap();
    c.attach_file_to_title(f, m).await.unwrap();
    c.record_probe(
        f,
        600_000,
        "mp4",
        &[
            stream(0, StreamKind::Video, "h264"),
            stream(1, StreamKind::Audio, "aac"),
        ],
    )
    .await
    .unwrap();

    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(l, axum::Router::new().fallback(fake_os))
            .await
            .unwrap()
    });

    // a server that never set subtitles up offers none
    assert_eq!(
        t.call("GET", &format!("/titles/{}/subtitles/search", m.0), None)
            .await
            .0,
        StatusCode::NOT_FOUND,
        "nothing set up"
    );
    // Gestdown switched on needs nothing else; it is television only, so a film asks nobody
    let (s, _) = t
        .call(
            "PUT",
            "/admin/subtitles/config",
            Some(json!({"gestdown": {"enabled": true}})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let v = t.get(&format!("/titles/{}/subtitles/search", m.0)).await;
    assert_eq!(v["items"], json!([]));
    let (s, _) = t
        .call(
            "PUT",
            "/admin/subtitles/config",
            Some(json!({"gestdown": {"enabled": false}})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        t.call("GET", &format!("/titles/{}/subtitles/search", m.0), None)
            .await
            .0,
        StatusCode::NOT_FOUND,
        "off with every provider off"
    );
    let (s, v) = t.call("PUT", "/admin/subtitles/config", Some(json!({"enabled": true, "apiKey": "osk", "username": "me", "password": "pw", "baseUrl": base}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (v["hasKey"].as_bool(), v["hasPassword"].as_bool()),
        (Some(true), Some(true))
    );
    assert!(!v.to_string().contains("osk") && !v.to_string().contains("\"pw\""));

    let (s, hits) = t
        .call(
            "GET",
            &format!("/titles/{}/subtitles/search?lang=en", m.0),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{hits}");
    assert_eq!(hits["items"][0]["osFileId"], 42);
    let (s, d) = t
        .call(
            "POST",
            &format!("/titles/{}/subtitles/download", m.0),
            Some(json!({"osFileId": 42, "language": "en"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{d}");
    assert_eq!(d["remaining"], 19);

    // The same subtitle again (a second press, another profile) is kept already: no second
    // download from OpenSubtitles.
    let (s, d) = t
        .call(
            "POST",
            &format!("/titles/{}/subtitles/download", m.0),
            Some(json!({"osFileId": 42, "language": "en"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{d}");
    assert_eq!(OS_DOWNLOADS.load(std::sync::atomic::Ordering::SeqCst), 1);
    // A subtitle that is not kept hits the daily limit: a plain answer with the reset time, and
    // OpenSubtitles is not asked again meanwhile.
    for _ in 0..2 {
        let (s, d) = t
            .call(
                "POST",
                &format!("/titles/{}/subtitles/download", m.0),
                Some(json!({"osFileId": 43, "language": "en"})),
            )
            .await;
        assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "{d}");
        assert!(
            d["error"]["message"]
                .as_str()
                .unwrap()
                .starts_with("Daily subtitle limit reached; subtitles you've already found still work. Try again after 23:59 UTC"),
            "{d}"
        );
    }
    // ...while what is kept still works
    let (s, _) = t
        .call(
            "POST",
            &format!("/titles/{}/subtitles/download", m.0),
            Some(json!({"osFileId": 42, "language": "en"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);

    // The download is a track of the file from now on.
    let (s, p) = t
        .call("POST", &format!("/titles/{}/play", m.0), Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    let sub = p["subtitles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["index"] == 2000)
        .expect("downloaded track listed")
        .clone();
    assert_eq!(
        (sub["language"].as_str(), sub["external"].as_bool()),
        (Some("en"), Some(true))
    );
    let res = t
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri(sub["url"].as_str().unwrap())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let vtt =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(
        vtt.starts_with("WEBVTT")
            && vtt.contains("00:00:01.000 --> 00:00:02.500")
            && vtt.contains("Hello there"),
        "{vtt}"
    );
    t.finish().await;
}

/// Stand-ins for SubDL, Gestdown and SubSource in one server. Counts what was asked.
static OTHER_ASKED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn one_file_zip(name: &str, text: &str) -> Vec<u8> {
    use std::io::Write;
    let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    w.start_file(name, zip::write::SimpleFileOptions::default())
        .unwrap();
    w.write_all(text.as_bytes()).unwrap();
    w.finish().unwrap().into_inner()
}

async fn fake_others(
    headers: axum::http::HeaderMap,
    uri: axum::http::Uri,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let path = uri.path().to_string();
    let q = uri.query().unwrap_or("").to_string();
    OTHER_ASKED.lock().unwrap().push(path.clone());
    let subsource_key = headers.get("x-api-key").and_then(|v| v.to_str().ok());
    let srt = "1\n00:00:01,000 --> 00:00:02,500\nFrom the archive\n";
    match path.as_str() {
        "/api/v1/subtitles" => {
            assert!(
                q.contains("api_key=test-subdl-key") && q.contains("type=tv"),
                "{q}"
            );
            assert!(q.contains("tmdb_id=2316"), "{q}");
            if !q.contains("episode_number=2") {
                return axum::Json(json!({"status": false, "error": "can't find movie or tv"}))
                    .into_response();
            }
            axum::Json(json!({"status": true, "subtitles": [
                {"release_name": "The.Office.S01E02.WEB-DL-NTb", "language": "EN", "hi": false,
                 "url": "/subtitle/111-222.zip?api_key=test-subdl-key"},
                {"release_name": "The.Office.S01E02.HDTV", "language": "EN", "hi": false,
                 "url": "/subtitle/333-444.zip?api_key=test-subdl-key"}
            ]}))
            .into_response()
        }
        "/subtitle/111-222.zip" | "/subtitle/333-444.zip" => {
            assert_eq!(q, "api_key=test-subdl-key");
            one_file_zip("The.Office.S01E02.srt", srt).into_response()
        }
        "/shows/external/tvdb/73244" => {
            axum::Json(json!({"shows": [{"id": "abc", "name": "The Office", "tvDbId": 73244}]}))
                .into_response()
        }
        "/subtitles/download/g-3" => srt.into_response(),
        "/subtitles/get/abc/1/3/eng" => axum::Json(json!({"matchingSubtitles": [
            {"version": "NTb", "downloadUri": "/subtitles/download/g-3", "downloadCount": 4}
        ]}))
        .into_response(),
        "/subtitles/get/abc/1/2/eng" => axum::Json(json!({"matchingSubtitles": [
            {"version": "HDTV", "completed": true, "hearingImpaired": false,
             "downloadUri": "/subtitles/download/g-1", "downloadCount": 9}
        ]}))
        .into_response(),
        // SubSource is busy
        "/api/v1/movies/search" => {
            assert_eq!(subsource_key, Some("test-subsource-key"));
            (
                StatusCode::TOO_MANY_REQUESTS,
                [("retry-after", "3600")],
                "slow down",
            )
                .into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

#[tokio::test]
async fn subtitles_from_several_providers_make_one_list() {
    let dir = std::env::temp_dir().join(format!("tachyon-api-subs-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = tachyon_playback::PlaybackConfig::new(
        tachyon_playback::ffmpeg::FfmpegConfig::software("ffmpeg"),
        "ffprobe".into(),
        dir.join("t"),
    );
    let pb = tachyon_playback::PlaybackService::new(cfg, Arc::new(FakeBackend));
    let mut t = match T::with(Some(pb.clone())).await {
        Some(t) => t,
        None => return,
    };
    let (_, show, _) = t.seed().await;
    let (_, v) = t
        .call(
            "POST",
            "/auth/setup",
            Some(json!({"username": "joe", "password": "correct horse"})),
        )
        .await;
    t.token = Some(v["token"].as_str().unwrap().to_owned());
    sqlx::query("UPDATE titles SET tmdb_id = 2316, tvdb_id = 73244 WHERE id = $1")
        .bind(show.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    let ep: i64 = sqlx::query_scalar("SELECT id FROM titles WHERE name = 'Episode 1.2'")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();

    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(l, axum::Router::new().fallback(fake_others))
            .await
            .unwrap()
    });
    let (s, v) = t
        .call(
            "PUT",
            "/admin/subtitles/config",
            Some(json!({
                "subdl": {"apiKey": "test-subdl-key", "baseUrl": base},
                "gestdown": {"enabled": true, "baseUrl": base},
                "subsource": {"apiKey": "test-subsource-key", "baseUrl": base},
            })),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let cfg = t.get("/admin/subtitles/config").await;
    assert_eq!(cfg["subdl"], json!({"enabled": true, "hasKey": true}));
    assert_eq!(cfg["gestdown"], json!({"enabled": true}));
    assert_eq!(cfg["subsource"], json!({"enabled": true, "hasKey": true}));
    assert!(!cfg.to_string().contains("test-sub"), "{cfg}");
    assert_eq!(t.get("/subtitles/status").await["enabled"], true);

    // one list, each saying where it came from; the busy provider is left out, and not asked
    // again until its time is up
    let search = format!("/titles/{ep}/subtitles/search?lang=en");
    let v = t.get(&search).await;
    let v2 = t.get(&search).await;
    assert_eq!(v, v2);
    assert!(!v.to_string().contains("test-sub"), "{v}");
    let items = v["items"].as_array().unwrap();
    let from: Vec<&str> = items
        .iter()
        .map(|i| i["provider"].as_str().unwrap())
        .collect();
    // Gestdown's has a download count; SubDL gives none, so it sits in the middle
    // Gestdown's has a download count; SubDL gives none, so it sits in the middle, and its copy
    // of the release Gestdown has is not listed twice
    assert_eq!(from, ["Gestdown", "SubDL"], "{v}");
    let count = |p: &str| {
        OTHER_ASKED
            .lock()
            .unwrap()
            .iter()
            .filter(|a| *a == p)
            .count()
    };
    assert_eq!(count("/api/v1/movies/search"), 1);

    // an app that knows nothing about providers downloads by the number alone
    let hit = items.iter().find(|i| i["provider"] == "SubDL").unwrap();
    assert!(hit["osFileId"].as_i64().unwrap() < 0);
    let body = json!({"osFileId": hit["osFileId"], "language": "en"});
    for _ in 0..2 {
        let (s, d) = t
            .call(
                "POST",
                &format!("/titles/{ep}/subtitles/download"),
                Some(body.clone()),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{d}");
        assert_eq!(d["remaining"], Value::Null);
    }
    let zips = OTHER_ASKED
        .lock()
        .unwrap()
        .iter()
        .filter(|a| a.ends_with(".zip"))
        .count();
    assert_eq!(zips, 1, "the second time it was kept already");
    let (s, d) = t
        .call(
            "POST",
            &format!("/titles/{ep}/subtitles/download"),
            Some(json!({"osFileId": -12345, "language": "en"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{d}");
    let path: String = sqlx::query_scalar("SELECT path FROM file_quality WHERE title_id = $1")
        .bind(ep)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    let kept = pb.downloaded("webdav", &path).await;
    assert_eq!(kept.len(), 1, "{kept:?}");
    let vtt = std::fs::read_to_string(&kept[0].0).unwrap();
    assert!(vtt.contains("From the archive"), "{vtt}");

    // "always show subtitles": playing an episode with none fetches the top of the list
    let next: i64 = sqlx::query_scalar("SELECT id FROM titles WHERE name = 'Episode 1.3'")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    let (s, v) = t
        .call(
            "PUT",
            "/preferences",
            Some(json!({"autoSubtitles": true, "subtitleLanguage": "en"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let next_path: String = sqlx::query_scalar("SELECT path FROM file_quality WHERE title_id = $1")
        .bind(next)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    t.call("POST", &format!("/titles/{next}/play"), Some(json!({})))
        .await;
    let mut got = Vec::new();
    for _ in 0..100 {
        got = pb.downloaded("webdav", &next_path).await;
        if !got.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(got.len(), 1, "{got:?}");
    t.finish().await;
    let _ = std::fs::remove_dir_all(&dir);
}
