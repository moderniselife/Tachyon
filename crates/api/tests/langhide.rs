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

async fn mock_tv(
    State(hits): State<Arc<AtomicU32>>,
    Path(id): Path<i64>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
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

async fn mock_season(
    Path((id, n)): Path<(i64, i32)>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if q.get("api_key").map(String::as_str) != Some("key") || id != 900 {
        return StatusCode::NOT_FOUND.into_response();
    }
    let eps = match n {
        1 => vec![ep(1, 1, "2000-01-01"), ep(1, 2, "2000-01-08")],
        2 => vec![ep(2, 1, "2001-01-01"), ep(2, 2, "2001-01-08")],
        3 => vec![ep(3, 1, "2002-01-01"), ep(3, 2, "2999-01-01")],
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    Json(json!({"season_number": n, "name": format!("Season {n}"), "episodes": eps}))
        .into_response()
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
            "tachyon_langhide_{}_{}",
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
        let tv_hits = Arc::new(AtomicU32::new(0));
        let base = serve(
            Router::new()
                .route("/3/tv/:id", get(mock_tv))
                .route("/3/tv/:id/season/:n", get(mock_season))
                .with_state(tv_hits.clone()),
        )
        .await;
        let tmdb = TmdbClient::new(
            "key",
            Some(&format!("{base}/3")),
            Some(&format!("{base}/t/p")),
        )
        .unwrap();
        let e = Enricher::new(cat.pool().clone(), tmdb, art.clone());
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks),
        )
        .with_art(art)
        .with_enricher(e);
        let mut t = Self {
            app: Router::new().nest("/api/v1", router(state)),
            cat,
            admin,
            name,
            token: String::new(),
            tv_hits,
            _art_dir: art_dir,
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
        self.call_h(method, path, body, false).await
    }

    /// `show_hidden`: ask to see titles hidden for their language (an admin's "Show hidden languages").
    async fn call_h(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        show_hidden: bool,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if show_hidden {
            req = req.header("x-tachyon-show-hidden", "1");
        }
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
        self.cat
            .upsert_library(name, kind, &json!({}))
            .await
            .unwrap()
    }

    /// A file with audio tracks in `langs` (stored as given) attached to a title.
    async fn file(
        &self,
        src: SourceId,
        path: &str,
        title: TitleId,
        langs: &[&str],
        release: Value,
    ) -> FileId {
        let f = self
            .cat
            .upsert_file(src, path, 1_000_000, None, None, &release)
            .await
            .unwrap();
        self.cat.attach_file_to_title(f, title).await.unwrap();
        let streams: Vec<StreamInfo> = langs
            .iter()
            .enumerate()
            .map(|(i, l)| StreamInfo {
                idx: i as i32,
                kind: StreamKind::Audio,
                codec: Some("aac".into()),
                language: Some((*l).into()),
                channels: Some(2),
                bitrate: None,
                width: None,
                height: None,
                hdr: None,
                is_default: i == 0,
                pix_fmt: None,
            })
            .collect();
        self.cat
            .record_probe(f, 60_000, "mkv", &streams)
            .await
            .unwrap();
        f
    }

    async fn movie(&self, lib: LibraryId, name: &str, langs: &[&str]) -> TitleId {
        let src = self
            .cat
            .upsert_source("near", SourceKind::Local, &json!({}))
            .await
            .unwrap();
        let m = self
            .cat
            .upsert_movie(&NewTitle {
                library_id: Some(lib),
                year: Some(2020),
                ..NewTitle::new(name)
            })
            .await
            .unwrap();
        self.file(src, &format!("/m/{name}.mkv"), m, langs, json!({}))
            .await;
        m
    }

    async fn judge(&self) {
        tachyon_api::langhide::apply(self.cat.pool()).await.unwrap();
    }

    async fn names(&self, lib: LibraryId, show_hidden: bool) -> Vec<String> {
        let (s, v) = self
            .call_h(
                "GET",
                &format!("/libraries/{}/titles", lib.0),
                None,
                show_hidden,
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let mut n: Vec<String> = v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["title"].as_str().unwrap().to_string())
            .collect();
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
    let show = t
        .cat
        .upsert_show(&NewTitle {
            library_id: Some(shows),
            year: Some(2000),
            tmdb_id: Some(900),
            ..NewTitle::new("Lost Show")
        })
        .await
        .unwrap();
    let src = t
        .cat
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    for (s, e, lang) in [(1, 1, "ger"), (1, 2, "eng"), (2, 1, "ger")] {
        let season = t
            .cat
            .upsert_season(show, s, &NewTitle::new(""))
            .await
            .unwrap();
        let ep = t
            .cat
            .upsert_episode(season, e, &NewTitle::new(format!("E{e}")))
            .await
            .unwrap();
        t.file(src, &format!("/x/s{s}e{e}.mkv"), ep, &[lang], json!({}))
            .await;
    }
    (movies, shows, hallo, show)
}

#[tokio::test]
async fn off_by_default_then_hides_foreign_titles_everywhere() {
    let t = t!();
    let (movies, shows, hallo, show) = seed(&t).await;
    let cfg = t.get("/admin/language-hiding").await;
    assert_eq!(
        (
            cfg["enabled"].clone(),
            cfg["anime"].clone(),
            cfg["preferred"].clone()
        ),
        (json!(false), json!("any"), json!(["en"]))
    );
    t.judge().await;
    assert_eq!(
        t.names(movies, false).await,
        ["Fine Film", "Hallo Movie", "Multi Film", "Mystery Film"],
        "nothing is hidden until the owner turns it on"
    );

    let cfg = t
        .put_ok("/admin/language-hiding", json!({"enabled": true}))
        .await;
    assert_eq!(cfg["enabled"], true);
    t.judge().await;
    // Library, search and the title page lose the German movie; MULTi with English and unknown audio stay.
    assert_eq!(
        t.names(movies, false).await,
        ["Fine Film", "Multi Film", "Mystery Film"]
    );
    assert_eq!(
        t.names(movies, true).await.len(),
        4,
        "an admin can show hidden languages"
    );
    let (s, _) = t.call("GET", &format!("/titles/{}", hallo.0), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(
        t.call_h("GET", &format!("/titles/{}", hallo.0), None, true)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        t.get("/search?q=Hallo").await["items"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        t.call_h("GET", "/search?q=Hallo", None, true).await.1["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let home = t.get("/home").await;
    let on_home: Vec<String> = home["rows"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|r| r["items"].as_array().unwrap().clone())
        .map(|i| i["title"].as_str().unwrap_or("").to_string())
        .collect();
    assert!(!on_home.iter().any(|n| n == "Hallo Movie"), "{on_home:?}");

    // The show stays (it has an English episode); season 2 and episode 1 are hidden.
    assert_eq!(t.names(shows, false).await, ["Lost Show"]);
    let kids = t.get(&format!("/titles/{}/children", show.0)).await;
    assert_eq!(
        kids.as_array().unwrap().len(),
        1,
        "season 2 is all German: {kids}"
    );
    let s1 = kids[0]["id"].as_str().unwrap().to_string();
    let eps = t.get(&format!("/titles/{s1}/children")).await;
    assert_eq!(
        eps.as_array()
            .unwrap()
            .iter()
            .map(|e| e["title"].as_str().unwrap().to_string())
            .collect::<Vec<_>>(),
        ["E2"]
    );

    // Counts and the "Not in your language" list.
    let c = t.counts().await;
    assert_eq!(
        (
            c["episodes"].clone(),
            c["films"].clone(),
            c["shows"].clone(),
            c["unknown"].clone()
        ),
        (json!(2), json!(1), json!(0), json!(1))
    );
    let list = t.get("/admin/language-hiding/titles").await;
    // The movie, and the show that has hidden episodes (it is still shown: one episode is English).
    assert_eq!(list["hidden"].as_array().unwrap().len(), 2);
    assert_eq!(list["hidden"][0]["title"], "Hallo Movie");
    assert_eq!(
        (
            list["hidden"][1]["title"].clone(),
            list["hidden"][1]["hiddenEpisodes"].clone(),
            list["hidden"][1]["source"].clone()
        ),
        (json!("Lost Show"), json!(2), json!("audio"))
    );
    assert_eq!(list["hidden"][0]["summary"], "Only in German");
    assert_eq!(list["unknown"][0]["title"], "Mystery Film");

    // Hidden episodes are missing, with the reason; the rest of the report is unchanged.
    let m = t.get(&format!("/titles/{}/missing", show.0)).await;
    let seasons = m["seasons"].as_array().unwrap();
    assert_eq!(
        (
            seasons[0]["haveCount"].clone(),
            seasons[0]["missing"][0]["episode"].clone(),
            seasons[0]["missing"][0]["reason"].clone()
        ),
        (json!(1), json!(1), json!("Only in German"))
    );
    assert_eq!(
        (
            seasons[1]["wholeSeasonMissing"].clone(),
            seasons[1]["missing"][0]["reason"].clone()
        ),
        (json!(true), json!("Only in German"))
    );
    assert!(
        seasons[1]["missing"][1].get("reason").is_none(),
        "S2E2 isn't in the library at all"
    );
    assert_eq!(
        seasons[0]["reason"], "Only in German",
        "everything missing from season 1 is in German"
    );
    t.finish().await;
}

#[tokio::test]
async fn whole_show_hides_and_unhides_when_an_english_copy_arrives() {
    let t = t!();
    let (movies, shows, hallo, show) = seed(&t).await;
    t.put_ok("/admin/language-hiding", json!({"enabled": true}))
        .await;
    // Make the show all German: the English episode's copy is German too.
    sqlx::query("UPDATE streams SET language = 'ger' WHERE file_id IN (SELECT id FROM files WHERE path = '/x/s1e2.mkv')").execute(t.cat.pool()).await.unwrap();
    sqlx::query("UPDATE files SET probed_at = now() WHERE path = '/x/s1e2.mkv'")
        .execute(t.cat.pool())
        .await
        .unwrap();
    t.judge().await;
    assert!(
        t.names(shows, false).await.is_empty(),
        "every episode is foreign, so the show goes"
    );
    assert_eq!(t.counts().await["shows"], 1);
    assert_eq!(t.names(shows, true).await, ["Lost Show"]);
    let m = t.get(&format!("/titles/{}/missing", show.0)).await;
    assert!(
        m["seasons"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["haveCount"] == 0),
        "{m}"
    );

    // An English copy of the movie arrives (ingest + probe): the next pass unhides it, and the
    // German copy stays as another version but is no longer the default.
    t.finish_check_movie(movies, hallo).await;
    t.finish().await;
}

impl T {
    async fn finish_check_movie(&self, movies: LibraryId, hallo: TitleId) {
        assert!(!self
            .names(movies, false)
            .await
            .contains(&"Hallo Movie".to_string()));
        let src = self
            .cat
            .upsert_source("near", SourceKind::Local, &json!({}))
            .await
            .unwrap();
        self.file(src, "/m/Hallo.EN.mkv", hallo, &["eng"], json!({}))
            .await;
        let dirty: bool = sqlx::query_scalar("SELECT lang_dirty FROM titles WHERE id = $1")
            .bind(hallo.0)
            .fetch_one(self.cat.pool())
            .await
            .unwrap();
        assert!(dirty, "the new file marked the movie for judging");
        self.judge().await;
        assert!(self
            .names(movies, false)
            .await
            .contains(&"Hallo Movie".to_string()));
        assert_eq!(self.counts().await["films"], 0);
        let de: bool =
            sqlx::query_scalar("SELECT lang_foreign FROM files WHERE path = '/m/Hallo Movie.mkv'")
                .fetch_one(self.cat.pool())
                .await
                .unwrap();
        let en: bool =
            sqlx::query_scalar("SELECT lang_foreign FROM files WHERE path = '/m/Hallo.EN.mkv'")
                .fetch_one(self.cat.pool())
                .await
                .unwrap();
        assert!((de, en) == (true, false), "the German copy is an alternate");
        let state: String =
            sqlx::query_scalar("SELECT state FROM files WHERE path = '/m/Hallo Movie.mkv'")
                .fetch_one(self.cat.pool())
                .await
                .unwrap();
        assert_eq!(state, "available", "kept by default");
    }
}

#[tokio::test]
async fn replaced_foreign_copy_can_be_removed_but_only_after_it_was_hidden() {
    let t = t!();
    let (_movies, _shows, hallo, _show) = seed(&t).await;
    t.put_ok(
        "/admin/language-hiding",
        json!({"enabled": true, "whenReplaced": "remove"}),
    )
    .await;
    t.judge().await;
    // The English movie that was never hidden keeps nothing to remove: Multi Film's German track is in a copy with English.
    let src = t
        .cat
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    t.file(src, "/m/Hallo.EN.mkv", hallo, &["eng"], json!({}))
        .await;
    t.judge().await;
    let state: (String, bool) =
        sqlx::query_as("SELECT state, suppressed FROM files WHERE path = '/m/Hallo Movie.mkv'")
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert_eq!(
        state,
        ("dead".to_string(), true),
        "hidden alongside the English copy that replaced it"
    );
    let untouched: String =
        sqlx::query_scalar("SELECT state FROM files WHERE path = '/m/Multi Film.mkv'")
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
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
    t.put_ok("/admin/language-hiding", json!({"enabled": true}))
        .await;
    t.judge().await;
    assert_eq!(
        t.names(anime, false).await,
        ["Anime Film"],
        "anime is allowed in any language by default"
    );
    assert!(t.names(world, false).await.is_empty());

    // Anime only in Japanese and English; World cinema exempt.
    t.put_ok("/admin/language-hiding", json!({"anime": "only", "animeLanguages": ["ja", "en"], "libraries": {world.0.to_string(): {"mode": "exempt"}}})).await;
    t.judge().await;
    assert!(t.names(anime, false).await.is_empty());
    assert_eq!(t.names(world, false).await, ["Film Francais"]);

    // Marking a hidden movie as fine unhides it, and the choice persists in the list.
    assert!(!t
        .names(movies, false)
        .await
        .contains(&"Hallo Movie".to_string()));
    t.post_ok(
        &format!("/admin/language-hiding/title/{}/exempt", hallo.0),
        json!({}),
    )
    .await;
    assert!(t
        .names(movies, false)
        .await
        .contains(&"Hallo Movie".to_string()));
    t.judge().await;
    assert!(
        t.names(movies, false)
            .await
            .contains(&"Hallo Movie".to_string()),
        "still fine after another pass"
    );
    let list = t.get("/admin/language-hiding/titles").await;
    assert_eq!(list["exempt"][0]["title"], "Hallo Movie");
    t.post_ok(
        &format!("/admin/language-hiding/title/{}/unexempt", hallo.0),
        json!({}),
    )
    .await;
    assert!(!t
        .names(movies, false)
        .await
        .contains(&"Hallo Movie".to_string()));

    // Turning it off brings everything back.
    t.put_ok("/admin/language-hiding", json!({"enabled": false}))
        .await;
    t.judge().await;
    assert!(t
        .names(movies, false)
        .await
        .contains(&"Hallo Movie".to_string()));
    t.finish().await;
}

#[tokio::test]
async fn request_english_files_a_native_request() {
    let t = t!();
    let (_movies, _shows, hallo, show) = seed(&t).await;
    sqlx::query("UPDATE titles SET tmdb_id = 4242 WHERE id = $1")
        .bind(hallo.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    t.put_ok("/admin/language-hiding", json!({"enabled": true}))
        .await;
    t.judge().await;
    t.post_ok(
        &format!("/admin/language-hiding/title/{}/request", hallo.0),
        json!({}),
    )
    .await;
    let r: (String, String, String) = sqlx::query_as(
        "SELECT media_type, status, backend FROM media_requests WHERE tmdb_id = 4242",
    )
    .fetch_one(t.cat.pool())
    .await
    .unwrap();
    assert_eq!(
        r,
        (
            "movie".to_string(),
            "approved".to_string(),
            "native".to_string()
        )
    );
    // A hidden movie doesn't complete its request: it is missing until an English copy arrives.
    let before: String =
        sqlx::query_scalar("SELECT status FROM media_requests WHERE tmdb_id = 4242")
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert_eq!(before, "approved");
    // The show asks for just its hidden episodes.
    t.post_ok(
        &format!("/admin/language-hiding/title/{}/request", show.0),
        json!({}),
    )
    .await;
    let eps: Value = sqlx::query_scalar("SELECT episodes FROM media_requests WHERE tmdb_id = 900")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(
        eps,
        json!([{"season": 1, "episode": 1}, {"season": 2, "episode": 1}])
    );
    // "Keep" stops asking about a movie but leaves it hidden.
    t.post_ok(
        &format!("/admin/language-hiding/title/{}/keep", hallo.0),
        json!({}),
    )
    .await;
    assert_eq!(
        t.get("/admin/language-hiding/titles").await["hidden"][0]["kept"],
        true
    );
    assert_eq!(t.counts().await["films"], 1);
    // Re-check now answers with the counts.
    assert!(t.post_ok("/admin/language-hiding/recheck", json!({})).await["counts"].is_object());
    t.finish().await;
}

// ---- the signals, inference, automatic requests and request-all ---------------------------------

impl T {
    async fn meta(&self, id: TitleId, v: Value) {
        sqlx::query("UPDATE titles SET metadata = metadata || $2 WHERE id = $1")
            .bind(id.0)
            .bind(v)
            .execute(self.cat.pool())
            .await
            .unwrap();
    }

    /// A movie whose only copy is at `path`, probed with `langs` (none: no audio rows at all).
    async fn movie_at(&self, lib: LibraryId, name: &str, path: &str, langs: &[&str]) -> TitleId {
        let src = self
            .cat
            .upsert_source("near", SourceKind::Local, &json!({}))
            .await
            .unwrap();
        let m = self
            .cat
            .upsert_movie(&NewTitle {
                library_id: Some(lib),
                year: Some(2020),
                ..NewTitle::new(name)
            })
            .await
            .unwrap();
        self.file(src, path, m, langs, json!({})).await;
        m
    }

    /// (hidden, unknown, source, reason, found) of a title.
    async fn verdict(
        &self,
        id: TitleId,
    ) -> (bool, bool, Option<String>, Option<String>, Vec<String>) {
        sqlx::query_as("SELECT lang_hidden, lang_unknown, lang_source, lang_reason, lang_found FROM titles WHERE id = $1").bind(id.0).fetch_one(self.cat.pool()).await.unwrap()
    }

    async fn native_requests(&self) {
        sqlx::query("INSERT INTO settings (key, value) VALUES ('requests', '{\"mode\": \"native\"}') ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value").execute(self.cat.pool()).await.unwrap();
    }

    async fn auto(&self) -> usize {
        let cfg = tachyon_api::langhide::config(self.cat.pool())
            .await
            .unwrap();
        tachyon_api::langhide::auto_request(self.cat.pool(), &cfg)
            .await
            .unwrap()
    }

    async fn request_count(&self, tmdb: i64) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM media_requests WHERE tmdb_id = $1")
            .bind(tmdb)
            .fetch_one(self.cat.pool())
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn every_cheap_signal_decides_in_its_order_and_says_so() {
    let t = t!();
    let lib = t.library("Movies", LibraryKind::Movies).await;
    // 1. Probed audio.
    let audio = t
        .movie_at(lib, "Audio Film", "/m/Audio Film.mkv", &["ger"])
        .await;
    // 2. A tag in the name, never probed; MULTi counts as English.
    let tag = t
        .movie_at(
            lib,
            "Tag Film",
            "/m/Tag.Film.2020.iTALiAN.1080p.BluRay.x264-GRP.mkv",
            &[],
        )
        .await;
    let multi = t
        .movie_at(
            lib,
            "Multi Film",
            "/m/Multi.Film.2020.MULTi.1080p.WEB.x264-GRP.mkv",
            &[],
        )
        .await;
    let subbed = t
        .movie_at(
            lib,
            "Subbed Film",
            "/m/Subbed.Film.2020.VOSTFR.1080p.WEB.x264-GRP.mkv",
            &[],
        )
        .await;
    t.meta(subbed, json!({"originalLanguage": "en"})).await;
    // 3. A folder hint.
    let folder = t
        .movie_at(
            lib,
            "Folder Film",
            "/kdrama/Folder Film/Folder Film.mkv",
            &[],
        )
        .await;
    // 4. TMDB's original language: untagged and never probed.
    let en = t
        .movie_at(lib, "Original English", "/m/Original English.mkv", &[])
        .await;
    t.meta(en, json!({"originalLanguage": "en"})).await;
    let ko = t
        .movie_at(lib, "Original Korean", "/m/Original Korean.mkv", &[])
        .await;
    t.meta(ko, json!({"originalLanguage": "ko"})).await;
    let mixed = t
        .movie_at(lib, "Mixed Film", "/m/Mixed Film.mkv", &[])
        .await;
    t.meta(
        mixed,
        json!({"originalLanguage": "ko", "spokenLanguages": ["ko", "en"]}),
    )
    .await;
    // 5. Origin country.
    let country = t
        .movie_at(lib, "Country Film", "/m/Country Film.mkv", &[])
        .await;
    t.meta(country, json!({"originCountry": ["JP"]})).await;
    // Nothing at all, and unlabelled tracks.
    let none = t
        .movie_at(lib, "Mystery Film", "/m/Mystery Film.mkv", &[])
        .await;
    let unlabelled = t
        .movie_at(lib, "Unlabelled Film", "/m/Unlabelled Film.mkv", &["und"])
        .await;
    // Tracks beat a contradicting tag.
    let beats = t
        .movie_at(lib, "Tracks Win", "/m/Tracks.Win.2020.GERMAN.mkv", &["eng"])
        .await;
    t.put_ok("/admin/language-hiding", json!({"enabled": true}))
        .await;
    t.judge().await;
    let src = |s: &str| Some(s.to_string());
    let v = |h, u, s: Option<String>, r: Option<&str>, f: &[&str]| {
        (
            h,
            u,
            s,
            r.map(str::to_string),
            f.iter().map(|x| x.to_string()).collect::<Vec<_>>(),
        )
    };
    assert_eq!(
        t.verdict(audio).await,
        v(true, false, src("audio"), None, &["de"])
    );
    assert_eq!(
        t.verdict(tag).await,
        v(true, false, src("release"), None, &["it"])
    );
    assert_eq!(
        t.verdict(multi).await,
        v(false, false, src("release"), None, &[])
    );
    assert_eq!(
        t.verdict(subbed).await,
        v(false, false, src("release"), None, &[]),
        "VOSTFR of an English original is English audio"
    );
    assert_eq!(
        t.verdict(folder).await,
        v(true, false, src("folder"), None, &["ko"])
    );
    assert_eq!(t.verdict(en).await, v(false, false, src("tmdb"), None, &[]));
    assert_eq!(
        t.verdict(ko).await,
        v(true, false, src("tmdb"), None, &["ko"])
    );
    assert_eq!(
        t.verdict(mixed).await,
        v(false, true, None, Some("mixedLanguages"), &[])
    );
    assert_eq!(
        t.verdict(country).await,
        v(true, false, src("country"), None, &["ja"])
    );
    assert_eq!(
        t.verdict(none).await,
        v(false, true, None, Some("noSignal"), &[])
    );
    assert_eq!(
        t.verdict(unlabelled).await,
        v(false, true, None, Some("unlabelledTracks"), &[])
    );
    assert_eq!(
        t.verdict(beats).await,
        v(false, false, src("audio"), None, &[])
    );
    // The counts say why the rest can't be told, and how the others were decided.
    let c = t.counts().await;
    assert_eq!(c["unknown"], 3);
    assert_eq!(
        (
            c["unknownReasons"]["noSignal"].clone(),
            c["unknownReasons"]["unlabelledTracks"].clone(),
            c["unknownReasons"]["mixedLanguages"].clone()
        ),
        (json!(1), json!(1), json!(1))
    );
    assert_eq!(c["sources"]["audio"], 2);
    assert_eq!(c["sources"]["tmdb"], 2);
    // The list says which signal hid each title and why the others are undecided.
    let list = t.get("/admin/language-hiding/titles").await;
    let hidden: HashMap<String, String> = list["hidden"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| {
            (
                h["title"].as_str().unwrap().to_string(),
                h["source"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(hidden["Folder Film"], "folder");
    assert_eq!(hidden["Country Film"], "country");
    let why: HashMap<String, String> = list["unknown"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| {
            (
                h["title"].as_str().unwrap().to_string(),
                h["reason"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(why["Mystery Film"], "noSignal");
    t.finish().await;
}

#[tokio::test]
async fn episodes_without_a_signal_take_their_season_then_their_show() {
    let t = t!();
    let shows = t.library("Shows", LibraryKind::Shows).await;
    let src = t
        .cat
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let mk = |name: &'static str, tmdb: i64| {
        let cat = t.cat.clone();
        async move {
            cat.upsert_show(&NewTitle {
                library_id: Some(shows),
                year: Some(2000),
                tmdb_id: Some(tmdb),
                ..NewTitle::new(name)
            })
            .await
            .unwrap()
        }
    };
    // German show: S1 has two German-tagged episodes and one bare one; S2 has only bare ones.
    let german = mk("German Show", 801).await;
    let mut eps = Vec::new();
    for (s, e, path) in [
        (1, 1, "/g/German.Show.S01E01.GERMAN.1080p.WEB.mkv"),
        (1, 2, "/g/German.Show.S01E02.GERMAN.1080p.WEB.mkv"),
        (1, 3, "/g/German.Show.S01E03.1080p.WEB.mkv"),
        (2, 1, "/g/German.Show.S02E01.1080p.WEB.mkv"),
    ] {
        let season = t
            .cat
            .upsert_season(german, s, &NewTitle::new(""))
            .await
            .unwrap();
        let ep = t
            .cat
            .upsert_episode(season, e, &NewTitle::new(format!("E{e}")))
            .await
            .unwrap();
        t.file(src, path, ep, &[], json!({})).await;
        eps.push(ep);
    }
    // English show: two ENGLISH-tagged, one bare.
    let english = mk("English Show", 802).await;
    let mut en_eps = Vec::new();
    for (e, path) in [
        (1, "/e/English.Show.S01E01.ENGLISH.1080p.mkv"),
        (2, "/e/English.Show.S01E02.ENGLISH.1080p.mkv"),
        (3, "/e/English.Show.S01E03.1080p.mkv"),
    ] {
        let season = t
            .cat
            .upsert_season(english, 1, &NewTitle::new(""))
            .await
            .unwrap();
        let ep = t
            .cat
            .upsert_episode(season, e, &NewTitle::new(format!("E{e}")))
            .await
            .unwrap();
        t.file(src, path, ep, &[], json!({})).await;
        en_eps.push(ep);
    }
    // A show with no signal anywhere.
    let blank = mk("Blank Show", 803).await;
    let season = t
        .cat
        .upsert_season(blank, 1, &NewTitle::new(""))
        .await
        .unwrap();
    let blank_ep = t
        .cat
        .upsert_episode(season, 1, &NewTitle::new("E1"))
        .await
        .unwrap();
    t.file(src, "/b/e1.mkv", blank_ep, &[], json!({})).await;
    t.put_ok("/admin/language-hiding", json!({"enabled": true}))
        .await;
    t.judge().await;
    let src_of = |s: &str| Some(s.to_string());
    assert_eq!(t.verdict(eps[0]).await.2, src_of("release"));
    assert_eq!(
        t.verdict(eps[2]).await,
        (true, false, src_of("season"), None, vec!["de".to_string()]),
        "S1E3 takes its season's German"
    );
    assert_eq!(
        t.verdict(eps[3]).await,
        (true, false, src_of("show"), None, vec!["de".to_string()]),
        "S2E1 has no evidence in its season: the show's"
    );
    assert_eq!(
        t.verdict(en_eps[2]).await,
        (false, false, src_of("season"), None, vec![]),
        "the bare episode of the English show is fine"
    );
    assert_eq!(
        t.verdict(blank_ep).await,
        (false, true, None, Some("noSignal".to_string()), vec![])
    );
    // The whole German show is hidden (everything below it is), the English one is not.
    let (g, e): (bool, bool) = (
        sqlx::query_scalar("SELECT lang_hidden FROM titles WHERE id = $1")
            .bind(german.0)
            .fetch_one(t.cat.pool())
            .await
            .unwrap(),
        sqlx::query_scalar("SELECT lang_hidden FROM titles WHERE id = $1")
            .bind(english.0)
            .fetch_one(t.cat.pool())
            .await
            .unwrap(),
    );
    assert!(g && !e);
    assert_eq!(t.counts().await["unknown"], 1);
    // The bare episode's file is flagged foreign too (not the default version).
    let foreign: bool = sqlx::query_scalar(
        "SELECT lang_foreign FROM files WHERE path = '/g/German.Show.S02E01.1080p.WEB.mkv'",
    )
    .fetch_one(t.cat.pool())
    .await
    .unwrap();
    assert!(foreign);

    // A new English tag in season 2's evidence changes the inferred verdict on the next pass.
    let s2 = t
        .cat
        .upsert_season(german, 2, &NewTitle::new(""))
        .await
        .unwrap();
    for e in [2, 3] {
        let ep = t
            .cat
            .upsert_episode(s2, e, &NewTitle::new(format!("E{e}")))
            .await
            .unwrap();
        t.file(
            src,
            &format!("/g/German.Show.S02E0{e}.ENGLISH.1080p.WEB.mkv"),
            ep,
            &[],
            json!({}),
        )
        .await;
    }
    t.judge().await;
    assert_eq!(
        t.verdict(eps[3]).await,
        (false, false, src_of("season"), None, vec![]),
        "season 2 is now mostly English"
    );
    t.finish().await;
}

/// The seed with TMDB ids and English originals: "Hallo Movie" (German copy) and show 900 (German S1E1 and S2E1).
async fn english_seed(t: &T) -> (TitleId, TitleId) {
    let (_m, _s, hallo, show) = seed(t).await;
    sqlx::query("UPDATE titles SET tmdb_id = 4242 WHERE id = $1")
        .bind(hallo.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    t.meta(hallo, json!({"originalLanguage": "en"})).await;
    t.meta(show, json!({"originalLanguage": "en"})).await;
    (hallo, show)
}

#[tokio::test]
async fn english_titles_hidden_for_their_file_are_requested_once_within_the_rate_cap() {
    let t = t!();
    let (hallo, show) = english_seed(&t).await;
    t.native_requests().await;
    // Off by default: nothing is requested.
    t.put_ok("/admin/language-hiding", json!({"enabled": true}))
        .await;
    t.judge().await;
    assert!(t.verdict(hallo).await.0);
    assert_eq!(t.auto().await, 0);
    assert_eq!(t.request_count(4242).await, 0);

    // On: the English movie and the English show's German episodes are requested, wanting English audio.
    let cfg = t
        .put_ok(
            "/admin/language-hiding",
            json!({"autoRequestEnglish": true}),
        )
        .await;
    assert_eq!(
        (
            cfg["autoRequestEnglish"].clone(),
            cfg["autoRequestsPerHour"].clone()
        ),
        (json!(true), json!(20))
    );
    assert_eq!(t.auto().await, 2);
    let r: (String, String, Option<String>) = sqlx::query_as(
        "SELECT status, backend, want_audio FROM media_requests WHERE tmdb_id = 4242",
    )
    .fetch_one(t.cat.pool())
    .await
    .unwrap();
    assert_eq!(
        r,
        (
            "approved".to_string(),
            "native".to_string(),
            Some("en".to_string())
        ),
        "the admin's request follows the approval rules"
    );
    let eps: Value = sqlx::query_scalar("SELECT episodes FROM media_requests WHERE tmdb_id = 900")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(
        eps,
        json!([{"season": 1, "episode": 1}, {"season": 2, "episode": 1}])
    );
    let logged: i64 = sqlx::query_scalar("SELECT count(*) FROM lang_auto_requests")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(logged, 2);
    // No duplicates, however often it runs.
    assert_eq!(t.auto().await, 0);
    assert_eq!(t.request_count(4242).await, 1);
    // The title lists show it as requested.
    let list = t.get("/admin/language-hiding/titles").await;
    assert!(
        list["hidden"]
            .as_array()
            .unwrap()
            .iter()
            .all(|h| h["requested"] == true),
        "{list}"
    );

    // A foreign original is never auto-requested, nor is a title someone already asked for or an admin declined.
    let lib = t.library("More", LibraryKind::Movies).await;
    let korean = t
        .movie_at(
            lib,
            "Korean Original",
            "/m/Korean.Original.2020.GERMAN.1080p.WEB.mkv",
            &[],
        )
        .await;
    t.meta(korean, json!({"originalLanguage": "ko"})).await;
    sqlx::query("UPDATE titles SET tmdb_id = 5001 WHERE id = $1")
        .bind(korean.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    let mut en_films = Vec::new();
    for (i, name) in ["Dub One", "Dub Two", "Dub Three", "Dub Four", "Dub Five"]
        .iter()
        .enumerate()
    {
        let m = t
            .movie_at(
                lib,
                name,
                &format!("/m/{}.2020.GERMAN.1080p.WEB.mkv", name.replace(' ', ".")),
                &[],
            )
            .await;
        t.meta(m, json!({"originalLanguage": "en"})).await;
        sqlx::query("UPDATE titles SET tmdb_id = $2 WHERE id = $1")
            .bind(m.0)
            .bind(6001 + i as i64)
            .execute(t.cat.pool())
            .await
            .unwrap();
        en_films.push(m);
    }
    let admin: i64 = sqlx::query_scalar(
        "SELECT id FROM users WHERE permissions->>'admin' = 'true' ORDER BY id LIMIT 1",
    )
    .fetch_one(t.cat.pool())
    .await
    .unwrap();
    for (tmdb, status) in [(6004, "sent"), (6005, "declined")] {
        sqlx::query("INSERT INTO media_requests (user_id, media_type, tmdb_id, title, status, backend) VALUES ($1, 'movie', $2, 'x', $3, 'native')").bind(admin).bind(tmdb).bind(status).execute(t.cat.pool()).await.unwrap();
    }
    t.judge().await;
    assert!(t.verdict(korean).await.0 && t.verdict(en_films[0]).await.0);
    // The cap: two an hour. Of the three open candidates, two are requested now.
    sqlx::query("UPDATE lang_auto_requests SET created_at = now() - interval '2 hours'")
        .execute(t.cat.pool())
        .await
        .unwrap();
    t.put_ok("/admin/language-hiding", json!({"autoRequestsPerHour": 2}))
        .await;
    assert_eq!(t.auto().await, 2);
    assert_eq!(t.auto().await, 0, "the hourly cap is reached");
    assert_eq!(
        t.request_count(5001).await,
        0,
        "a Korean original is foreign by origin"
    );
    assert_eq!(
        (t.request_count(6004).await, t.request_count(6005).await),
        (1, 1),
        "already requested or declined: left alone"
    );
    let cfg = t.get("/admin/language-hiding").await;
    assert_eq!(cfg["autoRequestsLastHour"], 2);
    // An hour later the cap has room again: the third one goes.
    sqlx::query("UPDATE lang_auto_requests SET created_at = now() - interval '2 hours'")
        .execute(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(t.auto().await, 1);
    assert_eq!(t.auto().await, 0, "everything eligible has been asked for");
    let _ = show;
    t.finish().await;
}

#[tokio::test]
async fn automatic_requests_wait_for_approval_when_the_admin_needs_it() {
    let t = t!();
    let (_hallo, _show) = english_seed(&t).await;
    t.native_requests().await;
    sqlx::query("UPDATE settings SET value = '{\"mode\": \"native\", \"autoApproveAdmins\": false}' WHERE key = 'requests'").execute(t.cat.pool()).await.unwrap();
    t.put_ok(
        "/admin/language-hiding",
        json!({"enabled": true, "autoRequestEnglish": true}),
    )
    .await;
    t.judge().await;
    assert_eq!(t.auto().await, 2);
    let status: String =
        sqlx::query_scalar("SELECT status FROM media_requests WHERE tmdb_id = 4242")
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert_eq!(status, "pending");
    t.finish().await;
}

#[tokio::test]
async fn nothing_is_requested_automatically_without_native_requests() {
    let t = t!();
    let (_hallo, _show) = english_seed(&t).await;
    t.put_ok(
        "/admin/language-hiding",
        json!({"enabled": true, "autoRequestEnglish": true}),
    )
    .await;
    t.judge().await;
    assert_eq!(t.auto().await, 0);
    t.finish().await;
}

#[tokio::test]
async fn request_all_in_a_language_skips_what_is_already_requested() {
    let t = t!();
    let lib = t.library("Movies", LibraryKind::Movies).await;
    let mut ids = Vec::new();
    for (i, (name, lang)) in [
        ("De One", "GERMAN"),
        ("De Two", "GERMAN"),
        ("De Three", "GERMAN"),
        ("Fr One", "FRENCH"),
    ]
    .iter()
    .enumerate()
    {
        let m = t
            .movie_at(
                lib,
                name,
                &format!("/m/{}.2020.{lang}.1080p.WEB.mkv", name.replace(' ', ".")),
                &[],
            )
            .await;
        sqlx::query("UPDATE titles SET tmdb_id = $2 WHERE id = $1")
            .bind(m.0)
            .bind(7001 + i as i64)
            .execute(t.cat.pool())
            .await
            .unwrap();
        ids.push(m);
    }
    // A German one without a TMDB match, and one already requested.
    let no_tmdb = t
        .movie_at(
            lib,
            "De Nameless",
            "/m/De.Nameless.2020.GERMAN.1080p.WEB.mkv",
            &[],
        )
        .await;
    let admin: i64 = {
        t.put_ok("/admin/language-hiding", json!({"enabled": true}))
            .await;
        sqlx::query_scalar(
            "SELECT id FROM users WHERE permissions->>'admin' = 'true' ORDER BY id LIMIT 1",
        )
        .fetch_one(t.cat.pool())
        .await
        .unwrap()
    };
    sqlx::query("INSERT INTO media_requests (user_id, media_type, tmdb_id, title, status, backend) VALUES ($1, 'movie', 7002, 'De Two', 'approved', 'native')").bind(admin).execute(t.cat.pool()).await.unwrap();
    t.judge().await;
    let _ = no_tmdb;
    let by = t.get("/admin/language-hiding/by-language").await;
    let g: HashMap<String, Value> = by["languages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| (l["code"].as_str().unwrap().to_string(), l.clone()))
        .collect();
    assert_eq!(
        (
            g["de"]["titles"].clone(),
            g["de"]["requestable"].clone(),
            g["de"]["requested"].clone(),
            g["de"]["noTmdb"].clone()
        ),
        (json!(4), json!(2), json!(1), json!(1))
    );
    assert_eq!(
        (g["fr"]["titles"].clone(), g["fr"]["requestable"].clone()),
        (json!(1), json!(1))
    );
    assert_eq!(g["de"]["name"], "German");
    // Request all German: two new requests, approved, wanting English.
    let r = t
        .post_ok(
            "/admin/language-hiding/request-all",
            json!({"language": "de"}),
        )
        .await;
    assert_eq!(r["requested"], 2);
    let rows: Vec<(i64, String, Option<String>)> = sqlx::query_as("SELECT tmdb_id, status, want_audio FROM media_requests WHERE tmdb_id IN (7001, 7003) ORDER BY tmdb_id").fetch_all(t.cat.pool()).await.unwrap();
    assert_eq!(
        rows,
        [
            (7001, "approved".to_string(), Some("en".to_string())),
            (7003, "approved".to_string(), Some("en".to_string()))
        ]
    );
    assert_eq!(t.request_count(7004).await, 0, "French wasn't asked for");
    assert_eq!(
        t.request_count(7002).await,
        1,
        "no duplicate of the one already requested"
    );
    // Again: nothing left to request.
    assert_eq!(
        t.post_ok(
            "/admin/language-hiding/request-all",
            json!({"language": "de"})
        )
        .await["requested"],
        0
    );
    let by = t.get("/admin/language-hiding/by-language").await;
    let de = by["languages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["code"] == "de")
        .unwrap()
        .clone();
    assert_eq!(
        (de["requestable"].clone(), de["requested"].clone()),
        (json!(0), json!(3))
    );
    assert_eq!(
        t.call(
            "POST",
            "/admin/language-hiding/request-all",
            Some(json!({}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    // Per-title request still works for the French one.
    t.post_ok(
        &format!("/admin/language-hiding/title/{}/request", ids[3].0),
        json!({}),
    )
    .await;
    assert_eq!(t.request_count(7004).await, 1);
    t.finish().await;
}

/// How the pass copes with a big catalog: 40,000 episodes of 400 shows, most of them never
/// probed. Run it with `cargo test -p tachyon-api --test langhide -- --ignored --nocapture`.
#[tokio::test]
#[ignore]
async fn a_big_catalog_is_judged_in_batches() {
    let t = t!();
    let lib = t.library("Shows", LibraryKind::Shows).await;
    let src = t
        .cat
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let pool = t.cat.pool();
    sqlx::query("INSERT INTO titles (kind, library_id, name, sort_name, year, tmdb_id, metadata) SELECT 'show', $1, 'Show ' || g, 'show ' || g, 2000, g, CASE WHEN g % 3 = 0 THEN '{\"originalLanguage\": \"en\"}'::jsonb ELSE '{}'::jsonb END FROM generate_series(1, 400) g")
        .bind(lib.0)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO titles (kind, parent_id, name, sort_name, season_number) SELECT 'season', sh.id, 'S' || s, 's' || s, s FROM titles sh, generate_series(1, 4) s WHERE sh.kind = 'show'").execute(pool).await.unwrap();
    sqlx::query("INSERT INTO titles (kind, parent_id, name, sort_name, episode_number) SELECT 'episode', se.id, 'E' || e, 'e' || e, e FROM titles se, generate_series(1, 25) e WHERE se.kind = 'season'").execute(pool).await.unwrap();
    sqlx::query(
        "INSERT INTO files (source_id, title_id, path, size)
         SELECT $1, e.id, '/s/' || sh.id || '/S' || se.season_number || '/Show.S0' || se.season_number || 'E' || e.episode_number || CASE WHEN e.id % 10 < 3 THEN '.GERMAN' WHEN e.id % 20 = 5 THEN '.ENGLISH' ELSE '' END || '.1080p.WEB.mkv', 1000
         FROM titles e JOIN titles se ON se.id = e.parent_id JOIN titles sh ON sh.id = se.parent_id WHERE e.kind = 'episode'",
    )
    .bind(src.0)
    .execute(pool)
    .await
    .unwrap();
    // Turning it on starts the pass in the background; a second one waits for it and finds nothing left.
    let started = std::time::Instant::now();
    t.put_ok("/admin/language-hiding", json!({"enabled": true}))
        .await;
    tachyon_api::langhide::apply(pool).await.unwrap();
    let took = started.elapsed();
    let c = t.counts().await;
    eprintln!("40,000 episodes judged in {took:?}; counts {c}");
    assert_eq!(c["pending"], 0);
    assert!(
        c["unknown"].as_i64().unwrap() < 40_000,
        "inference decided episodes of shows with some evidence"
    );
    t.finish().await;
}

#[tokio::test]
async fn marking_the_wrong_language_hides_that_copy_and_asks_for_english() {
    let t = t!();
    let (movies, _shows, _hallo, show) = seed(&t).await;
    t.native_requests().await;
    t.put_ok("/admin/language-hiding", json!({"enabled": true}))
        .await;
    // A film whose tracks claim English but whose audio is really something else.
    let film = t.movie(movies, "Mislabelled", &["eng"]).await;
    sqlx::query("UPDATE titles SET tmdb_id = 5151 WHERE id = $1")
        .bind(film.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    t.judge().await;
    assert!(!t.verdict(film).await.0);

    let v = t
        .post_ok(&format!("/titles/{}/wrong-language", film.0), json!({}))
        .await;
    assert_eq!(v["marked"], 1);
    assert_eq!(v["hidden"], true);
    assert_eq!(v["request"]["made"], true);
    let (hidden, _, source, ..) = t.verdict(film).await;
    assert!(hidden);
    assert_eq!(source.as_deref(), Some("manual"));
    let want: Option<String> =
        sqlx::query_scalar("SELECT want_audio FROM media_requests WHERE tmdb_id = 5151")
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert_eq!(want.as_deref(), Some("en"));

    // The English copy arrives: the film is back, the marked copy stays marked.
    let src = t
        .cat
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    t.file(
        src,
        "/m/Mislabelled.2020.1080p.ENGLISH.mkv",
        film,
        &["eng"],
        json!({}),
    )
    .await;
    t.judge().await;
    assert!(!t.verdict(film).await.0);

    // One season of a show: only its episodes, and the request names them.
    let s1: i64 =
        sqlx::query_scalar("SELECT id FROM titles WHERE parent_id = $1 AND season_number = 1")
            .bind(show.0)
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    let v = t
        .post_ok(&format!("/titles/{s1}/wrong-language"), json!({}))
        .await;
    assert!(v["marked"].as_u64().unwrap() >= 1);
    let other_seasons_hidden: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM titles e JOIN titles se ON se.id = e.parent_id WHERE se.parent_id = $1 AND se.season_number <> 1 AND e.lang_source = 'manual'",
    )
    .bind(show.0)
    .fetch_one(t.cat.pool())
    .await
    .unwrap();
    assert_eq!(other_seasons_hidden, 0, "other seasons are not marked");
    let eps: Value = sqlx::query_scalar("SELECT episodes FROM media_requests WHERE tmdb_id = 900")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert!(
        eps.as_array().unwrap().iter().all(|e| e["season"] == 1),
        "{eps}"
    );

    // Taking the mark off undoes it.
    let (code, v) = t
        .call("DELETE", &format!("/titles/{s1}/wrong-language"), None)
        .await;
    assert_eq!(code, StatusCode::OK, "{v}");
    assert!(v["unmarked"].as_u64().unwrap() >= 1);
    // The marks are on files: the show's are gone, the film's old copy keeps its own.
    let marks: Vec<i64> = sqlx::query_scalar(
        "SELECT f.title_id FROM lang_wrong_files w JOIN files f ON f.id = w.file_id",
    )
    .fetch_all(t.cat.pool())
    .await
    .unwrap();
    assert_eq!(
        marks,
        vec![film.0],
        "only the film's old copy is still marked"
    );
    assert_eq!(
        t.call("POST", "/titles/999999/wrong-language", None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    t.finish().await;
}
