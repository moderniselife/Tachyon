//! Metadata editing: manual edits and locks, fix match against a mock TMDB, artwork, split and
//! merge, and the review list, against a real Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a
//! note when unset or unreachable).

use std::collections::HashMap;
use std::io::Cursor;
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, Query};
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

fn png() -> Vec<u8> {
    let img = image::RgbImage::from_pixel(40, 60, image::Rgb([200, 30, 30]));
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

// ---- mock TMDB --------------------------------------------------------------------------

fn movie(id: i64, title: &str, year: i32) -> Value {
    json!({"id": id, "title": title, "overview": format!("About {title}."), "tagline": format!("Tagline of {title}"), "release_date": format!("{year}-05-01"),
           "runtime": 120, "vote_average": 7.5, "imdb_id": format!("tt00000{id}"), "poster_path": format!("/poster{id}.jpg"), "backdrop_path": format!("/back{id}.jpg"),
           "genres": [{"id": 28, "name": "Action"}], "production_companies": [{"id": 1, "name": "Studio"}]})
}

fn key_ok(q: &HashMap<String, String>) -> bool {
    q.get("api_key").map(String::as_str) == Some("key")
}

async fn mock_search(
    Path(kind): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !key_ok(&q) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let query = q.get("query").cloned().unwrap_or_default().to_lowercase();
    let body = match (kind.as_str(), query.as_str()) {
        ("movie", "the matrix") => json!({"results": [
            {"id": 603, "title": "The Matrix", "release_date": "1999-03-30", "popularity": 80.0, "poster_path": "/poster603.jpg", "overview": "A hacker."},
            {"id": 604, "title": "The Matrix Reloaded", "release_date": "2003-05-15", "popularity": 50.0}]}),
        // two equally good candidates: an unsure match
        ("movie", "twin") => json!({"results": [
            {"id": 701, "title": "Twin", "release_date": "2001-01-01", "popularity": 5.0}, {"id": 702, "title": "Twin", "release_date": "2001-06-01", "popularity": 4.0}]}),
        ("tv", "one piece") => {
            json!({"results": [{"id": 37854, "name": "One Piece", "first_air_date": "1999-10-20", "popularity": 90.0, "poster_path": "/op.jpg"}]})
        }
        _ => json!({"results": []}),
    };
    Json(body).into_response()
}

async fn mock_movie(Path(id): Path<i64>, Query(q): Query<HashMap<String, String>>) -> Response {
    if !key_ok(&q) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match id {
        603 => Json(movie(603, "The Matrix", 1999)).into_response(),
        604 => Json(movie(604, "The Matrix Reloaded", 2003)).into_response(),
        701 => Json(movie(701, "Twin", 2001)).into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn mock_images(Path(id): Path<i64>, Query(q): Query<HashMap<String, String>>) -> Response {
    if !key_ok(&q) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(json!({"posters": [{"file_path": format!("/alt{id}.jpg"), "iso_639_1": "en", "vote_average": 6.0, "width": 1000}, {"file_path": "/de.jpg", "iso_639_1": "de", "vote_average": 9.0, "width": 1000}],
                "backdrops": [{"file_path": format!("/wide{id}.jpg"), "iso_639_1": null, "vote_average": 5.0, "width": 1920}], "logos": []}))
    .into_response()
}

async fn mock_tv(Path(id): Path<i64>, Query(q): Query<HashMap<String, String>>) -> Response {
    if !key_ok(&q) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if id != 37854 {
        return StatusCode::NOT_FOUND.into_response();
    }
    Json(json!({"id": 37854, "name": "One Piece", "overview": "Pirates.", "status": "Returning Series", "first_air_date": "1999-10-20", "episode_run_time": [24], "vote_average": 8.7,
                "genres": [{"id": 16, "name": "Animation"}], "poster_path": "/op.jpg", "backdrop_path": "/op_back.jpg",
                "seasons": [{"season_number": 1, "episode_count": 2, "name": "East Blue", "air_date": "1999-10-20"}]}))
    .into_response()
}

async fn mock_season(
    Path((id, n)): Path<(i64, i32)>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !key_ok(&q) || id != 37854 || n != 1 {
        return StatusCode::NOT_FOUND.into_response();
    }
    Json(json!({"season_number": 1, "name": "East Blue", "overview": "Luffy sets sail.", "episodes": [
        {"episode_number": 1, "season_number": 1, "name": "Romance Dawn", "overview": "Luffy sets out.", "air_date": "1999-10-20", "runtime": 24},
        {"episode_number": 2, "season_number": 1, "name": "The Great Swordsman", "overview": "Zoro.", "air_date": "1999-11-17", "runtime": 24}]}))
    .into_response()
}

async fn mock_image() -> Response {
    ([("content-type", "image/png")], png()).into_response()
}

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

async fn tmdb_mock() -> String {
    serve(
        Router::new()
            .route("/3/search/:kind", get(mock_search))
            .route("/3/movie/:id", get(mock_movie))
            .route("/3/movie/:id/images", get(mock_images))
            .route("/3/tv/:id", get(mock_tv))
            .route("/3/tv/:id/season/:n", get(mock_season))
            .route("/t/p/:size/:file", get(mock_image)),
    )
    .await
}

// ---- harness ----------------------------------------------------------------------------

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: String,
    enricher: Option<Enricher>,
    _art_dir: tempfile::TempDir,
}

impl T {
    async fn new(with_tmdb: bool) -> Option<Self> {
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
            "tachyon_edit_{}_{}",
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
        let mut state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks),
        )
        .with_art(art.clone());
        let mut enricher = None;
        if with_tmdb {
            let base = tmdb_mock().await;
            let tmdb = TmdbClient::new(
                "key",
                Some(&format!("{base}/3")),
                Some(&format!("{base}/t/p")),
            )
            .unwrap();
            let e = Enricher::new(cat.pool().clone(), tmdb, art);
            enricher = Some(e.clone());
            state = state.with_enricher(e);
        }
        let mut t = Self {
            app: Router::new().nest("/api/v1", router(state)),
            cat,
            admin,
            name,
            token: String::new(),
            enricher,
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

    async fn send(&self, req: Request<Body>) -> (StatusCode, Value) {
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
        self.send(req).await
    }

    async fn upload(&self, path: &str, bytes: &[u8]) -> (StatusCode, Value) {
        let boundary = "XBOUNDARYX";
        let mut body = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"p.png\"\r\nContent-Type: image/png\r\n\r\n").into_bytes();
        body.extend_from_slice(bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let req = Request::builder()
            .method("POST")
            .uri(format!("/api/v1{path}"))
            .header("authorization", format!("Bearer {}", self.token))
            .header(
                "content-type",
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(Body::from(body))
            .unwrap();
        self.send(req).await
    }

    async fn movie(&self, name: &str, year: i32) -> i64 {
        self.cat
            .upsert_movie(&NewTitle {
                year: Some(year),
                ..NewTitle::new(name)
            })
            .await
            .unwrap()
            .0
    }

    async fn profile(&self) -> i64 {
        sqlx::query_scalar("SELECT id FROM profiles ORDER BY id LIMIT 1")
            .fetch_one(self.cat.pool())
            .await
            .unwrap()
    }

    async fn meta(&self, id: i64) -> Value {
        sqlx::query_scalar("SELECT metadata FROM titles WHERE id = $1")
            .bind(id)
            .fetch_one(self.cat.pool())
            .await
            .unwrap()
    }
}

macro_rules! t {
    ($tmdb:expr) => {
        match T::new($tmdb).await {
            Some(t) => t,
            None => return,
        }
    };
}

fn locked(v: &Value) -> Vec<String> {
    let mut l: Vec<String> = v["lockedFields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().to_owned())
        .collect();
    l.sort();
    l
}

// ---- tests ------------------------------------------------------------------------------

#[tokio::test]
async fn editing_locks_fields_and_enrichment_leaves_them_alone() {
    let t = t!(true);
    let id = t.movie("The Matrix", 1999).await;
    let (st, v) = t
        .call("PATCH", &format!("/admin/titles/{id}"), Some(json!({"title": "Matrix, The", "overview": "My own words.", "genres": ["Cult", "Sci-Fi"], "tagline": "", "year": 1998, "contentRating": "M"})))
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["title"], "Matrix, The");
    assert_eq!(v["year"], 1998);
    assert_eq!(v["genres"], json!(["Cult", "Sci-Fi"]));
    assert_eq!(
        locked(&v),
        [
            "contentRating",
            "genres",
            "overview",
            "tagline",
            "title",
            "year"
        ]
    );

    // Enrichment (TMDB knows this film) fills what is not locked and leaves the rest.
    let e = t.enricher.as_ref().unwrap();
    sqlx::query("UPDATE titles SET tmdb_id = 603 WHERE id = $1")
        .bind(id)
        .execute(t.cat.pool())
        .await
        .unwrap();
    e.enrich_title(id).await.unwrap();
    let (_, v) = t
        .call("GET", &format!("/admin/titles/{id}/edit"), None)
        .await;
    assert_eq!(v["overview"], "My own words.");
    assert_eq!(v["genres"], json!(["Cult", "Sci-Fi"]));
    assert_eq!(v["contentRating"], "M");
    assert_eq!(v["title"], "Matrix, The");
    assert_eq!(v["year"], 1998);
    assert_eq!(
        v["tagline"],
        Value::Null,
        "a locked empty tagline stays empty"
    );
    assert!(
        v["poster"].as_str().is_some(),
        "unlocked artwork is still filled from TMDB"
    );
    assert_eq!(
        v["studios"],
        json!(["Studio"]),
        "unlocked fields are enriched"
    );

    // Unlock the overview and genres: the next enrichment refreshes them.
    let (st, v) = t
        .call(
            "POST",
            &format!("/admin/titles/{id}/unlock"),
            Some(json!({"fields": ["overview", "genres"]})),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(locked(&v), ["contentRating", "tagline", "title", "year"]);
    let (st, _) = t
        .call(
            "POST",
            &format!("/admin/titles/{id}/unlock"),
            Some(json!({"fields": ["nonsense"]})),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (_, v) = t
        .call(
            "POST",
            &format!("/admin/titles/{id}/unlock"),
            Some(json!({"fields": ["all"]})),
        )
        .await;
    assert!(locked(&v).is_empty());
    t.finish().await;
}

#[tokio::test]
async fn edit_validation_and_kinds() {
    let t = t!(false);
    let id = t.movie("Heat", 1995).await;
    for bad in [
        json!({}),
        json!({"nope": 1}),
        json!({"year": 1500}),
        json!({"title": ""}),
        json!({"genres": "x"}),
        json!({"imdbId": "12"}),
        json!({"poster": "http://x"}),
        json!({"tmdbId": null}),
    ] {
        let (st, v) = t
            .call("PATCH", &format!("/admin/titles/{id}"), Some(bad.clone()))
            .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{bad} -> {v}");
    }
    // Works without a TMDB key; the sort name follows the title unless set by hand.
    let (st, v) = t
        .call(
            "PATCH",
            &format!("/admin/titles/{id}"),
            Some(json!({"title": "The Heat", "imdbId": "tt0113277", "tvdbId": 9})),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["sortTitle"], "heat");
    assert_eq!(
        (v["imdbId"].as_str(), v["tvdbId"].as_i64()),
        (Some("tt0113277"), Some(9))
    );
    let (_, v) = t
        .call(
            "PATCH",
            &format!("/admin/titles/{id}"),
            Some(json!({"sortTitle": "Zed"})),
        )
        .await;
    assert_eq!(v["sortTitle"], "zed", "sort names are lower case");
    let (_, v) = t
        .call(
            "PATCH",
            &format!("/admin/titles/{id}"),
            Some(json!({"title": "Heat Again"})),
        )
        .await;
    assert_eq!(v["sortTitle"], "zed", "a hand-set sort title stays");
    // Removing artwork
    let (_, v) = t
        .call(
            "PATCH",
            &format!("/admin/titles/{id}"),
            Some(json!({"poster": null})),
        )
        .await;
    assert!(locked(&v).contains(&"poster".to_string()));
    // Episodes only have title, overview and poster.
    let show = t.cat.upsert_show(&NewTitle::new("S")).await.unwrap();
    let season = t
        .cat
        .upsert_season(show, 1, &NewTitle::new(""))
        .await
        .unwrap();
    let ep = t
        .cat
        .upsert_episode(season, 1, &NewTitle::new("Pilot"))
        .await
        .unwrap();
    let (st, _) = t
        .call(
            "PATCH",
            &format!("/admin/titles/{}", ep.0),
            Some(json!({"genres": ["x"]})),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, v) = t
        .call(
            "PATCH",
            &format!("/admin/titles/{}", ep.0),
            Some(json!({"title": "The Pilot", "overview": "First."})),
        )
        .await;
    assert_eq!(
        (st, v["title"].as_str()),
        (StatusCode::OK, Some("The Pilot"))
    );
    // Another title with the same name and year (and no TMDB id) is a conflict.
    let other = t.movie("Ronin", 1998).await;
    let (st, _) = t
        .call(
            "PATCH",
            &format!("/admin/titles/{other}"),
            Some(json!({"title": "Heat Again", "year": 1995})),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    // Admin only.
    let plain = t.cat.create_user("kid", "x", &json!({})).await.unwrap();
    let tok =
        Tokens::new(b"test-key".to_vec(), 3600).issue(plain.0, 0, chrono::Utc::now().timestamp());
    let req = Request::builder()
        .method("PATCH")
        .uri(format!("/api/v1/admin/titles/{id}"))
        .header("authorization", format!("Bearer {tok}"))
        .header("content-type", "application/json")
        .body(Body::from("{\"title\":\"x\"}"))
        .unwrap();
    assert_eq!(t.send(req).await.0, StatusCode::FORBIDDEN);
    t.finish().await;
}

#[tokio::test]
async fn search_needs_tmdb_but_everything_else_does_not() {
    let t = t!(false);
    let id = t.movie("The Matrix", 1999).await;
    let (st, v) = t
        .call(
            "GET",
            &format!("/admin/titles/{id}/match/search?q=matrix"),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
    assert!(v["error"]["message"]
        .as_str()
        .unwrap()
        .contains("TMDB API key"));
    assert_eq!(
        t.call(
            "POST",
            &format!("/admin/titles/{id}/match"),
            Some(json!({"tmdbId": 603}))
        )
        .await
        .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    assert_eq!(
        t.call("GET", &format!("/admin/titles/{id}/images"), None)
            .await
            .0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    let (_, v) = t
        .call("GET", &format!("/admin/titles/{id}/edit"), None)
        .await;
    assert_eq!(v["tmdbConfigured"], false);
    // Unmatch and the review list work without a key.
    assert_eq!(
        t.call("POST", &format!("/admin/titles/{id}/unmatch"), None)
            .await
            .0,
        StatusCode::OK
    );
    let (_, r) = t.call("GET", "/admin/review/matches", None).await;
    assert_eq!(r["tmdbConfigured"], false);
    assert_eq!(r["items"][0]["reason"], "unmatched");
    // Manual artwork upload works too.
    let (st, v) = t
        .upload(
            &format!("/admin/titles/{id}/artwork/upload?slot=poster"),
            &png(),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(v["poster"].as_str().unwrap().starts_with("/api/v1/art/"));
    assert!(locked(&v).contains(&"poster".to_string()));
    let (st, _) = t
        .upload(
            &format!("/admin/titles/{id}/artwork/upload?slot=poster"),
            b"not an image",
        )
        .await;
    assert_eq!(st, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let (st, _) = t
        .upload(
            &format!("/admin/titles/{id}/artwork/upload?slot=banner"),
            &png(),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    t.finish().await;
}

#[tokio::test]
async fn fix_match_rematches_respecting_locks_and_chooses_artwork() {
    let t = t!(true);
    // Wrongly matched to the sequel's neighbour: it is called "The Matrix" but is Reloaded.
    let id = t.movie("The Matrix", 2003).await;
    sqlx::query("UPDATE titles SET tmdb_id = 603 WHERE id = $1")
        .bind(id)
        .execute(t.cat.pool())
        .await
        .unwrap();
    t.enricher.as_ref().unwrap().enrich_title(id).await.unwrap();
    let (_, v) = t
        .call("GET", &format!("/admin/titles/{id}/edit"), None)
        .await;
    assert_eq!(v["overview"], "About The Matrix.");
    t.call(
        "PATCH",
        &format!("/admin/titles/{id}"),
        Some(json!({"tagline": "Mine"})),
    )
    .await;

    let (st, v) = t
        .call(
            "GET",
            &format!("/admin/titles/{id}/match/search?q=the%20matrix"),
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["results"][1]["tmdbId"], 604);
    assert_eq!(v["results"][0]["year"], 1999);
    assert!(v["results"][0]["poster"]
        .as_str()
        .unwrap()
        .contains("/t/p/w185/poster603.jpg"));
    // A show cannot be matched with a movie result.
    let (st, _) = t
        .call(
            "POST",
            &format!("/admin/titles/{id}/match"),
            Some(json!({"tmdbId": 604, "kind": "show"})),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = t
        .call(
            "POST",
            &format!("/admin/titles/{id}/match"),
            Some(json!({"tmdbId": 999999})),
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    let (st, v) = t
        .call(
            "POST",
            &format!("/admin/titles/{id}/match"),
            Some(json!({"tmdbId": 604, "kind": "movie"})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["tmdbId"], 604);
    assert_eq!(v["title"], "The Matrix Reloaded");
    assert_eq!(v["year"], 2003);
    assert_eq!(
        v["overview"], "About The Matrix Reloaded.",
        "old overview replaced"
    );
    assert_eq!(v["tagline"], "Mine", "locked tagline kept");
    assert_eq!(v["imdbId"], "tt00000604");
    assert!(v["lockedFields"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f == "tmdbId"));
    assert_eq!(v["match"]["source"], "manual");
    // The ingest key is unchanged, so later files of the old name still land here.
    let (mk, my): (Option<String>, Option<i32>) =
        sqlx::query_as("SELECT match_key, match_year FROM titles WHERE id = $1")
            .bind(id)
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert_eq!((mk.as_deref(), my), (Some("the matrix"), Some(2003)));

    // Another title owns TMDB 603 now: matching to it clashes and names the title to merge with.
    let other = t.movie("Matrix Original", 1999).await;
    let (st, v) = t
        .call(
            "POST",
            &format!("/admin/titles/{other}/match"),
            Some(json!({"tmdbId": 604})),
        )
        .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(v["error"]["code"], "duplicate_match");
    assert_eq!(v["error"]["data"]["titleId"], id.to_string());

    // Artwork choices from TMDB (English and neutral ones only), then choose one.
    let (st, v) = t
        .call("GET", &format!("/admin/titles/{id}/images"), None)
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["posters"].as_array().unwrap().len(), 1);
    assert_eq!(v["posters"][0]["path"], "/alt604.jpg");
    assert_eq!(v["backdrops"][0]["path"], "/wide604.jpg");
    let (st, v) = t
        .call(
            "POST",
            &format!("/admin/titles/{id}/artwork"),
            Some(json!({"slot": "backdrop", "tmdbPath": "/wide604.jpg"})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(v["backdrop"].as_str().unwrap().starts_with("/api/v1/art/"));
    assert!(locked(&v).contains(&"backdrop".to_string()));
    let (st, _) = t
        .call(
            "POST",
            &format!("/admin/titles/{id}/artwork"),
            Some(json!({"slot": "poster", "tmdbPath": "/../etc"})),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // A later re-match keeps the chosen backdrop.
    let b = v["backdrop"].clone();
    let (_, v) = t
        .call(
            "POST",
            &format!("/admin/titles/{id}/match"),
            Some(json!({"tmdbId": 604})),
        )
        .await;
    assert_eq!(v["backdrop"], b);
    t.finish().await;
}

#[tokio::test]
async fn rematching_a_show_keeps_its_seasons_and_episodes_by_number() {
    let t = t!(true);
    let show = t
        .cat
        .upsert_show(&NewTitle {
            year: Some(1999),
            ..NewTitle::new("One Piece")
        })
        .await
        .unwrap();
    let s1 = t
        .cat
        .upsert_season(show, 1, &NewTitle::new(""))
        .await
        .unwrap();
    let e1 = t
        .cat
        .upsert_episode(s1, 1, &NewTitle::new("Episode 1"))
        .await
        .unwrap();
    let e2 = t
        .cat
        .upsert_episode(s1, 2, &NewTitle::new("Episode 2"))
        .await
        .unwrap();
    let e3 = t
        .cat
        .upsert_episode(s1, 3, &NewTitle::new("Episode 3"))
        .await
        .unwrap();
    t.call(
        "PATCH",
        &format!("/admin/titles/{}", e2.0),
        Some(json!({"title": "My name for two"})),
    )
    .await;
    t.enricher
        .as_ref()
        .unwrap()
        .enrich_title(show.0)
        .await
        .unwrap();
    let name = |id: TitleId| {
        let pool = t.cat.pool().clone();
        async move {
            sqlx::query_scalar::<_, String>("SELECT name FROM titles WHERE id = $1")
                .bind(id.0)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(name(e1).await, "Romance Dawn");
    assert_eq!(
        name(e2).await,
        "My name for two",
        "locked episode title kept"
    );

    let (st, v) = t
        .call(
            "POST",
            &format!("/admin/titles/{}/match", show.0),
            Some(json!({"tmdbId": 37854, "kind": "show"})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let (parent, season_no): (i64, i32) =
        sqlx::query_as("SELECT parent_id, season_number FROM titles WHERE id = $1")
            .bind(s1.0)
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert_eq!((parent, season_no), (show.0, 1));
    assert_eq!(name(e1).await, "Romance Dawn");
    assert_eq!(name(e2).await, "My name for two");
    assert_eq!(
        name(e3).await,
        "Episode 3",
        "an episode TMDB lacks is left alone"
    );
    let ov: Option<String> = sqlx::query_scalar("SELECT overview FROM titles WHERE id = $1")
        .bind(e1.0)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(ov.as_deref(), Some("Luffy sets out."));
    let n: i64 =
        sqlx::query_scalar("SELECT count(*) FROM titles WHERE parent_id = $1 OR parent_id = $2")
            .bind(show.0)
            .bind(s1.0)
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert_eq!(n, 4);
    t.finish().await;
}

#[tokio::test]
async fn unmatch_clears_tmdb_data_and_lists_the_title_for_review() {
    let t = t!(true);
    let id = t.movie("The Matrix", 1999).await;
    t.enricher.as_ref().unwrap().enrich_title(id).await.unwrap();
    t.call(
        "PATCH",
        &format!("/admin/titles/{id}"),
        Some(json!({"overview": "Kept."})),
    )
    .await;
    let (_, r) = t.call("GET", "/admin/review/matches", None).await;
    assert_eq!(r["total"], 0, "a confident match is not listed");
    let (st, v) = t
        .call("POST", &format!("/admin/titles/{id}/unmatch"), None)
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["tmdbId"], Value::Null);
    assert_eq!(v["overview"], "Kept.", "locked field survives");
    assert_eq!(v["tagline"], Value::Null);
    assert_eq!(v["poster"], Value::Null);
    let (_, r) = t.call("GET", "/admin/review/matches", None).await;
    assert_eq!(
        (
            r["total"].as_i64(),
            r["items"][0]["titleId"].as_str(),
            r["items"][0]["reason"].as_str()
        ),
        (Some(1), Some(id.to_string().as_str()), Some("unmatched"))
    );
    // Dismiss takes it off the list.
    t.call("POST", &format!("/admin/titles/{id}/match/dismiss"), None)
        .await;
    let (_, r) = t.call("GET", "/admin/review/matches", None).await;
    assert_eq!(r["total"], 0);
    t.finish().await;
}

#[tokio::test]
async fn automatic_matches_record_how_sure_they_were() {
    let t = t!(true);
    let sure = t.movie("The Matrix", 1999).await;
    let unsure = t.movie("Twin", 2001).await;
    let nothing = t.movie("Zzz Nothing", 2010).await;
    let e = t.enricher.as_ref().unwrap();
    for id in [sure, unsure, nothing] {
        e.enrich_title(id).await.unwrap();
    }
    let m = t.meta(sure).await;
    assert_eq!(
        (m["matchSource"].as_str(), m["matchConfidence"].as_f64()),
        (Some("auto"), Some(0.95))
    );
    // Two equally good candidates in the same year: below the threshold.
    let m = t.meta(unsure).await;
    assert!(m["matchConfidence"].as_f64().unwrap() < 0.7, "{m}");
    let (_, r) = t.call("GET", "/admin/review/matches", None).await;
    assert_eq!(r["total"], 2);
    assert_eq!(r["tmdbConfigured"], true);
    // Unmatched first, then least sure.
    assert_eq!(r["items"][0]["title"], "Zzz Nothing");
    assert_eq!(r["items"][0]["reason"], "unmatched");
    assert_eq!(r["items"][1]["title"], "Twin");
    assert_eq!(r["items"][1]["reason"], "low-confidence");
    // A lower threshold hides the unsure match.
    let (_, r) = t
        .call("GET", "/admin/review/matches?threshold=0.1", None)
        .await;
    assert_eq!(r["total"], 1);
    // Fixing it moves it off the list.
    let (st, _) = t
        .call(
            "POST",
            &format!("/admin/titles/{unsure}/match"),
            Some(json!({"tmdbId": 701})),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let (_, r) = t.call("GET", "/admin/review/matches", None).await;
    assert_eq!(r["total"], 1);
    t.finish().await;
}

/// Titles whose files are in no library (once the server has libraries) are not listed for a
/// match: nobody sees them and TMDB is not asked about them.
#[tokio::test]
async fn review_lists_only_titles_in_a_library() {
    let t = t!(true);
    let filed = t.movie("Zzz Nothing", 2010).await;
    let loose = t.movie("Zzz Nowhere", 2011).await;
    let e = t.enricher.as_ref().unwrap();
    for id in [filed, loose] {
        e.enrich_title(id).await.unwrap();
    }
    // no libraries at all: both are listed
    let (_, r) = t.call("GET", "/admin/review/matches", None).await;
    assert_eq!(r["total"], 2);
    let lib: i64 = sqlx::query_scalar(
        "INSERT INTO libraries (name, kind, rules) VALUES ('Movies', 'movies', '{}') RETURNING id",
    )
    .fetch_one(t.cat.pool())
    .await
    .unwrap();
    sqlx::query("UPDATE titles SET library_id = $2 WHERE id = $1")
        .bind(filed)
        .bind(lib)
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (_, r) = t.call("GET", "/admin/review/matches", None).await;
    assert_eq!(r["total"], 1);
    assert_eq!(r["items"][0]["titleId"], filed.to_string());
    t.finish().await;
}

async fn add_file(t: &T, src: SourceId, path: &str, title: i64, release: Value) -> FileId {
    let f = t
        .cat
        .upsert_file(src, path, 1_000_000, None, None, &release)
        .await
        .unwrap();
    t.cat.attach_file_to_title(f, TitleId(title)).await.unwrap();
    f
}

async fn watch(t: &T, profile: i64, title: i64, pos: i64, played: bool, plays: i32) {
    sqlx::query("INSERT INTO watch_state (profile_id, title_id, position_ms, played, play_count, last_played) VALUES ($1, $2, $3, $4, $5, now())")
        .bind(profile)
        .bind(title)
        .bind(pos)
        .bind(played)
        .bind(plays)
        .execute(t.cat.pool())
        .await
        .unwrap();
}

#[tokio::test]
async fn split_moves_one_version_into_its_own_title() {
    let t = t!(false);
    let src = t
        .cat
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let movie = t.movie("Heat", 1995).await;
    let a = add_file(
        &t,
        src,
        "m/Heat.1995.1080p.mkv",
        movie,
        json!({"title": "Heat", "year": 1995}),
    )
    .await;
    let b = add_file(
        &t,
        src,
        "m/Heat.2023.Documentary.1080p.mkv",
        movie,
        json!({"title": "Heat Documentary", "year": 2023}),
    )
    .await;
    let (st, v) = t
        .call(
            "POST",
            &format!("/admin/files/{}/split", b.0),
            Some(json!({})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        (v["title"].as_str(), v["year"].as_i64()),
        (Some("Heat Documentary"), Some(2023))
    );
    let new: i64 = v["titleId"].as_str().unwrap().parse().unwrap();
    let owner = |f: FileId| {
        let pool = t.cat.pool().clone();
        async move {
            sqlx::query_scalar::<_, Option<i64>>("SELECT title_id FROM files WHERE id = $1")
                .bind(f.0)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(owner(a).await, Some(movie));
    assert_eq!(owner(b).await, Some(new));
    // Splitting again with the same name clashes; a name given in the request avoids that.
    let c = add_file(
        &t,
        src,
        "m/Heat.2023.Documentary.720p.mkv",
        movie,
        json!({"title": "Heat Documentary", "year": 2023}),
    )
    .await;
    assert_eq!(
        t.call("POST", &format!("/admin/files/{}/split", c.0), None)
            .await
            .0,
        StatusCode::CONFLICT
    );
    let (st, _) = t
        .call(
            "POST",
            &format!("/admin/files/{}/split", c.0),
            Some(json!({"name": "Heat: The Making", "year": 2023})),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        t.call("POST", "/admin/files/99999/split", None).await.0,
        StatusCode::NOT_FOUND
    );
    t.finish().await;
}

#[tokio::test]
async fn merge_moves_files_watch_state_and_favourites() {
    let t = t!(false);
    let src = t
        .cat
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let p1 = t.profile().await;
    let p2: i64 = sqlx::query_scalar("INSERT INTO profiles (user_id, name) SELECT user_id, 'second' FROM profiles WHERE id = $1 RETURNING id").bind(p1).fetch_one(t.cat.pool()).await.unwrap();
    let keep = t.movie("Heat", 1995).await;
    let dupe = t.movie("Heat (alt)", 1995).await;
    let f1 = add_file(&t, src, "m/a.mkv", keep, json!({})).await;
    let f2 = add_file(&t, src, "m/b.mkv", dupe, json!({})).await;
    // p1 watched both partly (furthest and counts combine); p2 only the duplicate and favourited it.
    watch(&t, p1, keep, 1000, false, 1).await;
    watch(&t, p1, dupe, 5000, true, 2).await;
    watch(&t, p2, dupe, 700, false, 1).await;
    sqlx::query("INSERT INTO user_favorites (profile_id, title_id) VALUES ($1, $2)")
        .bind(p2)
        .bind(dupe)
        .execute(t.cat.pool())
        .await
        .unwrap();
    sqlx::query("INSERT INTO user_watchlist (profile_id, title_id) VALUES ($1, $2), ($1, $3)")
        .bind(p1)
        .bind(keep)
        .bind(dupe)
        .execute(t.cat.pool())
        .await
        .unwrap();

    assert_eq!(
        t.call(
            "POST",
            &format!("/admin/titles/{dupe}/merge"),
            Some(json!({"into": dupe.to_string()}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let (st, v) = t
        .call(
            "POST",
            &format!("/admin/titles/{dupe}/merge"),
            Some(json!({"into": keep.to_string()})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["id"], keep.to_string());
    assert_eq!(v["files"], 2);
    let gone: i64 = sqlx::query_scalar("SELECT count(*) FROM titles WHERE id = $1")
        .bind(dupe)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(gone, 0);
    for f in [f1, f2] {
        let o: Option<i64> = sqlx::query_scalar("SELECT title_id FROM files WHERE id = $1")
            .bind(f.0)
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
        assert_eq!(o, Some(keep));
    }
    let ws = |p: i64| {
        let pool = t.cat.pool().clone();
        async move {
            sqlx::query_as::<_, (i64, bool, i32)>("SELECT position_ms, played, play_count FROM watch_state WHERE profile_id = $1 AND title_id = $2").bind(p).bind(keep).fetch_one(&pool).await.unwrap()
        }
    };
    assert_eq!(ws(p1).await, (5000, true, 3));
    assert_eq!(ws(p2).await, (700, false, 1));
    let fav: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM user_favorites WHERE profile_id = $1 AND title_id = $2",
    )
    .bind(p2)
    .bind(keep)
    .fetch_one(t.cat.pool())
    .await
    .unwrap();
    assert_eq!(fav, 1);
    let wl: i64 = sqlx::query_scalar("SELECT count(*) FROM user_watchlist WHERE title_id = $1")
        .bind(keep)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(wl, 1);
    // Kinds must agree.
    let show = t.cat.upsert_show(&NewTitle::new("Show")).await.unwrap();
    assert_eq!(
        t.call(
            "POST",
            &format!("/admin/titles/{keep}/merge"),
            Some(json!({"into": show.0.to_string()}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    t.finish().await;
}

#[tokio::test]
async fn merging_shows_merges_seasons_and_episodes_by_number() {
    let t = t!(false);
    let src = t
        .cat
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let p = t.profile().await;
    let mk = |name: &'static str| {
        let c = t.cat.clone();
        async move {
            let show = c.upsert_show(&NewTitle::new(name)).await.unwrap();
            let s1 = c.upsert_season(show, 1, &NewTitle::new("")).await.unwrap();
            (show, s1)
        }
    };
    let (keep, keep_s1) = mk("Show A").await;
    let (dupe, dupe_s1) = mk("Show A (alt)").await;
    let k1 = t
        .cat
        .upsert_episode(keep_s1, 1, &NewTitle::new("One"))
        .await
        .unwrap();
    let d1 = t
        .cat
        .upsert_episode(dupe_s1, 1, &NewTitle::new("One"))
        .await
        .unwrap();
    let d2 = t
        .cat
        .upsert_episode(dupe_s1, 2, &NewTitle::new("Two"))
        .await
        .unwrap();
    let dupe_s2 = t
        .cat
        .upsert_season(dupe, 2, &NewTitle::new(""))
        .await
        .unwrap();
    let d21 = t
        .cat
        .upsert_episode(dupe_s2, 1, &NewTitle::new("Next"))
        .await
        .unwrap();
    let f = add_file(&t, src, "s/d2.mkv", d2.0, json!({})).await;
    watch(&t, p, d1.0, 0, true, 1).await;
    watch(&t, p, d2.0, 300, false, 1).await;
    let (st, v) = t
        .call(
            "POST",
            &format!("/admin/titles/{}/merge", dupe.0),
            Some(json!({"into": keep.0.to_string()})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let rows: Vec<(i32, i32)> = sqlx::query_as("SELECT se.season_number, e.episode_number FROM titles se JOIN titles e ON e.parent_id = se.id WHERE se.parent_id = $1 ORDER BY 1, 2").bind(keep.0).fetch_all(t.cat.pool()).await.unwrap();
    assert_eq!(rows, vec![(1, 1), (1, 2), (2, 1)]);
    let _ = (k1, d21);
    let (parent, season): (i64, i32) = sqlx::query_as("SELECT t.parent_id, s.season_number FROM titles t JOIN titles s ON s.id = t.parent_id WHERE t.id = $1").bind(d2.0).fetch_one(t.cat.pool()).await.unwrap();
    assert_eq!((parent, season), (keep_s1.0, 1));
    let owner: Option<i64> = sqlx::query_scalar(
        "SELECT t.parent_id FROM files f JOIN titles t ON t.id = f.title_id WHERE f.id = $1",
    )
    .bind(f.0)
    .fetch_one(t.cat.pool())
    .await
    .unwrap();
    assert_eq!(owner, Some(keep_s1.0));
    // Watch state of the merged-away episode 1 moved onto the surviving episode 1.
    let played: bool = sqlx::query_scalar(
        "SELECT played FROM watch_state WHERE profile_id = $1 AND title_id = $2",
    )
    .bind(p)
    .bind(k1.0)
    .fetch_one(t.cat.pool())
    .await
    .unwrap();
    assert!(played);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM titles WHERE id = ANY($1)")
        .bind(vec![dupe.0, dupe_s1.0, d1.0])
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(left, 0);
    t.finish().await;
}

#[tokio::test]
async fn a_year_edit_does_not_make_ingest_file_a_second_title() {
    let t = t!(false);
    let id = t.movie("Heat", 1995).await;
    t.call(
        "PATCH",
        &format!("/admin/titles/{id}"),
        Some(json!({"year": 1996, "title": "Heat (Director's)"})),
    )
    .await;
    let keys = [TopLevelKey {
        match_key: "heat".into(),
        name: "Heat".into(),
        year: Some(1995),
        library_id: None,
    }];
    let found = t
        .cat
        .resolve_top_level_batch(TitleKind::Movie, &keys)
        .await
        .unwrap();
    assert_eq!(
        found[0].0, id,
        "the next file named Heat (1995) still lands on the edited title"
    );
    t.finish().await;
}

// ---- native requests (no Seerr) ----------------------------------------------------------

/// A stand-in SchroDrive: `/api/search` answers from a fixed list, `/api/add` records magnets.
async fn fake_schrodrive(added: Arc<std::sync::Mutex<Vec<String>>>) -> String {
    let add = added.clone();
    serve(
        Router::new()
            .route("/api/status", get(|| async { Json(json!({"ok": true})) }))
            .route(
                "/api/search",
                get(|Query(q): Query<HashMap<String, String>>| async move {
                    let term = q.get("q").cloned().unwrap_or_default();
                    let rel = |t: &str, gb: f64, seeders: u32| json!({"title": t, "size": (gb * 1e9) as u64, "seeders": seeders, "magnetUrl": format!("magnet:?xt=urn:btih:{}", t.len()), "indexer": "x"});
                    let results = match term.as_str() {
                        "the matrix reloaded 2003" => vec![rel("The.Matrix.Reloaded.2003.HDCAM", 1.0, 900), rel("The.Matrix.Reloaded.2003.1080p.BluRay", 9.0, 40), rel("The.Matrix.Reloaded.2003.720p", 4.0, 90)],
                        "one piece S01" => vec![rel("One.Piece.S01.1080p.WEB", 20.0, 30), rel("One.Piece.S01E01.1080p", 1.0, 50)],
                        "twin 2001" => vec![rel("Twin.2001.TS", 1.0, 5)],
                        _ => vec![],
                    };
                    Json(json!({"ok": true, "results": results}))
                }),
            )
            .route(
                "/api/add",
                axum::routing::post(move |Json(b): Json<Value>| async move {
                    add.lock().unwrap().push(b["name"].as_str().unwrap_or("").to_owned());
                    Json(json!({"ok": true}))
                }),
            ),
    )
    .await
}

#[tokio::test]
async fn native_requests_search_tmdb_and_send_releases_without_seerr() {
    let Some(t) = T::new(true).await else { return };
    let added = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sd = fake_schrodrive(added.clone()).await;
    assert_eq!(
        t.call("GET", "/requests/status", None).await.1["enabled"],
        false
    );
    let (s, v) = t
        .call("PUT", "/admin/requests/config", Some(json!({"enabled": true, "mode": "native", "indexer": {"kind": "schrodrive", "url": sd}, "client": {"kind": "schrodrive", "url": sd}})))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["mode"], "native");
    assert_eq!(
        t.call("GET", "/requests/status", None).await.1,
        json!({"enabled": true, "canRequest": true, "music": true, "books": true})
    );
    assert_eq!(
        t.call(
            "POST",
            "/admin/requests/test",
            Some(json!({"target": "indexer"}))
        )
        .await
        .1["ok"],
        true
    );
    assert_eq!(
        t.call(
            "POST",
            "/admin/requests/test",
            Some(json!({"target": "client"}))
        )
        .await
        .1["ok"],
        true
    );

    // Search is TMDB's (movies and shows, most popular first), marked with what the library has.
    let have = t.movie("The Matrix", 1999).await;
    sqlx::query("UPDATE titles SET tmdb_id = 603, playable = true WHERE id = $1")
        .bind(have)
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (s, v) = t.call("GET", "/requests/search?q=the%20matrix", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let items = v["items"].as_array().unwrap();
    assert_eq!(
        items
            .iter()
            .map(|i| i["tmdbId"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        [603, 604]
    );
    assert_eq!(
        (items[0]["status"].as_str(), items[0]["titleId"].as_str()),
        (Some("available"), Some(have.to_string().as_str()))
    );
    assert_eq!(items[1]["status"], "none");
    // The same search again is answered from the cache with the same result.
    assert_eq!(
        t.call("GET", "/requests/search?q=The%20Matrix", None)
            .await
            .1["items"],
        v["items"]
    );
    // A show's seasons are available by TMDB id, whether or not the library has it.
    let (s, seasons) = t.call("GET", "/requests/shows/37854/seasons", None).await;
    assert_eq!(s, StatusCode::OK, "{seasons}");
    assert_eq!(seasons["tmdbId"], 37854);

    // An admin's request is approved straight away; the worker picks the 1080p release (not the cam).
    let (s, v) = t
        .call(
            "POST",
            "/requests",
            Some(json!({"mediaType": "movie", "tmdbId": 604})),
        )
        .await;
    assert_eq!(
        (s, v["status"].as_str(), v["title"].as_str()),
        (
            StatusCode::OK,
            Some("approved"),
            Some("The Matrix Reloaded")
        ),
        "{v}"
    );
    let (_, v) = t
        .call(
            "POST",
            "/requests",
            Some(json!({"mediaType": "tv", "tmdbId": 37854})),
        )
        .await;
    assert_eq!(v["status"], "approved");
    let (_, v) = t
        .call(
            "POST",
            "/requests",
            Some(json!({"mediaType": "movie", "tmdbId": 701})),
        )
        .await;
    let twin = v["id"].as_str().unwrap().to_owned();
    assert_eq!(
        t.call(
            "POST",
            "/requests",
            Some(json!({"mediaType": "movie", "tmdbId": 99999}))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let e = t.enricher.clone().unwrap();
    tachyon_api::requests::tick(t.cat.pool(), Some(&e))
        .await
        .unwrap();
    assert_eq!(
        *added.lock().unwrap(),
        [
            "The.Matrix.Reloaded.2003.1080p.BluRay",
            "One.Piece.S01.1080p.WEB"
        ]
    );
    let list = t.call("GET", "/requests", None).await.1;
    let by = |id: i64| {
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["tmdbId"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(by(604)["status"], "sent");
    assert_eq!(
        by(604)["detail"],
        "Sent The.Matrix.Reloaded.2003.1080p.BluRay"
    );
    assert_eq!(by(37854)["status"], "sent");
    assert_eq!(by(701)["status"], "failed");
    assert_eq!(
        by(701)["detail"],
        "1 result found, none fit (1 cam, screener or sample)"
    );
    let search = t
        .call("GET", "/requests/search?q=the%20matrix", None)
        .await
        .1;
    assert_eq!(
        search["items"][1]["status"], "processing",
        "a sent request shows as on its way"
    );

    // A failure waits for its backoff; an admin retry runs it again at once.
    tachyon_api::requests::tick(t.cat.pool(), Some(&e))
        .await
        .unwrap();
    assert_eq!(added.lock().unwrap().len(), 2, "nothing new to send");
    assert_eq!(
        t.call("POST", &format!("/admin/requests/{twin}/retry"), None)
            .await
            .1["status"],
        "approved"
    );
    assert_eq!(
        t.call("POST", &format!("/admin/requests/{twin}/decline"), None)
            .await
            .1["status"],
        "declined"
    );
    assert_eq!(
        t.call("POST", &format!("/admin/requests/{twin}/nope"), None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    // Arriving in the library makes it available, whatever the worker was doing.
    let got = t.movie("The Matrix Reloaded", 2003).await;
    sqlx::query("UPDATE titles SET tmdb_id = 604, playable = true WHERE id = $1")
        .bind(got)
        .execute(t.cat.pool())
        .await
        .unwrap();
    tachyon_api::requests::tick(t.cat.pool(), Some(&e))
        .await
        .unwrap();
    let list = t.call("GET", "/requests", None).await.1;
    let r = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["tmdbId"] == 604)
        .unwrap()
        .clone();
    assert_eq!(
        (
            r["status"].as_str(),
            r["titleId"].as_str(),
            r["detail"].clone()
        ),
        (
            Some("available"),
            Some(got.to_string().as_str()),
            Value::Null
        )
    );
    let id = r["id"].as_str().unwrap();
    assert_eq!(
        t.call("POST", &format!("/admin/requests/{id}/retry"), None)
            .await
            .0,
        StatusCode::CONFLICT
    );

    // Secrets stay write-only.
    let cfg = t
        .call(
            "PUT",
            "/admin/requests/config",
            Some(json!({"indexer": {"kind": "prowlarr", "apiKey": "secret-ik"}})),
        )
        .await
        .1;
    assert!(!cfg.to_string().contains("secret-ik"));
    assert_eq!(cfg["indexer"]["hasKey"], true);
    t.finish().await;
}

#[tokio::test]
async fn automatic_matches_merge_titles_that_are_the_same_film_or_show() {
    let Some(t) = T::new(true).await else { return };
    let e = t.enricher.clone().unwrap();
    let src = t
        .cat
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    // The same film in two folders whose years disagree by one: two titles until matched.
    let a = t.movie("The Matrix", 1999).await;
    let b = t.movie("The Matrix", 2000).await;
    add_file(&t, src, "movies/The Matrix (1999)/m.mkv", a, json!({})).await;
    let fb = add_file(
        &t,
        src,
        "movies/The Matrix (2000)/m.remux.mkv",
        b,
        json!({}),
    )
    .await;
    let p = t.profile().await;
    watch(&t, p, b, 60_000, false, 1).await;
    e.enrich_title(a).await.unwrap();
    e.enrich_title(b).await.unwrap();
    let gone: Option<i64> = sqlx::query_scalar("SELECT id FROM titles WHERE id = $1")
        .bind(b)
        .fetch_optional(t.cat.pool())
        .await
        .unwrap();
    assert!(gone.is_none(), "merged into the matched one");
    let owner: i64 = sqlx::query_scalar("SELECT title_id FROM files WHERE id = $1")
        .bind(fb.0)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(owner, a, "its file is a version of the matched title now");
    let pos: i64 = sqlx::query_scalar("SELECT position_ms FROM watch_state WHERE title_id = $1")
        .bind(a)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(pos, 60_000, "watch state came along");

    // A show filed by year: "One Piece (2005)" is the One Piece that began in 1999.
    let show = t
        .cat
        .upsert_show(&NewTitle {
            year: Some(1999),
            ..NewTitle::new("One Piece")
        })
        .await
        .unwrap();
    let later = t
        .cat
        .upsert_show(&NewTitle {
            year: Some(2005),
            ..NewTitle::new("One Piece")
        })
        .await
        .unwrap();
    e.enrich_title(show.0).await.unwrap();
    e.enrich_title(later.0).await.unwrap();
    let left: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM titles WHERE kind = 'show' ORDER BY id")
            .fetch_all(t.cat.pool())
            .await
            .unwrap();
    assert_eq!(left, [show.0], "the year folder joined the show");

    // A split-out version stays split.
    let c = t.movie("The Matrix", 1998).await;
    sqlx::query("UPDATE titles SET match_key = 'split:1' WHERE id = $1")
        .bind(c)
        .execute(t.cat.pool())
        .await
        .unwrap();
    e.enrich_title(c).await.unwrap();
    let still: Option<i64> = sqlx::query_scalar("SELECT id FROM titles WHERE id = $1")
        .bind(c)
        .fetch_optional(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(still, Some(c));
    t.finish().await;
}
