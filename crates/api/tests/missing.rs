//! Missing seasons and episodes (`GET /titles/{id}/missing`) and requests for seasons and single
//! episodes, against a mock TMDB and a real Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a
//! note when unset or unreachable).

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

/// This week's trending: one the library has (900, a show), one already requested (901), one
/// without a poster, and three to suggest.
async fn mock_trending() -> Json<Value> {
    Json(json!({"results": [
        {"id": 900, "media_type": "tv", "name": "Lost Show", "poster_path": "/l.jpg", "first_air_date": "2000-01-01"},
        {"id": 901, "media_type": "movie", "title": "Asked For", "poster_path": "/a.jpg", "release_date": "2024-05-01"},
        {"id": 902, "media_type": "movie", "title": "No Poster", "release_date": "2024-05-01"},
        {"id": 903, "media_type": "movie", "title": "Fresh Film", "poster_path": "/f.jpg", "release_date": "2025-02-01"},
        {"id": 904, "media_type": "tv", "name": "Fresh Show", "poster_path": "/s.jpg", "first_air_date": "2023-09-09"},
        {"id": 905, "media_type": "person", "name": "Someone"},
        {"id": 906, "media_type": "movie", "title": "Another Film", "poster_path": "/g.jpg", "release_date": "2021-01-01"}
    ]}))
}

async fn mock_discover_movie() -> Json<Value> {
    Json(json!({"results": [
        {"id": 910, "title": "Funny One", "poster_path": "/1.jpg", "release_date": "2019-01-01"},
        {"id": 911, "title": "Funny Two", "poster_path": "/2.jpg", "release_date": "2020-01-01"}
    ]}))
}

async fn mock_discover_tv() -> Json<Value> {
    Json(json!({"results": [
        {"id": 920, "name": "Sitcom", "poster_path": "/3.jpg", "first_air_date": "2010-01-01"}
    ]}))
}

