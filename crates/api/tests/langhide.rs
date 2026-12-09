//! Hiding titles that aren't in the owner's languages: the flags, what disappears, what counts as
//! missing, and unhiding when an English copy arrives. Mock TMDB and a real Postgres
//! (`TACHYON_TEST_DATABASE_URL`; skipped with a note when unset or unreachable).

use std::collections::HashMap;
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{Request, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::{auth::Tokens, router, ApiState, MediaHooks};
use tachyon_catalog::*;
use tachyon_metadata::{ArtStore, Enricher, TmdbClient};
use tower::ServiceExt;

static N: AtomicU32 = AtomicU32::new(0);

struct Hooks;
impl MediaHooks for Hooks {
    fn is_ready(&self, _source: &str, _path: &str) -> bool {
        false
    }
}

// ---- mock TMDB: show 900 has S1 and S2 aired, S3 with one aired and one future episode ------

fn ep(season: i32, n: i32, date: &str) -> Value {
    json!({"episode_number": n, "season_number": season, "name": format!("S{season}E{n}"), "air_date": date, "still_path": format!("/still{season}{n}.jpg")})
}

async fn mock_tv(State(hits): State<Arc<AtomicU32>>, Path(id): Path<i64>, Query(q): Query<HashMap<String, String>>) -> Response {
    if q.get("api_key").map(String::as_str) != Some("key") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if id != 900 {
        return StatusCode::NOT_FOUND.into_response();
    }
    hits.fetch_add(1, Ordering::SeqCst);
    Json(json!({"id": 900, "name": "Lost Show", "overview": "x", "first_air_date": "2000-01-01", "poster_path": "/p.jpg",
                "seasons": [{"season_number": 0, "episode_count": 1, "name": "Specials", "air_date": "1999-01-01"},
                            {"season_number": 1, "episode_count": 2, "name": "One", "air_date": "2000-01-01"},
                            {"season_number": 2, "episode_count": 2, "name": "Two", "air_date": "2001-01-01"},
                            {"season_number": 3, "episode_count": 2, "name": "Three", "air_date": "2002-01-01"}]}))
    .into_response()
}

async fn mock_season(Path((id, n)): Path<(i64, i32)>, Query(q): Query<HashMap<String, String>>) -> Response {
    if q.get("api_key").map(String::as_str) != Some("key") || id != 900 {
        return StatusCode::NOT_FOUND.into_response();
    }
    let eps = match n {
        1 => vec![ep(1, 1, "2000-01-01"), ep(1, 2, "2000-01-08")],
        2 => vec![ep(2, 1, "2001-01-01"), ep(2, 2, "2001-01-08")],
        3 => vec![ep(3, 1, "2002-01-01"), ep(3, 2, "2999-01-01")],
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    Json(json!({"season_number": n, "name": format!("Season {n}"), "episodes": eps})).into_response()
}

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: String,
    /// TMDB show lookups made by this test's server (tests run in parallel).
    #[allow(dead_code)]
    tv_hits: Arc<AtomicU32>,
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
        let name = format!("tachyon_langhide_{}_{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst));
        sqlx::query(&format!("CREATE DATABASE {name}")).execute(&admin).await.unwrap();
        let pool = PgPoolOptions::new().max_connections(8).connect_with(opts.database(&name)).await.unwrap();
        let cat = Catalog::from_pool(pool);
        cat.migrate().await.unwrap();
        let art_dir = tempfile::tempdir().unwrap();
        let art = ArtStore::new(art_dir.path()).unwrap();
        let tv_hits = Arc::new(AtomicU32::new(0));
        let base = serve(Router::new().route("/3/tv/:id", get(mock_tv)).route("/3/tv/:id/season/:n", get(mock_season)).with_state(tv_hits.clone())).await;
        let tmdb = TmdbClient::new("key", Some(&format!("{base}/3")), Some(&format!("{base}/t/p"))).unwrap();
        let e = Enricher::new(cat.pool().clone(), tmdb, art.clone());
        let state = ApiState::new(cat.clone(), Tokens::new(b"test-key".to_vec(), 3600), Arc::new(Hooks)).with_art(art).with_enricher(e);
        let mut t = Self { app: Router::new().nest("/api/v1", router(state)), cat, admin, name, token: String::new(), tv_hits, _art_dir: art_dir };
        let (_, v) = t.call("POST", "/auth/setup", Some(json!({"username": "joe", "password": "correct horse"}))).await;
        t.token = v["token"].as_str().unwrap().to_owned();
        Some(t)
    }

    async fn finish(self) {
        self.cat.pool().close().await;
        let _ = sqlx::query(&format!("DROP DATABASE IF EXISTS {} WITH (FORCE)", self.name)).execute(&self.admin).await;
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.call_h(method, path, body, false).await
    }

    /// `show_hidden`: ask to see titles hidden for their language (an admin's "Show hidden languages").
    async fn call_h(&self, method: &str, path: &str, body: Option<Value>, show_hidden: bool) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(format!("/api/v1{path}"));
        if show_hidden {
            req = req.header("x-tachyon-show-hidden", "1");
        }
        if !self.token.is_empty() {
            req = req.header("authorization", format!("Bearer {}", self.token));
        }
        let req = match body {
            Some(b) => req.header("content-type", "application/json").body(Body::from(b.to_string())).unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (status, if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap_or(Value::Null) })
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

    async fn put_ok(&self, path: &str, body: Value) -> Value {
        let (s, v) = self.call("PUT", path, Some(body)).await;
        assert_eq!(s, StatusCode::OK, "PUT {path}: {v}");
        v
    }

    async fn library(&self, name: &str, kind: LibraryKind) -> LibraryId {
        self.cat.upsert_library(name, kind, &json!({})).await.unwrap()
    }

    /// A file with audio tracks in `langs` (stored as given) attached to a title.
    async fn file(&self, src: SourceId, path: &str, title: TitleId, langs: &[&str], release: Value) -> FileId {
        let f = self.cat.upsert_file(src, path, 1_000_000, None, None, &release).await.unwrap();
        self.cat.attach_file_to_title(f, title).await.unwrap();
        let streams: Vec<StreamInfo> = langs
            .iter()
            .enumerate()
            .map(|(i, l)| StreamInfo { idx: i as i32, kind: StreamKind::Audio, codec: Some("aac".into()), language: Some((*l).into()), channels: Some(2), bitrate: None, width: None, height: None, hdr: None, is_default: i == 0 })
            .collect();
        self.cat.record_probe(f, 60_000, "mkv", &streams).await.unwrap();
        f
    }

    async fn movie(&self, lib: LibraryId, name: &str, langs: &[&str]) -> TitleId {
        let src = self.cat.upsert_source("near", SourceKind::Local, &json!({})).await.unwrap();
        let m = self.cat.upsert_movie(&NewTitle { library_id: Some(lib), year: Some(2020), ..NewTitle::new(name) }).await.unwrap();
        self.file(src, &format!("/m/{name}.mkv"), m, langs, json!({})).await;
        m
    }

    async fn judge(&self) {
        tachyon_api::langhide::apply(self.cat.pool()).await.unwrap();
    }

    async fn names(&self, lib: LibraryId, show_hidden: bool) -> Vec<String> {
        let (s, v) = self.call_h("GET", &format!("/libraries/{}/titles", lib.0), None, show_hidden).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let mut n: Vec<String> = v["items"].as_array().unwrap().iter().map(|i| i["title"].as_str().unwrap().to_string()).collect();
        n.sort();
        n
    }

    async fn counts(&self) -> Value {
        self.get("/admin/language-hiding").await["counts"].clone()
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

/// Movies: German-only, English, MULTi with English, unlabelled. Show 900: S1E1 German, S1E2 English, S2E1 German.
async fn seed(t: &T) -> (LibraryId, LibraryId, TitleId, TitleId) {
    let movies = t.library("Movies", LibraryKind::Movies).await;
    let shows = t.library("Shows", LibraryKind::Shows).await;
    let hallo = t.movie(movies, "Hallo Movie", &["ger"]).await;
    t.movie(movies, "Fine Film", &["eng"]).await;
    t.movie(movies, "Multi Film", &["ger", "eng"]).await;
    t.movie(movies, "Mystery Film", &["und"]).await;
    let show = t.cat.upsert_show(&NewTitle { library_id: Some(shows), year: Some(2000), tmdb_id: Some(900), ..NewTitle::new("Lost Show") }).await.unwrap();
    let src = t.cat.upsert_source("near", SourceKind::Local, &json!({})).await.unwrap();
    for (s, e, lang) in [(1, 1, "ger"), (1, 2, "eng"), (2, 1, "ger")] {
        let season = t.cat.upsert_season(show, s, &NewTitle::new("")).await.unwrap();
        let ep = t.cat.upsert_episode(season, e, &NewTitle::new(format!("E{e}"))).await.unwrap();
        t.file(src, &format!("/x/s{s}e{e}.mkv"), ep, &[lang], json!({})).await;
    }
    (movies, shows, hallo, show)
}

#[tokio::test]
async fn off_by_default_then_hides_foreign_titles_everywhere() {
    let t = t!();
    let (movies, shows, hallo, show) = seed(&t).await;
    let cfg = t.get("/admin/language-hiding").await;
    assert_eq!((cfg["enabled"].clone(), cfg["anime"].clone(), cfg["preferred"].clone()), (json!(false), json!("any"), json!(["en"])));
    t.judge().await;
    assert_eq!(t.names(movies, false).await, ["Fine Film", "Hallo Movie", "Multi Film", "Mystery Film"], "nothing is hidden until the owner turns it on");

    let cfg = t.put_ok("/admin/language-hiding", json!({"enabled": true})).await;
    assert_eq!(cfg["enabled"], true);
    t.judge().await;
    // Library, search and the title page lose the German movie; MULTi with English and unknown audio stay.
    assert_eq!(t.names(movies, false).await, ["Fine Film", "Multi Film", "Mystery Film"]);
    assert_eq!(t.names(movies, true).await.len(), 4, "an admin can show hidden languages");
    let (s, _) = t.call("GET", &format!("/titles/{}", hallo.0), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(t.call_h("GET", &format!("/titles/{}", hallo.0), None, true).await.0, StatusCode::OK);
    assert_eq!(t.get("/search?q=Hallo").await["items"].as_array().unwrap().len(), 0);
    assert_eq!(t.call_h("GET", "/search?q=Hallo", None, true).await.1["items"].as_array().unwrap().len(), 1);
    let home = t.get("/home").await;
    let on_home: Vec<String> = home["rows"].as_array().unwrap().iter().flat_map(|r| r["items"].as_array().unwrap().clone()).map(|i| i["title"].as_str().unwrap_or("").to_string()).collect();
    assert!(!on_home.iter().any(|n| n == "Hallo Movie"), "{on_home:?}");

    // The show stays (it has an English episode); season 2 and episode 1 are hidden.
    assert_eq!(t.names(shows, false).await, ["Lost Show"]);
    let kids = t.get(&format!("/titles/{}/children", show.0)).await;
    assert_eq!(kids.as_array().unwrap().len(), 1, "season 2 is all German: {kids}");
    let s1 = kids[0]["id"].as_str().unwrap().to_string();
    let eps = t.get(&format!("/titles/{s1}/children")).await;
    assert_eq!(eps.as_array().unwrap().iter().map(|e| e["title"].as_str().unwrap().to_string()).collect::<Vec<_>>(), ["E2"]);

    // Counts and the "Not in your language" list.
    let c = t.counts().await;
    assert_eq!((c["episodes"].clone(), c["films"].clone(), c["shows"].clone(), c["unknown"].clone()), (json!(2), json!(1), json!(0), json!(1)));
    let list = t.get("/admin/language-hiding/titles").await;
    assert_eq!(list["hidden"].as_array().unwrap().len(), 1);
    assert_eq!(list["hidden"][0]["title"], "Hallo Movie");
    assert_eq!(list["hidden"][0]["summary"], "Only in German");
    assert_eq!(list["unknown"][0]["title"], "Mystery Film");

    // Hidden episodes are missing, with the reason; the rest of the report is unchanged.
    let m = t.get(&format!("/titles/{}/missing", show.0)).await;
    let seasons = m["seasons"].as_array().unwrap();
    assert_eq!((seasons[0]["haveCount"].clone(), seasons[0]["missing"][0]["episode"].clone(), seasons[0]["missing"][0]["reason"].clone()), (json!(1), json!(1), json!("Only in German")));
    assert_eq!((seasons[1]["wholeSeasonMissing"].clone(), seasons[1]["missing"][0]["reason"].clone()), (json!(true), json!("Only in German")));
    assert!(seasons[1]["missing"][1].get("reason").is_none(), "S2E2 isn't in the library at all");
    assert_eq!(seasons[0]["reason"], "Only in German", "everything missing from season 1 is in German");
    t.finish().await;
}

#[tokio::test]
async fn whole_show_hides_and_unhides_when_an_english_copy_arrives() {
    let t = t!();
    let (movies, shows, hallo, show) = seed(&t).await;
    t.put_ok("/admin/language-hiding", json!({"enabled": true})).await;
    // Make the show all German: the English episode's copy is German too.
    sqlx::query("UPDATE streams SET language = 'ger' WHERE file_id IN (SELECT id FROM files WHERE path = '/x/s1e2.mkv')").execute(t.cat.pool()).await.unwrap();
    sqlx::query("UPDATE files SET probed_at = now() WHERE path = '/x/s1e2.mkv'").execute(t.cat.pool()).await.unwrap();
    t.judge().await;
    assert!(t.names(shows, false).await.is_empty(), "every episode is foreign, so the show goes");
    assert_eq!(t.counts().await["shows"], 1);
    assert_eq!(t.names(shows, true).await, ["Lost Show"]);
    let m = t.get(&format!("/titles/{}/missing", show.0)).await;
    assert!(m["seasons"].as_array().unwrap().iter().all(|s| s["haveCount"] == 0), "{m}");

    // An English copy of the movie arrives (ingest + probe): the next pass unhides it, and the
    // German copy stays as another version but is no longer the default.
    t.finish_check_movie(movies, hallo).await;
    t.finish().await;
}

impl T {
    async fn finish_check_movie(&self, movies: LibraryId, hallo: TitleId) {
        assert!(!self.names(movies, false).await.contains(&"Hallo Movie".to_string()));
        let src = self.cat.upsert_source("near", SourceKind::Local, &json!({})).await.unwrap();
        self.file(src, "/m/Hallo.EN.mkv", hallo, &["eng"], json!({})).await;
        let dirty: bool = sqlx::query_scalar("SELECT lang_dirty FROM titles WHERE id = $1").bind(hallo.0).fetch_one(self.cat.pool()).await.unwrap();
        assert!(dirty, "the new file marked the movie for judging");
        self.judge().await;
        assert!(self.names(movies, false).await.contains(&"Hallo Movie".to_string()));
        assert_eq!(self.counts().await["films"], 0);
        let de: bool = sqlx::query_scalar("SELECT lang_foreign FROM files WHERE path = '/m/Hallo Movie.mkv'").fetch_one(self.cat.pool()).await.unwrap();
        let en: bool = sqlx::query_scalar("SELECT lang_foreign FROM files WHERE path = '/m/Hallo.EN.mkv'").fetch_one(self.cat.pool()).await.unwrap();
        assert!((de, en) == (true, false), "the German copy is an alternate");
        let state: String = sqlx::query_scalar("SELECT state FROM files WHERE path = '/m/Hallo Movie.mkv'").fetch_one(self.cat.pool()).await.unwrap();
        assert_eq!(state, "available", "kept by default");
    }
}

#[tokio::test]
async fn replaced_foreign_copy_can_be_removed_but_only_after_it_was_hidden() {
    let t = t!();
    let (_movies, _shows, hallo, _show) = seed(&t).await;
    t.put_ok("/admin/language-hiding", json!({"enabled": true, "whenReplaced": "remove"})).await;
    t.judge().await;
    // The English movie that was never hidden keeps nothing to remove: Multi Film's German track is in a copy with English.
    let src = t.cat.upsert_source("near", SourceKind::Local, &json!({})).await.unwrap();
    t.file(src, "/m/Hallo.EN.mkv", hallo, &["eng"], json!({})).await;
    t.judge().await;
    let state: (String, bool) = sqlx::query_as("SELECT state, suppressed FROM files WHERE path = '/m/Hallo Movie.mkv'").fetch_one(t.cat.pool()).await.unwrap();
    assert_eq!(state, ("dead".to_string(), true), "hidden alongside the English copy that replaced it");
    let untouched: String = sqlx::query_scalar("SELECT state FROM files WHERE path = '/m/Multi Film.mkv'").fetch_one(t.cat.pool()).await.unwrap();
    assert_eq!(untouched, "available");
    t.finish().await;
}

#[tokio::test]
async fn anime_library_overrides_and_exemptions() {
    let t = t!();
    let (movies, _shows, hallo, _show) = seed(&t).await;
    let anime = t.library("Anime", LibraryKind::Anime).await;
    let world = t.library("World cinema", LibraryKind::Movies).await;
    t.movie(anime, "Anime Film", &["ger"]).await;
    t.movie(world, "Film Francais", &["fre"]).await;
    t.put_ok("/admin/language-hiding", json!({"enabled": true})).await;
    t.judge().await;
    assert_eq!(t.names(anime, false).await, ["Anime Film"], "anime is allowed in any language by default");
    assert!(t.names(world, false).await.is_empty());

    // Anime only in Japanese and English; World cinema exempt.
    t.put_ok("/admin/language-hiding", json!({"anime": "only", "animeLanguages": ["ja", "en"], "libraries": {world.0.to_string(): {"mode": "exempt"}}})).await;
    t.judge().await;
    assert!(t.names(anime, false).await.is_empty());
    assert_eq!(t.names(world, false).await, ["Film Francais"]);

    // Marking a hidden movie as fine unhides it, and the choice persists in the list.
    assert!(!t.names(movies, false).await.contains(&"Hallo Movie".to_string()));
    t.post_ok(&format!("/admin/language-hiding/title/{}/exempt", hallo.0), json!({})).await;
    assert!(t.names(movies, false).await.contains(&"Hallo Movie".to_string()));
    t.judge().await;
    assert!(t.names(movies, false).await.contains(&"Hallo Movie".to_string()), "still fine after another pass");
    let list = t.get("/admin/language-hiding/titles").await;
    assert_eq!(list["exempt"][0]["title"], "Hallo Movie");
    t.post_ok(&format!("/admin/language-hiding/title/{}/unexempt", hallo.0), json!({})).await;
    assert!(!t.names(movies, false).await.contains(&"Hallo Movie".to_string()));

    // Turning it off brings everything back.
    t.put_ok("/admin/language-hiding", json!({"enabled": false})).await;
    t.judge().await;
    assert!(t.names(movies, false).await.contains(&"Hallo Movie".to_string()));
    t.finish().await;
}

#[tokio::test]
async fn request_english_files_a_native_request() {
    let t = t!();
    let (_movies, _shows, hallo, show) = seed(&t).await;
    sqlx::query("UPDATE titles SET tmdb_id = 4242 WHERE id = $1").bind(hallo.0).execute(t.cat.pool()).await.unwrap();
    t.put_ok("/admin/language-hiding", json!({"enabled": true})).await;
    t.judge().await;
    t.post_ok(&format!("/admin/language-hiding/title/{}/request", hallo.0), json!({})).await;
    let r: (String, String, String) = sqlx::query_as("SELECT media_type, status, backend FROM media_requests WHERE tmdb_id = 4242").fetch_one(t.cat.pool()).await.unwrap();
    assert_eq!(r, ("movie".to_string(), "approved".to_string(), "native".to_string()));
    // A hidden movie doesn't complete its request: it is missing until an English copy arrives.
    let before: String = sqlx::query_scalar("SELECT status FROM media_requests WHERE tmdb_id = 4242").fetch_one(t.cat.pool()).await.unwrap();
    assert_eq!(before, "approved");
    // The show asks for just its hidden episodes.
    t.post_ok(&format!("/admin/language-hiding/title/{}/request", show.0), json!({})).await;
    let eps: Value = sqlx::query_scalar("SELECT episodes FROM media_requests WHERE tmdb_id = 900").fetch_one(t.cat.pool()).await.unwrap();
    assert_eq!(eps, json!([{"season": 1, "episode": 1}, {"season": 2, "episode": 1}]));
    // "Keep" stops asking about a movie but leaves it hidden.
    t.post_ok(&format!("/admin/language-hiding/title/{}/keep", hallo.0), json!({})).await;
    assert_eq!(t.get("/admin/language-hiding/titles").await["hidden"][0]["kept"], true);
    assert_eq!(t.counts().await["films"], 1);
    // Re-check now answers with the counts.
    assert!(t.post_ok("/admin/language-hiding/recheck", json!({})).await["counts"].is_object());
    t.finish().await;
}
