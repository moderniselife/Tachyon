//! End-to-end tests of the v1 routes against a real Postgres (`TACHYON_TEST_DATABASE_URL`,
//! same convention as the catalog tests: skipped with a note when unset or unreachable).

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
use tachyon_metadata::ArtStore;
use tower::ServiceExt;

static N: AtomicU32 = AtomicU32::new(0);

struct Hooks;
impl MediaHooks for Hooks {
    fn is_ready(&self, _source: &str, path: &str) -> bool {
        path.contains("E01") || path.contains("E02")
    }

    fn metadata_progress(&self) -> Option<(u64, u64)> {
        Some((3, 10))
    }
}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: Option<String>,
    art: ArtStore,
    _art_dir: tempfile::TempDir,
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
        let admin = match PgPoolOptions::new().max_connections(2).connect_with(opts.clone()).await {
            Ok(p) => p,
            Err(e) => {
                eprintln!("SKIP: {e}");
                return None;
            }
        };
        let name = format!("tachyon_api_{}_{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst));
        sqlx::query(&format!("CREATE DATABASE {name}")).execute(&admin).await.unwrap();
        let pool = PgPoolOptions::new().max_connections(8).connect_with(opts.database(&name)).await.unwrap();
        let cat = Catalog::from_pool(pool);
        cat.migrate().await.unwrap();
        let art_dir = tempfile::tempdir().unwrap();
        let art = ArtStore::new(art_dir.path()).unwrap();
        let state = ApiState::new(cat.clone(), Tokens::new(b"test-key".to_vec(), 3600), Arc::new(Hooks)).with_art(art.clone());
        let app = Router::new().nest("/api/v1", router(state));
        Some(Self { app, cat, admin, name, token: None, art, _art_dir: art_dir })
    }

    async fn finish(self) {
        self.cat.pool().close().await;
        let _ = sqlx::query(&format!("DROP DATABASE IF EXISTS {} WITH (FORCE)", self.name)).execute(&self.admin).await;
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(format!("/api/v1{path}"));
        if let Some(t) = &self.token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        let req = match body {
            Some(b) => req.header("content-type", "application/json").body(Body::from(b.to_string())).unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let v = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) };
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
        let src = c.upsert_source("webdav", SourceKind::Http, &json!({})).await.unwrap();
        let shows = c.upsert_library("Shows", LibraryKind::Shows, &json!({})).await.unwrap();
        let movies = c.upsert_library("Movies", LibraryKind::Movies, &json!({})).await.unwrap();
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
            let season = c.upsert_season(show, s, &NewTitle::new(format!("Season {s}"))).await.unwrap();
            for e in 1..=3 {
                let ep = c.upsert_episode(season, e, &NewTitle::new(format!("Episode {s}.{e}"))).await.unwrap();
                let path = format!("shows/The Office/Season {s}/The.Office.S0{s}E0{e}.mkv");
                let f = c.upsert_file(src, &path, 1_000_000 * e as i64, None, None, &json!({})).await.unwrap();
                c.attach_file_to_title(f, ep).await.unwrap();
                sqlx::query("UPDATE files SET duration_ms = 1320000 WHERE id = $1").bind(f.0).execute(c.pool()).await.unwrap();
            }
        }
        let movie = c.upsert_movie(&NewTitle { library_id: Some(movies), year: Some(1999), ..NewTitle::new("The Matrix") }).await.unwrap();
        let f = c.upsert_file(src, "movies/The Matrix (1999).mp4", 5_000_000, None, None, &json!({})).await.unwrap();
        c.attach_file_to_title(f, movie).await.unwrap();
        sqlx::query("UPDATE files SET duration_ms = 8160000 WHERE id = $1").bind(f.0).execute(c.pool()).await.unwrap();
        // A movie with no files must not be listed.
        c.upsert_movie(&NewTitle { library_id: Some(movies), ..NewTitle::new("Ghost Film") }).await.unwrap();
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
    let (s, _) = t.call("POST", "/auth/setup", Some(json!({"username": "joe", "password": "short"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) = t.call("POST", "/auth/setup", Some(json!({"username": "joe", "password": "correct horse"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["user"]["admin"], true);
    assert_eq!(v["profiles"][0]["name"], "joe");
    let (s, _) = t.call("POST", "/auth/setup", Some(json!({"username": "x", "password": "another one"}))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = t.call("POST", "/auth/login", Some(json!({"username": "joe", "password": "wrong pass"}))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = t.call("POST", "/auth/login", Some(json!({"username": "nobody", "password": "wrong pass"}))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, v) = t.call("POST", "/auth/login", Some(json!({"username": "JOE", "password": "correct horse"}))).await;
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
async fn browse_play_and_resume() {
    let mut t = t!();
    let (shows, show, movie) = t.seed().await;
    let (_, v) = t.call("POST", "/auth/setup", Some(json!({"username": "joe", "password": "correct horse"}))).await;
    t.token = Some(v["token"].as_str().unwrap().to_owned());

    let libs = t.get("/libraries").await;
    assert_eq!(libs.as_array().unwrap().len(), 2);
    assert_eq!(libs[1]["count"], 2, "ghost film still counted in the library total");

    let page = t.get("/libraries/2/titles").await;
    let names: Vec<&str> = page["items"].as_array().unwrap().iter().map(|i| i["title"].as_str().unwrap()).collect();
    assert_eq!(names, ["The Matrix"], "no-file titles are hidden");
    assert_eq!(page["items"][0]["meta"], "1999 · 2h 16m");
    assert!(page["nextCursor"].is_null());

    let page = t.get(&format!("/libraries/{}/titles?limit=1", shows.0)).await;
    assert_eq!(page["items"][0]["title"], "The Office");
    assert_eq!(page["items"][0]["meta"], "6 eps");
    assert_eq!(page["items"][0]["badge"], "new-series", "added just now");
    assert!(page["items"][0]["art"]["bg"].as_str().unwrap().starts_with('#'));
    let (s, _) = t.call("GET", "/libraries/1/titles?filter=nope", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    for f in ["unwatched", "in-progress", "binge-ready", "returning"] {
        t.get(&format!("/libraries/1/titles?filter={f}&sort=title")).await;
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
    let (s, p) = t.call("POST", &format!("/titles/{}/play", show.0), None).await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(p["title"]["code"], "S01 E01");
    assert_eq!(p["next"]["code"], "S01 E02");
    assert_eq!(p["container"], "mkv");
    assert_eq!(p["startMs"], 0);
    assert!(p["url"].as_str().unwrap().starts_with("/stream/webdav/shows/The%20Office/"));
    assert!(p["url"].as_str().unwrap().contains("?token="));
    let sid = p["id"].as_str().unwrap().to_owned();

    let (s, _) = t.call("POST", &format!("/sessions/{sid}/progress"), Some(json!({"positionMs": 600000}))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = t.call("POST", &format!("/sessions/{sid}/stop"), Some(json!({"positionMs": 610000}))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = t.call("POST", &format!("/sessions/{sid}/progress"), Some(json!({"positionMs": 1}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "stopped sessions are gone");

    // Home: continue watching shows S01E01 at 610s, hero is the show.
    let home = t.get("/home").await;
    assert_eq!(home["hero"]["title"], "The Office");
    assert_eq!(home["hero"]["next"]["code"], "S01 E01");
    assert_eq!(home["hero"]["next"]["positionMs"], 610000);
    assert_eq!(home["hero"]["overview"], "Paper company.");
    assert_eq!(home["rows"][0]["id"], "continue");
    let prog = home["rows"][0]["items"][0]["progress"].as_f64().unwrap();
    assert!((prog - 610.0 / 1320.0).abs() < 1e-6);
    assert_eq!(home["rows"].as_array().unwrap().len(), 3, "continue + 2 recently added");

    // Resume picks up the position; finishing marks watched and moves on to E02.
    let (_, p) = t.call("POST", &format!("/titles/{}/play", show.0), None).await;
    assert_eq!(p["startMs"], 610000);
    let sid = p["id"].as_str().unwrap().to_owned();
    t.call("POST", &format!("/sessions/{sid}/stop"), Some(json!({"positionMs": 1300000}))).await;
    let next = t.get(&format!("/titles/{}/next", show.0)).await;
    assert_eq!(next["code"], "S01 E02");
    let home = t.get("/home").await;
    assert_eq!(home["rows"][0]["items"][0]["code"], "S01 E02", "up next after a finished episode");

    // Watched / unwatched for a whole show.
    let (s, _) = t.call("POST", &format!("/titles/{}/watched", show.0), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let eps = t.get(&format!("/titles/{season1}/children")).await;
    assert!(eps.as_array().unwrap().iter().all(|e| e["watched"] == true));
    let unwatched = t.get(&format!("/libraries/{}/titles?filter=unwatched", shows.0)).await;
    assert_eq!(unwatched["items"].as_array().unwrap().len(), 0);
    t.call("DELETE", &format!("/titles/{}/watched", show.0), None).await;
    let unwatched = t.get(&format!("/libraries/{}/titles?filter=unwatched", shows.0)).await;
    assert_eq!(unwatched["items"].as_array().unwrap().len(), 1, "unmarked: unwatched again");

    // Movie play + search + status + 404s.
    let (_, p) = t.call("POST", &format!("/titles/{}/play", movie.0), None).await;
    assert_eq!(p["mime"], "video/mp4");
    assert!(p["next"].is_null());
    let hits = t.get("/search?q=matrx").await;
    assert_eq!(hits["items"][0]["title"], "The Matrix");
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
        .header("authorization", format!("Bearer {}", t.token.as_ref().unwrap()))
        .header("x-tachyon-profile", gp.0.to_string())
        .body(Body::empty())
        .unwrap();
    assert_eq!(t.app.clone().oneshot(req).await.unwrap().status(), StatusCode::FORBIDDEN);
    t.finish().await;
}

fn test_png(w: u32, h: u32) -> Vec<u8> {
    let mut img = image::RgbImage::new(w, h);
    for (x, y, p) in img.enumerate_pixels_mut() {
        *p = image::Rgb([(x % 256) as u8, (y % 256) as u8, 120]);
    }
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    out
}

#[tokio::test]
async fn art_route_serves_cacheable_resized_images_and_palette() {
    let mut t = t!();
    let (_, _, movie) = t.seed().await;
    let (_, v) = t.call("POST", "/auth/setup", Some(json!({"username": "joe", "password": "correct horse"}))).await;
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
    assert_eq!(p.headers["cache-control"], "public, max-age=31536000, immutable");
    let etag = p.headers["etag"].to_str().unwrap().to_owned();
    let img = image::load_from_memory(&body).unwrap();
    assert_eq!((img.width(), img.height()), (320, 480), "snapped up to 320");

    // Conditional request, and the token in the query string for <img> tags.
    let (p, body) = raw(format!("/api/v1/art/{key}?w=300"), true, Some(&etag)).await;
    assert_eq!(p.status, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
    let (p, _) = raw(format!("/api/v1/art/{key}?w=300&token={token}"), false, None).await;
    assert_eq!(p.status, StatusCode::OK);
    let (p, body) = raw(format!("/api/v1/art/{key}?token={token}"), false, None).await;
    assert_eq!((p.status, p.headers["content-type"].to_str().unwrap()), (StatusCode::OK, "image/png"));
    assert_eq!(body.len(), test_png(1000, 1500).len(), "no width serves the original");

    // Auth and unknown keys.
    let (p, _) = raw(format!("/api/v1/art/{key}"), false, None).await;
    assert_eq!(p.status, StatusCode::UNAUTHORIZED);
    let (p, _) = raw(format!("/api/v1/art/{}", "0".repeat(40)), true, None).await;
    assert_eq!(p.status, StatusCode::NOT_FOUND);
    let (p, _) = raw("/api/v1/art/..%2F..%2Fetc%2Fpasswd".into(), true, None).await;
    assert_eq!(p.status, StatusCode::NOT_FOUND);

    // Status carries the metadata progress.
    let st = t.get("/status").await;
    assert_eq!((st["metadataDone"].as_u64(), st["metadataTotal"].as_u64()), (Some(3), Some(10)));
    t.finish().await;
}