/// TMDB search: the titles a Netflix file names (anything else finds nothing).
async fn mock_search(
    Path(kind): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Json<Value> {
    let query = q.get("query").cloned().unwrap_or_default();
    let r = match (kind.as_str(), query.as_str()) {
        ("movie", "Home Film") => json!([{"id": 930, "title": "Home Film"}]),
        ("tv", "Lost Show") => json!([{"id": 900, "name": "Lost Show"}]),
        ("tv", "Elsewhere Show") => {
            json!([{"id": 999, "name": "Elsewhere Show Returns"}, {"id": 940, "name": "Elsewhere Show"}])
        }
        _ => json!([]),
    };
    Json(json!({ "results": r }))
}

/// Shows like Elsewhere Show (940): one the library has, and four to suggest.
async fn mock_tv_recs(Path(id): Path<i64>) -> Response {
    if id != 940 {
        return StatusCode::NOT_FOUND.into_response();
    }
    Json(json!({"results": [
        {"id": 900, "name": "Lost Show", "poster_path": "/l.jpg"},
        {"id": 941, "name": "Like One", "poster_path": "/41.jpg"},
        {"id": 942, "name": "Like Two", "poster_path": "/42.jpg"},
        {"id": 943, "name": "Like Three", "poster_path": "/43.jpg"},
        {"id": 940, "name": "Elsewhere Show", "poster_path": "/40.jpg"}
    ]}))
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
            "tachyon_missing_{}_{}",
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
                .route("/3/trending/all/week", get(mock_trending))
                .route("/3/discover/movie", get(mock_discover_movie))
                .route("/3/discover/tv", get(mock_discover_tv))
                .route("/3/search/:kind", get(mock_search))
                .route("/3/tv/:id/recommendations", get(mock_tv_recs))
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

    /// The show with S1E1 and S2E1 on disk (episodes carry files), plus an episode row without one.
    async fn show(&self) -> i64 {
        let show = self
            .cat
            .upsert_show(&NewTitle {
                year: Some(2000),
                tmdb_id: Some(900),
                ..NewTitle::new("Lost Show")
            })
            .await
            .unwrap();
        let src = self
            .cat
            .upsert_source("near", SourceKind::Local, &json!({}))
            .await
            .unwrap();
        for (s, e, file) in [(1, 1, true), (1, 2, false), (2, 1, true)] {
            let season = self
                .cat
                .upsert_season(show, s, &NewTitle::new(""))
                .await
                .unwrap();
            let t = self
                .cat
                .upsert_episode(season, e, &NewTitle::new(format!("E{e}")))
                .await
                .unwrap();
            if file {
                let f = self
                    .cat
                    .upsert_file(
                        src,
                        &format!("/x/s{s}e{e}.mkv"),
                        1_000_000,
                        None,
                        None,
                        &json!({}),
                    )
                    .await
                    .unwrap();
                self.cat.attach_file_to_title(f, t).await.unwrap();
            }
        }
        show.0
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
async fn missing_lists_aired_gaps_caches_tmdb_and_shows_open_requests() {
    let t = t!();
    let show = t.show().await;
    let before = t.tv_hits.load(Ordering::SeqCst);
    let v = t.get(&format!("/titles/{show}/missing")).await;
    let seasons = v["seasons"].as_array().unwrap();
    assert_eq!(
        seasons
            .iter()
            .map(|s| s["number"].as_i64().unwrap())
            .collect::<Vec<_>>(),
        [1, 2, 3],
        "specials are left out"
    );
    assert_eq!(
        (
            seasons[0]["episodeCount"].clone(),
            seasons[0]["haveCount"].clone(),
            seasons[0]["wholeSeasonMissing"].clone()
        ),
        (json!(2), json!(1), json!(false))
    );
    assert_eq!(
        seasons[0]["missing"],
        json!([{"episode": 2, "name": "S1E2", "airDate": "2000-01-08", "still": "https://image.tmdb.org/t/p/w300/still12.jpg"}])
    );
    assert_eq!(seasons[1]["missing"][0]["episode"], 2);
    assert_eq!(
        (
            seasons[2]["episodeCount"].clone(),
            seasons[2]["wholeSeasonMissing"].clone()
        ),
        (json!(1), json!(true)),
        "the unaired episode isn't counted"
    );
    assert_eq!(
        v["upcoming"],
        json!({"season": 3, "episode": 2, "name": "S3E2", "airDate": "2999-01-01"})
    );
    assert_eq!(
        v["requested"],
        json!({"all": false, "seasons": [], "episodes": []})
    );
    // A second look comes from the cache.
    t.get(&format!("/titles/{show}/missing")).await;
    assert_eq!(t.tv_hits.load(Ordering::SeqCst) - before, 1);
    // Not a show / unknown title.
    let movie = t
        .cat
        .upsert_movie(&NewTitle {
            year: Some(1999),
            ..NewTitle::new("A Movie")
        })
        .await
        .unwrap();
    assert_eq!(
        t.call("GET", &format!("/titles/{}/missing", movie.0), None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.call("GET", "/titles/999999/missing", None).await.0,
        StatusCode::NOT_FOUND
    );
    t.finish().await;
}

async fn native_config(t: &T) {
    let (s, v) = t
        .call(
            "PUT",
            "/admin/requests/config",
            Some(json!({"enabled": true, "mode": "native", "indexer": {"kind": "schrodrive", "url": "http://127.0.0.1:1"}, "client": {"kind": "schrodrive", "url": "http://127.0.0.1:1"}})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

#[tokio::test]
async fn season_and_episode_requests_merge_and_complete_as_files_arrive() {
    let t = t!();
    let show = t.show().await;
    native_config(&t).await;
    // Bad input.
    for body in [
        json!({"mediaType": "tv", "tmdbId": 900, "episodes": []}),
        json!({"mediaType": "tv", "tmdbId": 900, "episodes": [{"season": 1, "episode": 0}]}),
        json!({"mediaType": "movie", "tmdbId": 5, "seasons": [1]}),
    ] {
        assert_eq!(
            t.call("POST", "/requests", Some(body)).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    // Season 3 and one episode of season 2; an admin's request is approved straight away.
    let c = t.post_ok("/requests", json!({"mediaType": "tv", "tmdbId": 900, "seasons": [3], "episodes": [{"season": 2, "episode": 2}]})).await;
    assert_eq!(c["status"], "approved");
    // Asking again folds in (and drops episodes a requested season covers).
    t.post_ok("/requests", json!({"mediaType": "tv", "tmdbId": 900, "seasons": [2], "episodes": [{"season": 1, "episode": 2}]})).await;
    let list = t.get("/requests").await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    let r = &list["items"][0];
    assert_eq!(
        (
            r["seasons"].clone(),
            r["episodes"].clone(),
            r["status"].clone()
        ),
        (
            json!([2, 3]),
            json!([{"season": 1, "episode": 2}]),
            json!("approved")
        )
    );
    let m = t.get(&format!("/titles/{show}/missing")).await;
    assert_eq!(
        m["requested"],
        json!({"all": false, "seasons": [2, 3], "episodes": [{"season": 1, "episode": 2}]})
    );

    // The title being in the library doesn't finish a partial request; the files do.
    tachyon_api::requests::tick(t.cat.pool(), None)
        .await
        .unwrap();
    assert_eq!(t.get("/requests").await["items"][0]["status"], "approved");
    let src = t
        .cat
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let add = |s: i32, e: i32| {
        let cat = t.cat.clone();
        async move {
            let sid: i64 = sqlx::query_scalar("SELECT se.id FROM titles se JOIN titles sh ON sh.id = se.parent_id WHERE sh.tmdb_id = 900 AND se.season_number = $1").bind(s).fetch_one(cat.pool()).await.unwrap();
            let season = TitleId(sid);
            let ep = cat
                .upsert_episode(season, e, &NewTitle::new(format!("E{e}")))
                .await
                .unwrap();
            let f = cat
                .upsert_file(
                    src,
                    &format!("/x/s{s}e{e}.mkv"),
                    1_000_000,
                    None,
                    None,
                    &json!({}),
                )
                .await
                .unwrap();
            cat.attach_file_to_title(f, ep).await.unwrap();
        }
    };
    add(1, 2).await;
    tachyon_api::requests::tick(t.cat.pool(), None)
        .await
        .unwrap();
    let r = t.get("/requests").await["items"][0].clone();
    assert_eq!(
        (r["fulfilled"].clone(), r["status"].clone()),
        (json!(["S1E2"]), json!("approved"))
    );
    add(2, 2).await;
    tachyon_api::requests::tick(t.cat.pool(), None)
        .await
        .unwrap();
    let r = t.get("/requests").await["items"][0].clone();
    assert_eq!(
        r["fulfilled"],
        json!(["S2", "S1E2"]),
        "season 2 is complete"
    );
    assert_eq!(r["status"], "approved", "season 3 is still missing");
    let src2 = t
        .cat
        .upsert_source("far", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let s3 = t
        .cat
        .upsert_season(TitleId(show), 3, &NewTitle::new(""))
        .await
        .unwrap();
    let e = t
        .cat
        .upsert_episode(s3, 1, &NewTitle::new("E1"))
        .await
        .unwrap();
    let f = t
        .cat
        .upsert_file(src2, "/x/s3e1.mkv", 1_000_000, None, None, &json!({}))
        .await
        .unwrap();
    t.cat.attach_file_to_title(f, e).await.unwrap();
    // Season 3 counts once its aired episode is there (the unaired one is not needed).
    tachyon_api::requests::tick(t.cat.pool(), None)
        .await
        .unwrap();
    assert_eq!(t.get("/requests").await["items"][0]["status"], "available");
    assert_eq!(
        t.get(&format!("/titles/{show}/missing")).await["requested"]["seasons"],
        json!([]),
        "finished requests aren't open"
    );

    // Asking for more after it finished starts it over.
    t.post_ok(
        "/requests",
        json!({"mediaType": "tv", "tmdbId": 900, "episodes": [{"season": 1, "episode": 1}]}),
    )
    .await;
    let r = t.get("/requests").await["items"][0].clone();
    assert_eq!(
        (
            r["status"].clone(),
            r["fulfilled"].clone(),
            r["seasons"].clone()
        ),
        (json!("approved"), json!([]), Value::Null)
    );
    t.finish().await;
}

#[tokio::test]
async fn limited_profiles_cant_request_seasons() {
    let t = t!();
    let _ = t.show().await;
    native_config(&t).await;
    sqlx::query("UPDATE profiles SET max_rating = 'PG'")
        .execute(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(
        t.call(
            "POST",
            "/requests",
            Some(json!({"mediaType": "tv", "tmdbId": 900, "seasons": [3]}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    t.finish().await;
}

#[tokio::test]
async fn search_discover_suggests_titles_to_request_that_the_library_lacks() {
    let t = t!();
    t.show().await;
    // requests off: nothing to request
    let page = t.get("/discover").await;
    assert!(page.get("requestRows").is_none(), "{page}");
    native_config(&t).await;
    let user: i64 = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    sqlx::query("INSERT INTO media_requests (user_id, media_type, tmdb_id, title) VALUES ($1, 'movie', 901, 'Asked For')")
        .bind(user)
        .execute(t.cat.pool())
        .await
        .unwrap();
    // nothing watched yet: this week's trending, without what the library has
    let page = t.get("/discover").await;
    let rows = page["requestRows"].as_array().expect("request rows");
    assert_eq!(rows.len(), 1, "{page}");
    assert_eq!(rows[0]["title"], "Popular this week");
    let items = rows[0]["items"].as_array().unwrap();
    let ids: Vec<i64> = items
        .iter()
        .map(|i| i["tmdbId"].as_i64().unwrap())
        .collect();
    assert_eq!(
        ids,
        vec![901, 903, 904, 906],
        "no library title, no person, no posterless one"
    );
    assert_eq!(items[0]["requested"], true);
    assert_eq!(items[1]["requested"], false);
    assert_eq!(items[2]["mediaType"], "tv");
    assert_eq!(items[1]["year"], 2025);
    assert!(items[1]["poster"].as_str().unwrap().ends_with("/f.jpg"));
    // a genre chip: that genre's popular films and shows, taking turns
    let page = t.get("/discover?genre=comedy").await;
    let rows = page["requestRows"].as_array().expect("request rows");
    assert_eq!(rows[0]["title"], "Comedy you don't have yet");
    let ids: Vec<i64> = rows[0]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["tmdbId"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![910, 920, 911]);
    t.finish().await;
}

#[tokio::test]
async fn a_netflix_history_marks_the_library_and_seeds_suggestions_to_request() {
    let t = t!();
    t.show().await;
    native_config(&t).await;
    let film = t
        .cat
        .upsert_movie(&NewTitle {
            tmdb_id: Some(930),
            ..NewTitle::new("Home Film")
        })
        .await
        .unwrap();
    sqlx::query(
        "UPDATE titles SET name = 'The Long Pilot'
          WHERE id = (SELECT e.id FROM titles e JOIN titles s ON s.id = e.parent_id
                       WHERE e.kind = 'episode' AND s.season_number = 1 AND e.episode_number = 1)",
    )
    .execute(t.cat.pool())
    .await
    .unwrap();

    // "Download all" has every profile: the server asks whose rows these are
    let all = "Profile Name,Start Time,Title,Supplemental Video Type\nJoe,2024-01-02 20:00:00,Home Film,\nKid,2024-01-01 08:00:00,Bluey: Season 1: Magic Xylophone,\n";
    let (s, v) = t
        .call(
            "POST",
            "/history/imports",
            Some(json!({"source": "netflix", "text": all})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert_eq!(v["error"]["code"], "choose_profile");
    assert_eq!(v["error"]["data"]["profiles"], json!(["Joe", "Kid"]));

    let file = "Title,Date\n\"Lost Show: Season 1: The Long Pilot\",3/1/24\n\"Home Film\",2/1/24\n\"Elsewhere Show: Season 2: Pilot\",1/1/24\n\"Elsewhere Show: Season 2: Two\",1/1/24\n\"Nobody Knows This\",1/1/24\n";
    let v = t
        .post_ok(
            "/history/imports",
            json!({"source": "netflix", "text": file}),
        )
        .await;
    assert_eq!(v["rows"], 5);
    assert_eq!(v["titles"], 4);
    let mut status = Value::Null;
    for _ in 0..100 {
        status = t.get("/history/imports").await;
        if status["running"] == false {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let last = &status["last"];
    assert_eq!(last["matched"], 3, "{status}");
    assert_eq!(last["notFound"], 1, "{status}");
    assert_eq!(last["inLibrary"], 2, "{status}");
    assert_eq!(
        last["markedWatched"], 2,
        "the film and the episode it names: {status}"
    );
    assert_eq!(status["sources"][0]["source"], "netflix");
    assert_eq!(status["sources"][0]["titles"], 3);
    let played: bool = sqlx::query_scalar("SELECT played FROM watch_state WHERE title_id = $1")
        .bind(film.0)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert!(played);

    // what it watched elsewhere brings shows like it, without what the library has or it saw
    let page = t.get("/discover").await;
    let rows = page["requestRows"].as_array().expect("request rows");
    let row = rows
        .iter()
        .find(|r| r["title"] == "Because you watched Elsewhere Show")
        .unwrap_or_else(|| panic!("{page}"));
    let ids: Vec<i64> = row["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["tmdbId"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, vec![941, 942, 943]);

    // forgetting the import takes the history away (what was marked watched stays)
    let (s, _) = t.call("DELETE", "/history/imports/netflix", None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let status = t.get("/history/imports").await;
    assert_eq!(status["sources"], json!([]));
    t.finish().await;
}
