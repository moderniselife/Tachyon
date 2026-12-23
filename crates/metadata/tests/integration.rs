//! Plex import and TMDB enrichment against mock HTTP servers and a real Postgres
//! (`TACHYON_TEST_DATABASE_URL`; skipped with a note when unset or unreachable, like the catalog tests).

use std::collections::HashMap;
use std::io::Cursor;
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_catalog::*;
use tachyon_metadata::*;

static N: AtomicU32 = AtomicU32::new(0);

const PLEX_SECTIONS: &str = include_str!("fixtures/plex_sections.json");
const PLEX_MOVIES: &str = include_str!("fixtures/plex_movies.json");
const PLEX_SHOWS: &str = include_str!("fixtures/plex_shows.json");
const PLEX_SEASONS: &str = include_str!("fixtures/plex_seasons.json");
const PLEX_EPISODES: &str = include_str!("fixtures/plex_episodes.json");
const TMDB_MOVIE: &str = include_str!("fixtures/tmdb_movie.json");
const TMDB_TV: &str = include_str!("fixtures/tmdb_tv.json");
const TMDB_SEARCH: &str = include_str!("fixtures/tmdb_search_movie.json");
const TMDB_PERSON: &str = include_str!("fixtures/tmdb_person.json");
const TMDB_COLLECTION: &str = include_str!("fixtures/tmdb_collection.json");
const OMDB_MATRIX: &str = include_str!("fixtures/omdb_matrix.json");
const FANART_MOVIE: &str = include_str!("fixtures/fanart_movie.json");
const FANART_TV: &str = include_str!("fixtures/fanart_tv.json");
const ANILIST_SEARCH: &str = include_str!("fixtures/anilist_search.json");
const ANILIST_SEQUEL: &str = include_str!("fixtures/anilist_media_sequel.json");
const TMDB_SEASON: &str = include_str!("fixtures/tmdb_season.json");

struct TestDb {
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
}

impl TestDb {
    async fn new() -> Option<Self> {
        let url = match std::env::var("TACHYON_TEST_DATABASE_URL") {
            Ok(u) if !u.is_empty() => u,
            _ => {
                eprintln!("SKIP: TACHYON_TEST_DATABASE_URL not set");
                return None;
            }
        };
        let opts = PgConnectOptions::from_str(&url).expect("bad TACHYON_TEST_DATABASE_URL");
        let admin = match PgPoolOptions::new()
            .max_connections(2)
            .acquire_timeout(std::time::Duration::from_secs(5))
            .connect_with(opts.clone())
            .await
        {
            Ok(p) => p,
            Err(e) => {
                eprintln!("SKIP: cannot reach test database: {e}");
                return None;
            }
        };
        let name = format!(
            "tachyon_meta_{}_{}",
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
        Some(Self { cat, admin, name })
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

    fn pool(&self) -> &sqlx::PgPool {
        self.cat.pool()
    }
}

macro_rules! db {
    () => {
        match TestDb::new().await {
            Some(d) => d,
            None => return,
        }
    };
}

fn png(seed: u32) -> Vec<u8> {
    let mut img = image::RgbImage::new(600, 900);
    for (x, y, p) in img.enumerate_pixels_mut() {
        *p = image::Rgb([
            (seed.wrapping_mul(37) % 200) as u8 + 30,
            (x * 255 / 600) as u8,
            (y * 255 / 900) as u8,
        ]);
    }
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

async fn serve(app: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

// ---- mock Plex --------------------------------------------------------------------------

#[derive(Clone, Default)]
struct PlexMock {
    image_hits: Arc<AtomicUsize>,
    page_requests: Arc<AtomicUsize>,
}

fn items_of(fixture: &str) -> Vec<Value> {
    serde_json::from_str::<Value>(fixture).unwrap()["MediaContainer"]["Metadata"]
        .as_array()
        .unwrap()
        .clone()
}

async fn plex_sections(headers: HeaderMap) -> Response {
    if headers.get("x-plex-token").and_then(|v| v.to_str().ok()) != Some("tok") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    ([("content-type", "application/json")], PLEX_SECTIONS).into_response()
}

async fn plex_all(
    State(m): State<PlexMock>,
    Path(key): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    m.page_requests.fetch_add(1, Ordering::SeqCst);
    assert_eq!(q.get("includeGuids").map(String::as_str), Some("1"));
    let kind: u8 = q.get("type").and_then(|t| t.parse().ok()).unwrap_or(0);
    let all = match (key.as_str(), kind) {
        ("1", 1) => items_of(PLEX_MOVIES),
        ("2", 2) => items_of(PLEX_SHOWS),
        ("2", 3) => items_of(PLEX_SEASONS),
        ("2", 4) => items_of(PLEX_EPISODES),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    let start: usize = q
        .get("X-Plex-Container-Start")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let size: usize = q
        .get("X-Plex-Container-Size")
        .and_then(|v| v.parse().ok())
        .unwrap_or(50);
    let page: Vec<Value> = all.iter().skip(start).take(size).cloned().collect();
    Json(json!({"MediaContainer": {"size": page.len(), "totalSize": all.len(), "offset": start, "Metadata": page}})).into_response()
}

async fn plex_image(
    State(m): State<PlexMock>,
    Path((id, _kind, _v)): Path<(u32, String, String)>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if q.get("X-Plex-Token").map(String::as_str) != Some("tok") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    m.image_hits.fetch_add(1, Ordering::SeqCst);
    ([("content-type", "image/png")], png(id)).into_response()
}

async fn plex_server() -> (String, PlexMock) {
    let mock = PlexMock::default();
    let app = Router::new()
        .route("/library/sections", get(plex_sections))
        .route("/library/sections/:key/all", get(plex_all))
        .route("/library/metadata/:id/:kind/:v", get(plex_image))
        .with_state(mock.clone());
    (serve(app).await, mock)
}

// ---- mock TMDB --------------------------------------------------------------------------

#[derive(Clone, Default)]
struct TmdbMock {
    requests: Arc<AtomicUsize>,
    movie_603_calls: Arc<AtomicUsize>,
}

fn absolute_show() -> Value {
    json!({"id": 777, "name": "Absolute Show", "overview": "Numbered straight through.", "status": "Ended", "first_air_date": "2005-01-01",
           "episode_run_time": [22], "seasons": [{"season_number": 1, "episode_count": 3}, {"season_number": 2, "episode_count": 3}],
           "external_ids": {"tvdb_id": 4242}})
}

fn absolute_season(n: i32) -> Value {
    let word = ["", "One", "Two"][n as usize];
    json!({"season_number": n, "name": format!("Arc {word}"), "episodes": (1..=3).map(|e| json!({
        "episode_number": e, "season_number": n, "name": format!("{word} - Episode {e}"), "overview": format!("Overview {n}x{e}"), "air_date": format!("2005-0{n}-0{e}"), "runtime": 22
    })).collect::<Vec<_>>()})
}

fn tmdb_authorised(q: &HashMap<String, String>) -> bool {
    q.get("api_key").map(String::as_str) == Some("key")
}

async fn tmdb_search(
    Path(kind): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !tmdb_authorised(&q) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let query = q.get("query").cloned().unwrap_or_default().to_lowercase();
    let body = match (kind.as_str(), query.as_str()) {
        ("movie", "the matrix") => TMDB_SEARCH.to_owned(),
        ("tv", "one piece") => json!({"results": [{"id": 37854, "name": "One Piece", "first_air_date": "1999-10-20", "popularity": 90.0}]}).to_string(),
        ("tv", "absolute show") => json!({"results": [{"id": 777, "name": "Absolute Show", "first_air_date": "2005-01-01", "popularity": 5.0}]}).to_string(),
        _ => json!({"results": extra_hits(&kind, &query, &q)}).to_string(),
    };
    ([("content-type", "application/json")], body).into_response()
}

/// Hits for the title-variant tests, keyed like TMDB would see the request. Ids are the ones the
/// detail mock knows (603 movie, 37854 show) so a match can be applied.
fn extra_hits(kind: &str, query: &str, q: &HashMap<String, String>) -> Vec<Value> {
    let year = q
        .get("year")
        .or(q.get("first_air_date_year"))
        .map(String::as_str);
    let lang = q.get("language").map(String::as_str);
    let movie = |title: &str, date: &str| {
        vec![
            json!({"id": 603, "title": title, "original_title": title, "release_date": date, "popularity": 10.0}),
        ]
    };
    let show = |name: &str, date: &str| {
        vec![
            json!({"id": 37854, "name": name, "original_name": name, "first_air_date": date, "popularity": 10.0}),
        ]
    };
    match (kind, query, year, lang) {
        ("movie", "pirates of the caribbean at worlds end", Some("2007"), None) => {
            movie("Pirates of the Caribbean: At World's End", "2007-05-19")
        }
        ("movie", "police story", Some("1985"), None) => movie("Police Story", "1985-12-14"),
        ("movie", "bone lake", Some("2024"), None) => movie("Bone Lake", "2024-04-01"),
        ("movie", "premier contact", Some("2016"), Some("fr")) => {
            movie("Premier Contact", "2016-11-10")
        }
        ("movie", "рассвет мертвецов", Some("1978"), Some("ru")) => {
            movie("Рассвет мертвецов", "1978-09-02")
        }
        ("movie", "nightbreed", None, None) => movie("Nightbreed", "1990-02-16"),
        // Same title, wrong decade: must not be taken.
        ("movie", "baz qux", Some("2001"), None) => movie("Baz Qux", "1960-01-01"),
        ("tv", "becoming witch", None, None) => show("Becoming Witch", "2022-10-01"),
        ("tv", "oshin", None, None) => show("Oshin", "1983-04-04"),
        ("tv", "the master's sun", None, None) => show("The Master's Sun", "2013-08-07"),
        _ => Vec::new(),
    }
}

async fn tmdb_movie(
    State(m): State<TmdbMock>,
    Path(id): Path<i64>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !tmdb_authorised(&q) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    assert!(q.get("append_to_response").unwrap().contains("credits"));
    if id == 603 && m.movie_603_calls.fetch_add(1, Ordering::SeqCst) == 0 {
        // Rate limited once: the client must wait and retry.
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [("retry-after", "0")],
            "slow down",
        )
            .into_response();
    }
    if id != 603 {
        return StatusCode::NOT_FOUND.into_response();
    }
    ([("content-type", "application/json")], TMDB_MOVIE).into_response()
}

async fn tmdb_tv(Path(id): Path<i64>, Query(q): Query<HashMap<String, String>>) -> Response {
    if !tmdb_authorised(&q) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match id {
        37854 => ([("content-type", "application/json")], TMDB_TV.to_owned()).into_response(),
        777 => Json(absolute_show()).into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn tmdb_season(
    Path((id, n)): Path<(i64, i32)>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !tmdb_authorised(&q) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match (id, n) {
        (37854, 1) => (
            [("content-type", "application/json")],
            TMDB_SEASON.to_owned(),
        )
            .into_response(),
        (777, 1 | 2) => Json(absolute_season(n)).into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn tmdb_person(Path(id): Path<i64>, Query(q): Query<HashMap<String, String>>) -> Response {
    if !tmdb_authorised(&q) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    assert!(q
        .get("append_to_response")
        .unwrap()
        .contains("combined_credits"));
    match id {
        6384 => ([("content-type", "application/json")], TMDB_PERSON).into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn tmdb_collection(
    Path(id): Path<i64>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if !tmdb_authorised(&q) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    match id {
        2344 => ([("content-type", "application/json")], TMDB_COLLECTION).into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn tmdb_image(Path((size, file)): Path<(String, String)>) -> Response {
    // Different file, different picture.
    let seed = file.bytes().map(|b| b as u32).sum::<u32>() + size.len() as u32;
    ([("content-type", "image/png")], png(seed)).into_response()
}

async fn tmdb_server() -> (String, TmdbMock) {
    let mock = TmdbMock::default();
    let counter = mock.requests.clone();
    let app = Router::new()
        .route("/3/search/:kind", get(tmdb_search))
        .route("/3/movie/:id", get(tmdb_movie))
        .route("/3/tv/:id", get(tmdb_tv))
        .route("/3/tv/:id/season/:n", get(tmdb_season))
        .route("/3/person/:id", get(tmdb_person))
        .route("/3/collection/:id", get(tmdb_collection))
        .route("/t/p/:size/:file", get(tmdb_image))
        .layer(axum::middleware::from_fn(
            move |req: axum::extract::Request, next: axum::middleware::Next| {
                let counter = counter.clone();
                async move {
                    counter.fetch_add(1, Ordering::SeqCst);
                    next.run(req).await
                }
            },
        ))
        .with_state(mock.clone());
    (serve(app).await, mock)
}

// ---- catalog fixtures -------------------------------------------------------------------

struct Seeded {
    matrix: TitleId,
    heat: TitleId,
    home_video: TitleId,
    show: TitleId,
    episodes: Vec<TitleId>,
}

async fn seed(c: &Catalog) -> Seeded {
    let src = c
        .upsert_source("webdav971188", SourceKind::Http, &json!({}))
        .await
        .unwrap();
    let file = |p: &str| (src, p.to_owned());
    let mk = |name: &str, year: i32| NewTitle {
        name: name.into(),
        year: Some(year),
        ..Default::default()
    };
    let matrix = c.upsert_movie(&mk("The Matrix", 1999)).await.unwrap();
    let heat = c.upsert_movie(&mk("Heat", 1995)).await.unwrap();
    let home_video = c.upsert_movie(&mk("Home Video", 2010)).await.unwrap();
    // Someone else already owns Heat's tmdb id.
    c.upsert_movie(&NewTitle {
        name: "Heat (1995) duplicate".into(),
        year: Some(1995),
        tmdb_id: Some(949),
        ..Default::default()
    })
    .await
    .unwrap();
    for (title, path) in [
        (
            matrix,
            "Movies/The Matrix (1999)/The.Matrix.1999.1080p.BluRay.x264.mkv",
        ),
        (heat, "Movies/Heat (1995)/Heat.1995.mkv"),
    ] {
        let (s, p) = file(path);
        let f = c
            .upsert_file(s, &p, 1000, None, None, &json!({}))
            .await
            .unwrap();
        c.attach_file_to_title(f, title).await.unwrap();
    }
    let show = c.upsert_show(&mk("One Piece", 1999)).await.unwrap();
    let season = c.upsert_season(show, 1, &NewTitle::new("")).await.unwrap();
    let mut episodes = Vec::new();
    for n in 1..=3 {
        let e = c
            .upsert_episode(season, n, &NewTitle::new(""))
            .await
            .unwrap();
        let (s, p) = file(&format!("Shows/One Piece/Season 01/One.Piece.S01E0{n}.mkv"));
        let f = c
            .upsert_file(s, &p, 1000, None, None, &json!({}))
            .await
            .unwrap();
        c.attach_file_to_title(f, e).await.unwrap();
        episodes.push(e);
    }
    Seeded {
        matrix,
        heat,
        home_video,
        show,
        episodes,
    }
}

async fn profile(c: &Catalog) -> ProfileId {
    let u = c.create_user("joe", "x", &json!({})).await.unwrap();
    c.upsert_profile(u, "Joe").await.unwrap()
}

fn rules() -> Vec<PathRule> {
    vec![PathRule {
        plex_prefix: "/all/home/joseph/schrodrive/webdav/971188/".into(),
        source: "webdav971188".into(),
        strip: String::new(),
        add: String::new(),
    }]
}

async fn meta(pool: &sqlx::PgPool, id: TitleId) -> Value {
    sqlx::query_scalar("SELECT metadata FROM titles WHERE id = $1")
        .bind(id.0)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn art_count(pool: &sqlx::PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM titles WHERE metadata ? 'poster'")
        .fetch_one(pool)
        .await
        .unwrap()
}

// ---- tests ------------------------------------------------------------------------------

#[tokio::test]
async fn plex_pages_are_sliced_by_start_and_size() {
    let (url, mock) = plex_server().await;
    let plex = PlexClient::new(&url, "tok").unwrap();
    let sections = plex.sections().await.unwrap();
    assert_eq!(sections.len(), 3);
    let p1 = plex.page("1", 1, 0, 2).await.unwrap();
    let p2 = plex.page("1", 1, 2, 2).await.unwrap();
    assert_eq!((p1.items.len(), p2.items.len(), p1.total), (2, 1, 3));
    assert_eq!(p2.items[0].title, "Home Video");
    assert_eq!(mock.page_requests.load(Ordering::SeqCst), 2);
    assert!(PlexClient::new(&url, "wrong")
        .unwrap()
        .sections()
        .await
        .is_err());
}

#[tokio::test]
async fn plex_import_end_to_end_and_idempotent() {
    let db = db!();
    let c = &db.cat;
    let s = seed(c).await;
    let joe = profile(c).await;
    let art_dir = tempfile::tempdir().unwrap();
    let art = ArtStore::new(art_dir.path()).unwrap();
    let (url, mock) = plex_server().await;
    let import = |dry_run| {
        PlexImporter::new(
            c.pool().clone(),
            PlexClient::new(&url, "tok").unwrap(),
            art.clone(),
            rules(),
            ImportOptions {
                profile: Some("Joe".into()),
                dry_run,
            },
        )
    };

    // A dry run changes nothing and downloads nothing.
    let dry = import(true).run().await.unwrap();
    assert_eq!(
        dry.matched_by_path,
        2 + 3 + 1 + 1,
        "2 movies by path, 3 episodes, show via episodes, season via episodes: {dry:?}"
    );
    assert_eq!(mock.image_hits.load(Ordering::SeqCst), 0);
    assert_eq!(art_count(db.pool()).await, 0);
    assert!(meta(db.pool(), s.matrix).await.get("plexKey").is_none());

    let run1 = import(false).run().await.unwrap();
    assert_eq!(
        run1.matched_by_name, 1,
        "Home Video by name + year: {run1:?}"
    );
    assert_eq!(run1.unmatched, 1, "Ghost Show is not in the catalog");
    assert_eq!(
        run1.tmdb_conflicts, 1,
        "Heat's tmdb id belongs to another title"
    );
    assert!(run1.art_stored >= 6 && run1.art_failed == 0, "{run1:?}");
    assert!(run1.watch_states >= 4);

    // Movies.
    let m = c.title(s.matrix).await.unwrap().unwrap();
    assert_eq!(
        m.overview.as_deref(),
        Some("A hacker learns the nature of his reality.")
    );
    assert_eq!(
        (m.tmdb_id, m.tvdb_id, m.imdb_id.as_deref()),
        (Some(603), Some(169), Some("tt0133093"))
    );
    assert_eq!(m.air_date.unwrap().to_string(), "1999-03-31");
    assert_eq!(m.metadata["genres"], json!(["Action", "Science Fiction"]));
    assert_eq!(m.metadata["contentRating"], "R");
    assert_eq!(m.metadata["runtimeMs"], 8_160_000);
    assert_eq!(m.metadata["plexKey"], "1001");
    for k in ["poster", "backdrop"] {
        let u = m.metadata[k].as_str().unwrap();
        let key = u.strip_prefix("/api/v1/art/").expect("art url");
        assert!(art.has(key), "{k} stored in the art store");
    }
    let (bg, ink) = (
        m.metadata["bg"].as_str().unwrap(),
        m.metadata["ink"].as_str().unwrap(),
    );
    assert!(
        palette::contrast(
            palette::parse_hex(bg).unwrap(),
            palette::parse_hex(ink).unwrap()
        ) >= 4.5
    );
    let heat = c.title(s.heat).await.unwrap().unwrap();
    assert_eq!(heat.tmdb_id, None, "conflicting tmdb id left off");
    assert_eq!(heat.imdb_id.as_deref(), Some("tt0113277"));
    assert_eq!(
        c.title(s.home_video).await.unwrap().unwrap().metadata["plexKey"],
        "1003"
    );

    // Show, season and episodes.
    let show = c.title(s.show).await.unwrap().unwrap();
    assert_eq!(show.tmdb_id, Some(37854));
    assert_eq!(show.metadata["status"], "Continuing");
    assert_eq!(show.metadata["network"], "Fuji TV");
    assert!(show.metadata["poster"].is_string());
    let season = &c.children(s.show).await.unwrap()[0];
    assert_eq!(season.name, "East Blue Saga");
    assert!(season.metadata["poster"].is_string());
    let e1 = c.title(s.episodes[0]).await.unwrap().unwrap();
    assert_eq!(e1.name, "I'm Luffy!");
    assert_eq!(e1.overview.as_deref(), Some("Luffy sets out to sea."));
    assert!(e1.metadata["thumb"].is_string());
    assert_eq!(e1.air_date.unwrap().to_string(), "1999-10-20");

    // Watch state.
    let w = c.watch_state(joe, s.matrix).await.unwrap().unwrap();
    assert!(w.played && w.play_count == 2 && w.last_played.is_some());
    let w = c.watch_state(joe, s.heat).await.unwrap().unwrap();
    assert!(!w.played);
    assert_eq!(w.position_ms, 3_600_000);
    assert!(
        c.watch_state(joe, s.episodes[0])
            .await
            .unwrap()
            .unwrap()
            .played
    );
    assert_eq!(
        c.watch_state(joe, s.episodes[1])
            .await
            .unwrap()
            .unwrap()
            .position_ms,
        600_000
    );
    assert!(
        c.watch_state(joe, s.episodes[2]).await.unwrap().is_none(),
        "never watched"
    );

    // Run again: nothing is rewritten, nothing re-downloaded, and Tachyon's newer progress survives.
    c.set_watch_state(joe, s.heat, 4_000_000, false)
        .await
        .unwrap();
    let hits = mock.image_hits.load(Ordering::SeqCst);
    let run2 = import(false).run().await.unwrap();
    assert_eq!(run2.updated, 0, "{run2:?}");
    assert_eq!(run2.watch_states, 0);
    assert_eq!(
        mock.image_hits.load(Ordering::SeqCst),
        hits,
        "images are fetched once"
    );
    assert_eq!(
        c.watch_state(joe, s.heat)
            .await
            .unwrap()
            .unwrap()
            .position_ms,
        4_000_000
    );

    // A missing profile is an error, not a silent skip.
    let bad = PlexImporter::new(
        c.pool().clone(),
        PlexClient::new(&url, "tok").unwrap(),
        art,
        rules(),
        ImportOptions {
            profile: Some("Nobody".into()),
            dry_run: false,
        },
    );
    assert!(bad.run().await.is_err());
    db.finish().await;
}

#[tokio::test]
async fn tmdb_enriches_movies_and_shows_including_absolute_numbering() {
    let db = db!();
    let c = &db.cat;
    let s = seed(c).await;
    let art_dir = tempfile::tempdir().unwrap();
    let art = ArtStore::new(art_dir.path()).unwrap();
    let (base, mock) = tmdb_server().await;
    let tmdb = TmdbClient::new(
        "key",
        Some(&format!("{base}/3")),
        Some(&format!("{base}/t/p")),
    )
    .unwrap();
    let e = Enricher::new(c.pool().clone(), tmdb, art.clone());

    // An absolutely numbered show: season 1 holds episodes 1..=5 but TMDB's season 1 has three.
    let abs = c
        .upsert_show(&NewTitle {
            name: "Absolute Show".into(),
            year: Some(2005),
            ..Default::default()
        })
        .await
        .unwrap();
    let season = c.upsert_season(abs, 1, &NewTitle::new("")).await.unwrap();
    let mut abs_eps = Vec::new();
    for n in 1..=5 {
        abs_eps.push(
            c.upsert_episode(season, n, &NewTitle::new(""))
                .await
                .unwrap(),
        );
    }
    let nothing = c
        .upsert_movie(&NewTitle {
            name: "Zzz Obscure Home Movie".into(),
            year: Some(1987),
            ..Default::default()
        })
        .await
        .unwrap();

    assert_eq!(e.counts().await.unwrap().0, 0);
    // Matrix: found by name + year, after one 429 that is retried.
    assert_eq!(
        e.enrich_title(s.matrix.0).await.unwrap(),
        Outcome::Matched { tmdb_id: 603 }
    );
    assert_eq!(
        mock.movie_603_calls.load(Ordering::SeqCst),
        2,
        "retried after 429"
    );
    let m = c.title(s.matrix).await.unwrap().unwrap();
    assert_eq!(
        (m.tmdb_id, m.imdb_id.as_deref()),
        (Some(603), Some("tt0133093"))
    );
    assert!(m
        .overview
        .as_deref()
        .unwrap()
        .starts_with("Set in the 22nd century"));
    assert_eq!(m.metadata["genres"], json!(["Action", "Science Fiction"]));
    assert_eq!(m.metadata["status"], "Released");
    assert_eq!(m.metadata["contentRating"], "MA15+", "AU first by default");
    assert_eq!(m.metadata["runtimeMs"], 136 * 60_000);
    assert_eq!(m.metadata["cast"].as_array().unwrap().len(), 2);
    assert_eq!(
        m.metadata["cast"][0]["name"], "Keanu Reeves",
        "ordered by billing"
    );
    for k in ["poster", "backdrop", "logo"] {
        let key = m.metadata[k]
            .as_str()
            .unwrap()
            .strip_prefix("/api/v1/art/")
            .unwrap();
        assert!(art.has(key), "{k}");
    }
    assert!(m.metadata["bg"].is_string() && m.metadata["enrichedAt"].is_string());

    // Show: found by name, season and episode details applied, stills stored.
    assert_eq!(
        e.enrich_title(s.show.0).await.unwrap(),
        Outcome::Matched { tmdb_id: 37854 }
    );
    let show = c.title(s.show).await.unwrap().unwrap();
    assert_eq!((show.tmdb_id, show.tvdb_id), (Some(37854), Some(81797)));
    assert_eq!(show.metadata["status"], "Returning Series");
    assert_eq!(show.metadata["networks"], json!(["Fuji TV"]));
    let season = &c.children(s.show).await.unwrap()[0];
    assert_eq!(season.name, "East Blue");
    let eps = c.children(season.id).await.unwrap();
    assert_eq!(eps[1].name, "The Great Swordsman Appears!");
    assert_eq!(eps[1].overview.as_deref(), Some("Zoro."));
    assert!(eps[1].metadata["thumb"].is_string());
    assert_eq!(eps[1].metadata["runtimeMs"], 24 * 60_000);
    assert!(eps[2].metadata.get("thumb").is_none(), "no still, no thumb");

    // Absolute numbering: episodes 4 and 5 are TMDB season 2 episodes 1 and 2.
    assert_eq!(
        e.enrich_title(abs.0).await.unwrap(),
        Outcome::Matched { tmdb_id: 777 }
    );
    let eps = c.children(season_of(c, abs).await).await.unwrap();
    assert_eq!(eps.len(), 5);
    assert_eq!(eps[0].name, "One - Episode 1");
    assert_eq!(eps[2].name, "One - Episode 3");
    assert_eq!(eps[3].name, "Two - Episode 1");
    assert_eq!(eps[4].name, "Two - Episode 2");
    assert_eq!(eps[4].absolute_number, Some(5));
    assert_eq!(eps[4].overview.as_deref(), Some("Overview 2x2"));
    assert_eq!(eps[3].metadata["tmdbSeason"], 2);

    // No match is remembered, not retried.
    assert_eq!(e.enrich_title(nothing.0).await.unwrap(), Outcome::NoMatch);
    let n = meta(db.pool(), nothing).await;
    assert_eq!(n["tmdbMatched"], false);
    assert!(n["enrichedAt"].is_string());

    // Everything is done; counts and the worker agree.
    let (done, total) = e.counts().await.unwrap();
    assert_eq!(
        (done, total),
        (4, 7),
        "heat, its duplicate and home video are still pending"
    );
    let progress = Progress::new();
    let mut failed = Vec::new();
    let n = worker::run_once(&e, 10, &mut failed).await.unwrap();
    assert_eq!(n, 3);
    progress.refresh(c.pool()).await.unwrap();
    assert_eq!(
        progress.get(),
        (7, 7),
        "the rest were attempted (no match) and are now marked"
    );
    assert_eq!(worker::run_once(&e, 10, &mut failed).await.unwrap(), 0);
    // Only movies and shows; seasons and episodes are not enrichable on their own.
    assert_eq!(
        e.enrich_title(s.episodes[0].0).await.unwrap(),
        Outcome::Skipped
    );
    assert_eq!(e.root_of(s.episodes[0].0).await.unwrap(), Some(s.show.0));
    assert!(mock.requests.load(Ordering::SeqCst) > 10);
    db.finish().await;
}

async fn season_of(c: &Catalog, show: TitleId) -> TitleId {
    c.children(show).await.unwrap()[0].id
}

#[tokio::test]
async fn tmdb_id_owned_by_another_title_merges_into_it() {
    let db = db!();
    let c = &db.cat;
    let art_dir = tempfile::tempdir().unwrap();
    let (base, _mock) = tmdb_server().await;
    let tmdb = TmdbClient::new(
        "key",
        Some(&format!("{base}/3")),
        Some(&format!("{base}/t/p")),
    )
    .unwrap();
    let e = Enricher::new(
        c.pool().clone(),
        tmdb,
        ArtStore::new(art_dir.path()).unwrap(),
    );
    let owner = c
        .upsert_movie(&NewTitle {
            name: "The Matrix (HD)".into(),
            year: Some(1999),
            tmdb_id: Some(603),
            ..Default::default()
        })
        .await
        .unwrap();
    let dup = c
        .upsert_movie(&NewTitle {
            name: "The Matrix".into(),
            year: Some(1999),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(
        e.enrich_title(dup.0).await.unwrap(),
        Outcome::Matched { tmdb_id: 603 }
    );
    // A confident match onto a title that already owns the TMDB id folds the copy into it.
    assert!(
        c.title(dup).await.unwrap().is_none(),
        "the duplicate was merged away"
    );
    let o = c.title(owner).await.unwrap().unwrap();
    assert_eq!(o.tmdb_id, Some(603));
    db.finish().await;
}

#[tokio::test]
async fn tmdb_wrong_key_is_an_error_not_a_match() {
    let db = db!();
    let c = &db.cat;
    let art_dir = tempfile::tempdir().unwrap();
    let (base, _mock) = tmdb_server().await;
    let tmdb = TmdbClient::new(
        "bad",
        Some(&format!("{base}/3")),
        Some(&format!("{base}/t/p")),
    )
    .unwrap();
    let e = Enricher::new(
        c.pool().clone(),
        tmdb,
        ArtStore::new(art_dir.path()).unwrap(),
    );
    let m = c
        .upsert_movie(&NewTitle {
            name: "The Matrix".into(),
            year: Some(1999),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(e.enrich_title(m.0).await.is_err());
    assert_eq!(
        e.counts().await.unwrap().0,
        0,
        "a failure does not mark the title done"
    );
    db.finish().await;
}

// ---- deeper metadata: people, collections, keywords, trailers -----------------------------

async fn tmdb_enricher(c: &Catalog, art: &ArtStore, country: Option<&str>) -> (Enricher, TmdbMock) {
    let (base, mock) = tmdb_server().await;
    let tmdb = TmdbClient::new(
        "key",
        Some(&format!("{base}/3")),
        Some(&format!("{base}/t/p")),
    )
    .unwrap()
    .with_language("en-US");
    (
        Enricher::new(c.pool().clone(), tmdb, art.clone()).with_country(country.map(str::to_owned)),
        mock,
    )
}

#[tokio::test]
async fn tmdb_deep_metadata_people_credits_collections_and_refresh() {
    let db = db!();
    let c = &db.cat;
    let s = seed(c).await;
    let art_dir = tempfile::tempdir().unwrap();
    let art = ArtStore::new(art_dir.path()).unwrap();
    let (e, _mock) = tmdb_enricher(c, &art, Some("US")).await;
    assert_eq!(
        e.enrich_title(s.matrix.0).await.unwrap(),
        Outcome::Matched { tmdb_id: 603 }
    );
    let m = meta(db.pool(), s.matrix).await;

    // Certifications per country; the configured country wins.
    assert_eq!(m["contentRating"], "R");
    assert_eq!(m["certifications"]["AU"], "MA15+");
    assert_eq!(m["certifications"]["DE"], "16");
    assert_eq!(m["tmdbDepth"], 2);
    // Keywords, YouTube trailers only (trailers before teasers, no Vimeo, no bad key, no featurettes).
    assert_eq!(
        m["keywords"],
        json!(["artificial intelligence (a.i.)", "cyberpunk", "dystopia"])
    );
    assert_eq!(m["videos"].as_array().unwrap().len(), 2);
    assert_eq!(m["videos"][0]["key"], "vKQi3bBA1y8");
    assert_eq!(m["videos"][1]["type"], "Teaser");
    // Recommendations and similar are kept as TMDB ids.
    assert_eq!(m["recommendations"], json!([604, 605, 9999]));
    assert_eq!(m["similar"], json!([604, 28]));
    assert_eq!(
        m["collection"],
        json!({"id": 2344, "name": "The Matrix Collection"})
    );

    // People and credits: cast in billing order, directors and writers (once each per job).
    let cast: Vec<(String, Option<String>)> = sqlx::query_as("SELECT p.name, c.character FROM credits c JOIN people p ON p.id = c.person_id WHERE c.title_id = $1 AND c.role = 'cast' ORDER BY c.position")
        .bind(s.matrix.0)
        .fetch_all(db.pool())
        .await
        .unwrap();
    assert_eq!(
        cast[0],
        (
            "Keanu Reeves".to_owned(),
            Some("Thomas A. Anderson / Neo".to_owned())
        )
    );
    let crew: Vec<(String, String, String)> = sqlx::query_as("SELECT p.name, c.role, c.job FROM credits c JOIN people p ON p.id = c.person_id WHERE c.title_id = $1 AND c.role <> 'cast' ORDER BY p.name, c.role")
        .bind(s.matrix.0)
        .fetch_all(db.pool())
        .await
        .unwrap();
    assert_eq!(
        crew.len(),
        4,
        "Bill Pope is camera crew, not a credit we keep: {crew:?}"
    );
    assert!(crew.contains(&(
        "Lana Wachowski".into(),
        "director".into(),
        "Director".into()
    )));
    assert!(crew.contains(&("Lilly Wachowski".into(), "writer".into(), "Writer".into())));
    let people: i64 = sqlx::query_scalar("SELECT count(*) FROM people")
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(people, 4);

    // The TMDB collection: stored with every film, and a Tachyon collection made for it.
    let (parts, linked): (Value, Option<i64>) =
        sqlx::query_as("SELECT parts, collection_id FROM tmdb_collections WHERE tmdb_id = 2344")
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!(parts.as_array().unwrap().len(), 4);
    assert_eq!(parts[3]["title"], "The Matrix Resurrections");
    let (kind, rules): (String, Value) =
        sqlx::query_as("SELECT kind, rules FROM collections WHERE id = $1")
            .bind(linked.unwrap())
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!(kind, "tmdb");
    assert_eq!(rules["tmdbCollection"], "The Matrix Collection");
    assert_eq!(rules["tmdbCollectionId"], 2344);

    // Re-enriching neither duplicates credits nor collections.
    e.enrich_title(s.matrix.0).await.unwrap();
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM credits WHERE title_id = $1")
        .bind(s.matrix.0)
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(n, 2 + 4);
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM collections WHERE kind = 'tmdb'")
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(n, 1);

    // People's own pages come from the worker's extra pass: Keanu has one, the others 404.
    let (extras, _) = (
        tachyon_metadata::deepen::Extras {
            people: true,
            ..Default::default()
        },
        (),
    );
    let e = e.with_extras(extras);
    let handled = e.run_extras(10).await.unwrap();
    assert_eq!(handled, 4);
    let (bio, born, place, film, known): (Option<String>, Option<chrono::NaiveDate>, Option<String>, Value, Value) =
        sqlx::query_as("SELECT biography, birthday, place_of_birth, filmography, known_for FROM people WHERE tmdb_id = 6384").fetch_one(db.pool()).await.unwrap();
    assert!(bio.unwrap().starts_with("Keanu Charles Reeves"));
    assert_eq!(born.unwrap().to_string(), "1964-09-02");
    assert_eq!(place.as_deref(), Some("Beirut, Lebanon"));
    let film = film.as_array().unwrap();
    assert_eq!(film[0]["title"], "John Wick", "newest first");
    assert!(film
        .iter()
        .any(|f| f["kind"] == "show" && f["title"] == "One Piece"));
    assert_eq!(known[0]["title"], "John Wick", "most popular first");
    let pending: i64 = sqlx::query_scalar("SELECT count(*) FROM people WHERE detail_at IS NULL")
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(pending, 0, "a person TMDB does not know is marked done too");
    assert_eq!(e.run_extras(10).await.unwrap(), 0);

    // A title enriched before this existed is fetched again once.
    sqlx::query("UPDATE titles SET metadata = metadata - 'tmdbDepth' - 'keywords' WHERE id = $1")
        .bind(s.matrix.0)
        .execute(db.pool())
        .await
        .unwrap();
    assert!(e.pending(10, &[]).await.unwrap().contains(&s.matrix.0));
    e.enrich_title(s.matrix.0).await.unwrap();
    assert!(!e.pending(10, &[]).await.unwrap().contains(&s.matrix.0));
    assert_eq!(
        meta(db.pool(), s.matrix).await["keywords"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    db.finish().await;
}

// ---- OMDb, fanart.tv, AniList --------------------------------------------------------------

#[derive(Clone, Default)]
struct ExtrasMock {
    base: Arc<std::sync::Mutex<String>>,
    omdb: Arc<AtomicUsize>,
    omdb_limited: Arc<std::sync::atomic::AtomicBool>,
    fanart: Arc<AtomicUsize>,
    anilist: Arc<AtomicUsize>,
}

async fn omdb_get(
    State(m): State<ExtrasMock>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    m.omdb.fetch_add(1, Ordering::SeqCst);
    if m.omdb_limited.load(Ordering::SeqCst) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"Response": "False", "Error": "Request limit reached!"})),
        )
            .into_response();
    }
    if q.get("apikey").map(String::as_str) != Some("omdbkey") {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"Response": "False", "Error": "Invalid API key!"})),
        )
            .into_response();
    }
    match q.get("i").map(String::as_str) {
        Some("tt0133093") => ([("content-type", "application/json")], OMDB_MATRIX).into_response(),
        _ => Json(json!({"Response": "False", "Error": "Incorrect IMDb ID."})).into_response(),
    }
}

async fn fanart_get(
    State(m): State<ExtrasMock>,
    Path((kind, id)): Path<(String, i64)>,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    m.fanart.fetch_add(1, Ordering::SeqCst);
    if q.get("api_key").map(String::as_str) != Some("fankey") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let base = m.base.lock().unwrap().clone();
    let body = match (kind.as_str(), id) {
        ("movies", 603) => FANART_MOVIE,
        ("tv", 81797) => FANART_TV,
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    (
        [("content-type", "application/json")],
        body.replace("https://assets.fanart.tv", &format!("{base}/assets")),
    )
        .into_response()
}

async fn fanart_asset(Path(rest): Path<String>) -> Response {
    ([("content-type", "image/png")], png(rest.len() as u32)).into_response()
}

async fn anilist_post(State(m): State<ExtrasMock>, Json(b): Json<Value>) -> Response {
    m.anilist.fetch_add(1, Ordering::SeqCst);
    let q = b["query"].as_str().unwrap_or("");
    let body = if q.contains("Page(") {
        ANILIST_SEARCH
    } else if b["variables"]["id"] == 25777 {
        ANILIST_SEQUEL
    } else {
        return Json(json!({"data": {"Media": null}})).into_response();
    };
    ([("content-type", "application/json")], body).into_response()
}

async fn extras_server() -> (String, ExtrasMock) {
    let m = ExtrasMock::default();
    let app = Router::new()
        .route("/omdb/", get(omdb_get))
        .route("/fanart/v3/:kind/:id", get(fanart_get))
        .route("/assets/*rest", get(fanart_asset))
        .route("/anilist", axum::routing::post(anilist_post))
        .with_state(m.clone());
    let base = serve(app).await;
    *m.base.lock().unwrap() = base.clone();
    (base, m)
}

#[tokio::test]
async fn optional_sources_ratings_logos_and_anime_numbering_with_caching() {
    let db = db!();
    let c = &db.cat;
    let s = seed(c).await;
    let art_dir = tempfile::tempdir().unwrap();
    let art = ArtStore::new(art_dir.path()).unwrap();
    let (e, _t) = tmdb_enricher(c, &art, None).await;
    e.enrich_title(s.matrix.0).await.unwrap();
    e.enrich_title(s.show.0).await.unwrap();

    // Off without keys: nothing to do and nothing written.
    assert_eq!(e.clone().run_extras(10).await.unwrap(), 0);
    assert!(meta(db.pool(), s.matrix).await.get("ratings").is_none());

    // An anime show with seasons 1 and 2 in the library.
    let aot = c
        .upsert_show(&NewTitle {
            name: "Attack on Titan".into(),
            year: Some(2013),
            ..Default::default()
        })
        .await
        .unwrap();
    sqlx::query("UPDATE titles SET metadata = metadata || '{\"genres\": [\"Animation\"], \"originalLanguage\": \"ja\"}' WHERE id = $1").bind(aot.0).execute(db.pool()).await.unwrap();
    let mut eps = Vec::new();
    for (sn, count) in [(1, 3), (2, 2)] {
        let season = c.upsert_season(aot, sn, &NewTitle::new("")).await.unwrap();
        for n in 1..=count {
            eps.push((
                sn,
                n,
                c.upsert_episode(season, n, &NewTitle::new(""))
                    .await
                    .unwrap(),
            ));
        }
    }

    let (base, mock) = extras_server().await;
    let cfg = MetadataConfig {
        omdb_api_key: Some("omdbkey".into()),
        fanart_api_key: Some("fankey".into()),
        anilist: true,
        omdb_base_url: Some(format!("{base}/omdb")),
        fanart_base_url: Some(format!("{base}/fanart")),
        anilist_url: Some(format!("{base}/anilist")),
        ..Default::default()
    };
    let e = e.with_extras(cfg.extras().unwrap());
    let did = e.run_extras(10).await.unwrap();
    assert!(did >= 4, "{did}");

    // OMDb ratings.
    let m = meta(db.pool(), s.matrix).await;
    assert_eq!(
        m["ratings"],
        json!({"imdb": 8.7, "imdbVotes": 2_100_000, "rottenTomatoes": 83, "metacritic": 73})
    );
    assert!(m["ratingsAt"].is_string());

    // fanart.tv: the best English HD logo, clear art and banner are stored as artwork.
    for k in ["clearlogo", "clearart", "banner"] {
        let key = m[k]
            .as_str()
            .unwrap_or_else(|| panic!("{k} missing"))
            .strip_prefix("/api/v1/art/")
            .unwrap();
        assert!(art.has(key), "{k}");
    }
    let show = meta(db.pool(), s.show).await;
    assert!(
        show["clearlogo"].is_string(),
        "shows are looked up by TVDB id"
    );

    // AniList: titles, the season chain, and absolute numbers where unset.
    let a = meta(db.pool(), aot).await;
    assert_eq!(a["anime"]["titles"]["romaji"], "Shingeki no Kyojin");
    assert_eq!(a["anime"]["titles"]["english"], "Attack on Titan");
    assert_eq!(
        a["anime"]["seasons"],
        json!([{"id": 16498, "episodes": 25, "offset": 0}, {"id": 25777, "episodes": 12, "offset": 25}])
    );
    let abs: Vec<(i32, i32, Option<i32>)> = sqlx::query_as("SELECT s.season_number, e.episode_number, e.absolute_number FROM titles e JOIN titles s ON s.id = e.parent_id WHERE s.parent_id = $1 ORDER BY 1, 2").bind(aot.0).fetch_all(db.pool()).await.unwrap();
    assert_eq!(
        abs,
        vec![
            (1, 1, Some(1)),
            (1, 2, Some(2)),
            (1, 3, Some(3)),
            (2, 1, Some(26)),
            (2, 2, Some(27))
        ]
    );

    // Everything is done: nothing more is asked of anyone, and a forced re-check is served from the cache.
    let (o, f, an) = (
        mock.omdb.load(Ordering::SeqCst),
        mock.fanart.load(Ordering::SeqCst),
        mock.anilist.load(Ordering::SeqCst),
    );
    assert_eq!(e.run_extras(10).await.unwrap(), 0);
    sqlx::query("UPDATE titles SET metadata = metadata - 'ratingsAt' - 'fanartAt' - 'anilistAt'")
        .execute(db.pool())
        .await
        .unwrap();
    e.run_extras(10).await.unwrap();
    assert_eq!(
        (
            mock.omdb.load(Ordering::SeqCst),
            mock.fanart.load(Ordering::SeqCst),
            mock.anilist.load(Ordering::SeqCst)
        ),
        (o, f, an),
        "responses are cached"
    );

    // OMDb's daily limit: stop asking, write nothing for the title.
    sqlx::query("DELETE FROM external_cache")
        .execute(db.pool())
        .await
        .unwrap();
    sqlx::query("UPDATE titles SET metadata = metadata - 'ratingsAt' WHERE id = $1")
        .bind(s.matrix.0)
        .execute(db.pool())
        .await
        .unwrap();
    mock.omdb_limited.store(true, Ordering::SeqCst);
    let before = mock.omdb.load(Ordering::SeqCst);
    e.run_extras(10).await.unwrap();
    e.run_extras(10).await.unwrap();
    assert_eq!(
        mock.omdb.load(Ordering::SeqCst),
        before + 1,
        "paused after the first limit answer"
    );
    assert!(meta(db.pool(), s.matrix).await.get("ratingsAt").is_none());
    db.finish().await;
}

#[tokio::test]
async fn metadata_config_leaves_everything_off_without_keys() {
    let cfg = MetadataConfig::default();
    assert!(cfg.tmdb().unwrap().is_none());
    let x = cfg.extras().unwrap();
    assert!(x.omdb.is_none() && x.fanart.is_none() && x.anilist.is_none());
    let on = MetadataConfig {
        tmdb_api_key: Some("k".into()),
        metadata_language: Some("de-DE".into()),
        ..Default::default()
    };
    assert_eq!(on.tmdb().unwrap().unwrap().language_code(), "de");
}

// ---- locked fields and NFO ----------------------------------------------------------------

#[tokio::test]
async fn enrichment_never_overwrites_locked_fields() {
    let db = db!();
    let c = &db.cat;
    let s = seed(c).await;
    let art_dir = tempfile::tempdir().unwrap();
    let art = ArtStore::new(art_dir.path()).unwrap();
    let (e, _mock) = tmdb_enricher(c, &art, Some("US")).await;
    // An admin edited these by hand: the overview, the tagline, the genres and the poster.
    sqlx::query(
        "UPDATE titles SET overview = 'Mine.', locked_fields = ARRAY['overview', 'tagline', 'genres', 'poster', 'contentRating'],
                metadata = metadata || '{\"tagline\": \"My tagline\", \"genres\": [\"Cult\"], \"poster\": \"/api/v1/art/mine\", \"contentRating\": \"M\"}'::jsonb
         WHERE id = $1",
    )
    .bind(s.matrix.0)
    .execute(db.pool())
    .await
    .unwrap();
    assert_eq!(
        e.enrich_title(s.matrix.0).await.unwrap(),
        Outcome::Matched { tmdb_id: 603 }
    );
    let m = meta(db.pool(), s.matrix).await;
    assert_eq!(m["tagline"], "My tagline");
    assert_eq!(m["genres"], json!(["Cult"]));
    assert_eq!(m["poster"], "/api/v1/art/mine");
    assert_eq!(m["contentRating"], "M");
    assert!(
        m.get("bg").is_none(),
        "no palette is made for a poster TMDB did not supply"
    );
    let ov: String = sqlx::query_scalar("SELECT overview FROM titles WHERE id = $1")
        .bind(s.matrix.0)
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(ov, "Mine.");
    // Everything else was enriched as usual.
    assert_eq!(m["tmdbMatched"], true);
    assert!(
        m["backdrop"].as_str().is_some() && m["cast"].as_array().is_some_and(|c| !c.is_empty())
    );
    assert!(
        m["certifications"].is_null(),
        "certifications follow the locked contentRating"
    );

    // A forced refresh (deeper metadata pass) keeps them too, and so does a re-match to the same title.
    sqlx::query("UPDATE titles SET metadata = metadata - 'tmdbDepth' WHERE id = $1")
        .bind(s.matrix.0)
        .execute(db.pool())
        .await
        .unwrap();
    e.enrich_title(s.matrix.0).await.unwrap();
    e.rematch(s.matrix.0, 603).await.unwrap();
    let m = meta(db.pool(), s.matrix).await;
    assert_eq!(
        (m["tagline"].as_str(), m["poster"].as_str()),
        (Some("My tagline"), Some("/api/v1/art/mine"))
    );
    let ov: String = sqlx::query_scalar("SELECT overview FROM titles WHERE id = $1")
        .bind(s.matrix.0)
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(ov, "Mine.");

    // A locked title is not renamed by a re-match; an unlocked year is.
    sqlx::query("UPDATE titles SET name = 'Matrix Custom', locked_fields = locked_fields || ARRAY['title'] WHERE id = $1").bind(s.matrix.0).execute(db.pool()).await.unwrap();
    e.rematch(s.matrix.0, 603).await.unwrap();
    let name: String = sqlx::query_scalar("SELECT name FROM titles WHERE id = $1")
        .bind(s.matrix.0)
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(name, "Matrix Custom");
    db.finish().await;
}

#[test]
fn match_confidence_is_scored() {
    let hit = |id: i64, date: &str| tachyon_metadata::tmdb::SearchHit {
        id,
        title: Some("Twin".into()),
        release_date: Some(date.into()),
        popularity: 1.0,
        ..Default::default()
    };
    let hits = [hit(1, "2001-01-01"), hit(2, "2001-06-01")];
    let (_, c) = enrich::pick_match_scored(&hits, "Twin", Some(2001)).unwrap();
    assert!((c - 0.65).abs() < 1e-9, "same year but ambiguous: {c}");
    let (_, c) = enrich::pick_match_scored(&hits[..1], "Twin", Some(2001)).unwrap();
    assert!((c - 0.95).abs() < 1e-9);
    let (_, c) = enrich::pick_match_scored(&hits[..1], "Twin", Some(2002)).unwrap();
    assert!((c - 0.75).abs() < 1e-9);
    let (_, c) = enrich::pick_match_scored(&hits[..1], "Twin", None).unwrap();
    assert!((c - 0.60).abs() < 1e-9 && c < enrich::REVIEW_THRESHOLD);
    assert!(enrich::pick_match_scored(&hits, "Other", Some(2001)).is_none());
}

fn local_source(root: &std::path::Path) -> Arc<tachyon_source::Source> {
    let cfg: tachyon_source::SourceConfig =
        serde_json::from_value(json!({"name": "disk", "kind": "local", "root": root})).unwrap();
    Arc::new(tachyon_source::Source::new(cfg).unwrap())
}

#[tokio::test]
async fn nfo_files_win_over_tmdb_and_are_locked() {
    let db = db!();
    let c = &db.cat;
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("Movies/The Matrix (1999)");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("The.Matrix.1999.1080p.mkv"), b"x").unwrap();
    std::fs::write(dir.join("poster.jpg"), png(7)).unwrap();
    std::fs::write(
        dir.join("The.Matrix.1999.1080p.nfo"),
        "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<movie><title>Matrix, The (Remaster)</title><sorttitle>Matrix 1</sorttitle><year>1999</year><plot>NFO plot &amp; more.</plot><tagline>NFO tagline</tagline>\
         <mpaa>Rated M</mpaa><genre>Cult</genre><thumb aspect=\"poster\">poster.jpg</thumb><thumb aspect=\"poster\">http://x/y.jpg</thumb><uniqueid type=\"tmdb\" default=\"true\">603</uniqueid></movie>\nhttps://www.themoviedb.org/movie/603",
    )
    .unwrap();
    let src = c
        .upsert_source("disk", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let movie = c
        .upsert_movie(&NewTitle {
            name: "The Matrix".into(),
            year: Some(1999),
            ..Default::default()
        })
        .await
        .unwrap();
    let f = c
        .upsert_file(
            src,
            "Movies/The Matrix (1999)/The.Matrix.1999.1080p.mkv",
            1,
            None,
            None,
            &json!({}),
        )
        .await
        .unwrap();
    c.attach_file_to_title(f, movie).await.unwrap();
    // A second movie in a folder without an NFO.
    let bare = c
        .upsert_movie(&NewTitle {
            name: "Heat".into(),
            year: Some(1995),
            ..Default::default()
        })
        .await
        .unwrap();
    let f2 = c
        .upsert_file(src, "Movies/Heat/Heat.mkv", 1, None, None, &json!({}))
        .await
        .unwrap();
    c.attach_file_to_title(f2, bare).await.unwrap();

    let art_dir = tempfile::tempdir().unwrap();
    let art = ArtStore::new(art_dir.path()).unwrap();
    let nfo = nfo::NfoImporter::new(
        c.pool().clone(),
        art.clone(),
        HashMap::from([("disk".to_owned(), local_source(root.path()))]),
    );
    let mut failed = Vec::new();
    assert_eq!(nfo.run_once(10, &mut failed).await.unwrap(), 2);
    assert_eq!(
        nfo.run_once(10, &mut failed).await.unwrap(),
        0,
        "each title is looked at once"
    );

    let (name, sort, overview, tmdb, locked): (
        String,
        String,
        Option<String>,
        Option<i64>,
        Vec<String>,
    ) = sqlx::query_as(
        "SELECT name, sort_name, overview, tmdb_id, locked_fields FROM titles WHERE id = $1",
    )
    .bind(movie.0)
    .fetch_one(db.pool())
    .await
    .unwrap();
    assert_eq!(
        (name.as_str(), sort.as_str(), overview.as_deref(), tmdb),
        (
            "Matrix, The (Remaster)",
            "matrix 1",
            Some("NFO plot & more."),
            Some(603)
        )
    );
    for f in [
        "title",
        "sortTitle",
        "overview",
        "tagline",
        "contentRating",
        "genres",
        "tmdbId",
        "poster",
    ] {
        assert!(locked.iter().any(|l| l == f), "{f} locked: {locked:?}");
    }
    let m = meta(db.pool(), movie).await;
    assert_eq!(
        (
            m["tagline"].as_str(),
            m["contentRating"].as_str(),
            m["genres"].clone()
        ),
        (Some("NFO tagline"), Some("M"), json!(["Cult"]))
    );
    assert!(
        m["poster"].as_str().unwrap().starts_with("/api/v1/art/"),
        "the local poster file was stored"
    );
    assert!(m["nfoFields"].as_array().unwrap().len() >= 8);
    // The movie without an NFO was marked checked and left alone.
    let (n, locked): (String, Vec<String>) =
        sqlx::query_as("SELECT name, locked_fields FROM titles WHERE id = $1")
            .bind(bare.0)
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!((n.as_str(), locked.len()), ("Heat", 0));

    // TMDB enrichment afterwards fills the gaps but the NFO's values stay, poster included.
    let poster = m["poster"].clone();
    let (e, _mock) = tmdb_enricher(c, &art, Some("US")).await;
    assert_eq!(
        e.enrich_title(movie.0).await.unwrap(),
        Outcome::Matched { tmdb_id: 603 }
    );
    let m = meta(db.pool(), movie).await;
    assert_eq!(
        (
            m["tagline"].as_str(),
            m["contentRating"].as_str(),
            m["poster"].clone()
        ),
        (Some("NFO tagline"), Some("M"), poster)
    );
    let ov: String = sqlx::query_scalar("SELECT overview FROM titles WHERE id = $1")
        .bind(movie.0)
        .fetch_one(db.pool())
        .await
        .unwrap();
    assert_eq!(ov, "NFO plot & more.");
    assert!(
        m["backdrop"].as_str().is_some(),
        "unlocked backdrop still comes from TMDB"
    );

    // An admin's own edit beats a later NFO re-read; an NFO-locked field refreshes.
    sqlx::query("UPDATE titles SET overview = 'Admin words', metadata = metadata - 'nfoFields' || jsonb_build_object('nfoFields', (metadata->'nfoFields') - 'overview') WHERE id = $1").bind(movie.0).execute(db.pool()).await.unwrap();
    std::fs::write(
        dir.join("The.Matrix.1999.1080p.nfo"),
        "<movie><title>Matrix, The (Remaster 2)</title><plot>Changed plot</plot></movie>",
    )
    .unwrap();
    let r = nfo.import_title(movie.0).await.unwrap();
    assert!(
        r.found
            && r.fields.contains(&"title".to_string())
            && !r.fields.contains(&"overview".to_string()),
        "{r:?}"
    );
    let (name, ov): (String, String) =
        sqlx::query_as("SELECT name, overview FROM titles WHERE id = $1")
            .bind(movie.0)
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!(
        (name.as_str(), ov.as_str()),
        ("Matrix, The (Remaster 2)", "Admin words")
    );
    db.finish().await;
}

#[tokio::test]
async fn show_and_episode_nfos() {
    let db = db!();
    let c = &db.cat;
    let root = tempfile::tempdir().unwrap();
    let season = root.path().join("Shows/Severance/Season 1");
    std::fs::create_dir_all(&season).unwrap();
    std::fs::write(season.join("Severance.S01E01.mkv"), b"x").unwrap();
    std::fs::write(season.join("Severance.S01E01.nfo"), "<episodedetails><title>Good News About Hell</title><season>1</season><episode>1</episode><plot>Mark starts.</plot><aired>2022-02-18</aired></episodedetails>").unwrap();
    std::fs::write(root.path().join("Shows/Severance/tvshow.nfo"), "<tvshow><title>Severance</title><year>2022</year><plot>Work/life split.</plot><studio>Apple TV+</studio><uniqueid type=\"tmdb\">95396</uniqueid><uniqueid type=\"tvdb\">371980</uniqueid></tvshow>").unwrap();
    let src = c
        .upsert_source("disk", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let show = c
        .upsert_show(&NewTitle {
            name: "Severance".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let s1 = c
        .upsert_season(show, 1, &NewTitle::default())
        .await
        .unwrap();
    let ep = c
        .upsert_episode(
            s1,
            1,
            &NewTitle {
                name: "Episode 1".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let f = c
        .upsert_file(
            src,
            "Shows/Severance/Season 1/Severance.S01E01.mkv",
            1,
            None,
            None,
            &json!({}),
        )
        .await
        .unwrap();
    c.attach_file_to_title(f, ep).await.unwrap();

    let art_dir = tempfile::tempdir().unwrap();
    let nfo = nfo::NfoImporter::new(
        c.pool().clone(),
        ArtStore::new(art_dir.path()).unwrap(),
        HashMap::from([("disk".to_owned(), local_source(root.path()))]),
    );
    // Episodes are only looked at once their show has a tvshow.nfo.
    assert_eq!(nfo.pending(10, &[]).await.unwrap(), vec![show.0]);
    assert!(nfo.import_title(show.0).await.unwrap().found);
    assert_eq!(nfo.pending(10, &[]).await.unwrap(), vec![ep.0]);
    assert!(nfo.import_title(ep.0).await.unwrap().found);
    let (tmdb, tvdb, ov): (Option<i64>, Option<i64>, Option<String>) =
        sqlx::query_as("SELECT tmdb_id, tvdb_id, overview FROM titles WHERE id = $1")
            .bind(show.0)
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!(
        (tmdb, tvdb, ov.as_deref()),
        (Some(95396), Some(371980), Some("Work/life split."))
    );
    assert_eq!(meta(db.pool(), show).await["studios"], json!(["Apple TV+"]));
    let (name, ov, air): (String, Option<String>, Option<chrono::NaiveDate>) =
        sqlx::query_as("SELECT name, overview, air_date FROM titles WHERE id = $1")
            .bind(ep.0)
            .fetch_one(db.pool())
            .await
            .unwrap();
    assert_eq!(
        (name.as_str(), ov.as_deref()),
        ("Good News About Hell", Some("Mark starts."))
    );
    assert_eq!(air.map(|d| d.to_string()).as_deref(), Some("2022-02-18"));
    assert!(nfo.pending(10, &[]).await.unwrap().is_empty());
    db.finish().await;
}

#[tokio::test]
async fn a_name_without_letters_takes_the_tmdb_title() {
    let db = db!();
    let c = &db.cat;
    let art_dir = tempfile::tempdir().unwrap();
    let (base, _mock) = tmdb_server().await;
    let tmdb = TmdbClient::new(
        "key",
        Some(&format!("{base}/3")),
        Some(&format!("{base}/t/p")),
    )
    .unwrap();
    let e = Enricher::new(
        c.pool().clone(),
        tmdb,
        ArtStore::new(art_dir.path()).unwrap(),
    );
    // A Blu-ray stream file under a folder the parser didn't read: the name is the file stem.
    let disc = c
        .upsert_movie(&NewTitle {
            name: "00000".into(),
            year: Some(1999),
            tmdb_id: Some(603),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(matches!(
        e.enrich_title(disc.0).await.unwrap(),
        Outcome::Matched { .. }
    ));
    let t = c.title(disc).await.unwrap().unwrap();
    assert_eq!(t.name, "The Matrix");
    // All one case, from a dotted file name: TMDB's casing wins too.
    let lower = c
        .upsert_movie(&NewTitle {
            name: "the matrix".into(),
            year: Some(1999),
            tmdb_id: Some(603),
            ..Default::default()
        })
        .await;
    if let Ok(lower) = lower {
        sqlx::query("UPDATE titles SET tmdb_id = NULL WHERE id = $1")
            .bind(disc.0)
            .execute(c.pool())
            .await
            .unwrap();
        sqlx::query("UPDATE titles SET tmdb_id = 603 WHERE id = $1")
            .bind(lower.0)
            .execute(c.pool())
            .await
            .unwrap();
        assert!(matches!(
            e.enrich_title(lower.0).await.unwrap(),
            Outcome::Matched { .. }
        ));
        assert_eq!(c.title(lower).await.unwrap().unwrap().name, "The Matrix");
    }
    db.finish().await;
}

#[tokio::test]
async fn list_indexed_names_match_and_take_the_tmdb_title() {
    let db = db!();
    let c = &db.cat;
    let art_dir = tempfile::tempdir().unwrap();
    let (e, _mock) = tmdb_enricher(c, &ArtStore::new(art_dir.path()).unwrap(), None).await;
    // "010 The Matrix" finds nothing as filed; the index-less title matches (year agrees).
    let t = NewTitle {
        name: "010 The Matrix".into(),
        year: Some(1999),
        ..Default::default()
    };
    let id = c.upsert_movie(&t).await.unwrap();
    assert!(matches!(
        e.enrich_title(id.0).await.unwrap(),
        Outcome::Matched { .. }
    ));
    assert_eq!(c.title(id).await.unwrap().unwrap().name, "The Matrix");
    sqlx::query("UPDATE titles SET tmdb_id = NULL, name = '039 The Matrix 2' WHERE id = $1")
        .bind(id.0)
        .execute(c.pool())
        .await
        .unwrap();
    // Already matched (poster from Plex) but still wearing the index: "039 The Matrix" -> "The Matrix".
    let m = c
        .upsert_movie(&NewTitle {
            name: "039 The Matrix".into(),
            year: Some(1999),
            tmdb_id: Some(603),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(matches!(
        e.enrich_title(m.0).await.unwrap(),
        Outcome::Matched { .. }
    ));
    assert_eq!(c.title(m).await.unwrap().unwrap().name, "The Matrix");
    db.finish().await;
}

#[tokio::test]
async fn letterless_names_are_rederived_from_file_paths() {
    let db = db!();
    let c = &db.cat;
    let art_dir = tempfile::tempdir().unwrap();
    let (e, _mock) = tmdb_enricher(c, &ArtStore::new(art_dir.path()).unwrap(), None).await;
    let src = c
        .upsert_source("discsrc", SourceKind::Http, &json!({}))
        .await
        .unwrap();
    let id = c
        .upsert_movie(&NewTitle {
            name: "00000".into(),
            year: Some(2006),
            ..Default::default()
        })
        .await
        .unwrap();
    let f = c
        .upsert_file(
            src,
            "Movies/Nightbreed (2006)/STREAM/00000.m2ts",
            1000,
            None,
            None,
            &json!({}),
        )
        .await
        .unwrap();
    c.attach_file_to_title(f, id).await.unwrap();
    e.enrich_title(id.0).await.unwrap();
    assert_eq!(c.title(id).await.unwrap().unwrap().name, "Nightbreed");
    db.finish().await;
}

// ---- title variants ------------------------------------------------------------------------

async fn enrich_named(
    c: &Catalog,
    e: &Enricher,
    name: &str,
    year: Option<i32>,
    show: bool,
) -> (Outcome, Value) {
    let t = NewTitle {
        name: name.into(),
        year,
        ..Default::default()
    };
    let id = if show {
        c.upsert_show(&t).await.unwrap()
    } else {
        c.upsert_movie(&t).await.unwrap()
    };
    let out = e.enrich_title(id.0).await.unwrap();
    // The mock gives every film TMDB id 603, and an unassigned title merges into one that already has
    // its id: let go of it so each variant case stays its own title to read back.
    sqlx::query("UPDATE titles SET tmdb_id = NULL WHERE id = $1")
        .bind(id.0)
        .execute(c.pool())
        .await
        .unwrap();
    (out, meta(c.pool(), id).await)
}

#[tokio::test]
async fn unmatched_titles_match_through_query_variants() {
    let db = db!();
    let c = &db.cat;
    let art_dir = tempfile::tempdir().unwrap();
    let (e, _mock) = tmdb_enricher(c, &ArtStore::new(art_dir.path()).unwrap(), None).await;

    // (name, year, show, confidence): a sequel number dropped from the middle ...
    let (out, m) = enrich_named(
        c,
        &e,
        "Pirates Of The Caribbean 3 At Worlds End",
        Some(2007),
        false,
    )
    .await;
    assert_eq!(out, Outcome::Matched { tmdb_id: 603 });
    assert_eq!(m["tmdbMatched"], true);
    // ... half of "A aka B" (a rewrite: never above the derived cap) ...
    let (out, m) = enrich_named(
        c,
        &e,
        "Ging chaat goo si aka Police Story",
        Some(1985),
        false,
    )
    .await;
    assert_eq!(out, Outcome::Matched { tmdb_id: 603 });
    assert_eq!(m["matchConfidence"], 0.8);
    // ... half of "A-B" ...
    let (out, _) = enrich_named(c, &e, "Fin de semana salvaje-Bone Lake", Some(2024), false).await;
    assert_eq!(out, Outcome::Matched { tmdb_id: 603 });
    // ... the title in its guessed language ...
    let (out, m) = enrich_named(c, &e, "Premier Contact", Some(2016), false).await;
    assert_eq!(out, Outcome::Matched { tmdb_id: 603 });
    assert_eq!(m["matchConfidence"], 0.95);
    // ... a title in another script, searched in that language ...
    let (out, _) = enrich_named(c, &e, "Рассвет мертвецов", Some(1978), false).await;
    assert_eq!(out, Outcome::Matched { tmdb_id: 603 });
    // ... an edition tag and a stale year (a year off by one is tolerated, with less confidence) ...
    let (out, m) = enrich_named(c, &e, "Nightbreed 1990 DC", Some(1989), false).await;
    assert_eq!(out, Outcome::Matched { tmdb_id: 603 });
    assert_eq!(m["matchConfidence"], 0.75);
    // ... an episode marker left in a show's name, and one script of a mixed-script name.
    let (out, _) = enrich_named(c, &e, "Becoming Witch S01E06", None, true).await;
    assert_eq!(out, Outcome::Matched { tmdb_id: 37854 });
    let (out, _) = enrich_named(c, &e, "主君的太阳 The Master's Sun", None, true).await;
    assert_eq!(out, Outcome::Matched { tmdb_id: 37854 });
    db.finish().await;
}

#[tokio::test]
async fn variants_do_not_accept_weak_matches_and_flag_the_other_kind() {
    let db = db!();
    let c = &db.cat;
    let art_dir = tempfile::tempdir().unwrap();
    let (e, _mock) = tmdb_enricher(c, &ArtStore::new(art_dir.path()).unwrap(), None).await;
    // The half's name is right but it is a 1960 film and ours is 2001.
    let (out, m) = enrich_named(c, &e, "Foo Bar - Baz Qux", Some(2001), false).await;
    assert_eq!(out, Outcome::NoMatch);
    assert_eq!(m["tmdbMatched"], false);
    assert_eq!(
        m["matcherVersion"],
        tachyon_metadata::enrich::MATCHER_VERSION
    );
    // A "movie" that is an episode of a show: not matched as a film, but the show is noted.
    let (out, m) = enrich_named(c, &e, "Oshin 068", None, false).await;
    assert_eq!(out, Outcome::NoMatch);
    assert_eq!(m["otherKindMatch"]["kind"], "show");
    assert_eq!(m["otherKindMatch"]["tmdbId"], 37854);
    db.finish().await;
}

#[tokio::test]
async fn titles_unmatched_by_an_older_matcher_are_retried_once() {
    let db = db!();
    let c = &db.cat;
    let art_dir = tempfile::tempdir().unwrap();
    let (e, _mock) = tmdb_enricher(c, &ArtStore::new(art_dir.path()).unwrap(), None).await;
    let old = c
        .upsert_movie(&NewTitle {
            name: "Nothing Here".into(),
            year: Some(2001),
            ..Default::default()
        })
        .await
        .unwrap();
    let manual = c
        .upsert_movie(&NewTitle {
            name: "Unmatched By Hand".into(),
            year: Some(2002),
            ..Default::default()
        })
        .await
        .unwrap();
    sqlx::query("UPDATE titles SET metadata = metadata || '{\"enrichedAt\": \"2026-01-01T00:00:00Z\", \"tmdbMatched\": false}' WHERE id = $1").bind(old.0).execute(c.pool()).await.unwrap();
    sqlx::query("UPDATE titles SET metadata = metadata || '{\"enrichedAt\": \"2026-01-01T00:00:00Z\", \"tmdbMatched\": false, \"matchSource\": \"manual\"}' WHERE id = $1").bind(manual.0).execute(c.pool()).await.unwrap();
    assert_eq!(
        e.pending(10, &[]).await.unwrap(),
        vec![old.0],
        "old unmatched titles are queued, hand-unmatched ones are not"
    );
    assert_eq!(e.enrich_title(old.0).await.unwrap(), Outcome::NoMatch);
    assert!(
        e.pending(10, &[]).await.unwrap().is_empty(),
        "and only once"
    );
    db.finish().await;
}

/// Names filed with a release site's address in front lose it: a film is renamed, the same show
/// filed under several domain endings becomes one show (the matched one kept), and an unmatched one
/// is looked up again under its clean name. A locked name is left alone.
#[tokio::test]
async fn release_site_addresses_come_off_title_names() {
    let db = db!();
    let c = &db.cat;
    let art_dir = tempfile::tempdir().unwrap();
    let art = ArtStore::new(art_dir.path()).unwrap();
    let tmdb = TmdbClient::new(
        "key",
        Some("http://127.0.0.1:9/3"),
        Some("http://127.0.0.1:9/t/p"),
    )
    .unwrap();
    let e = Enricher::new(c.pool().clone(), tmdb, art);
    let p = c.pool();
    let ins = |kind: &'static str, name: &'static str, year: i32, tmdb: Option<i64>| async move {
        sqlx::query_scalar::<_, i64>(
            "INSERT INTO titles (kind, name, sort_name, year, tmdb_id, metadata)
             VALUES ($1, $2, lower($2), $3, $4, '{\"enrichedAt\": \"2026-01-01T00:00:00Z\"}') RETURNING id",
        )
        .bind(kind)
        .bind(name)
        .bind(year)
        .bind(tmdb)
        .fetch_one(p)
        .await
        .unwrap()
    };
    let film = ins(
        "movie",
        "www 1TamilMV de - A Deadly Affair The Pamela Smart Story",
        2026,
        Some(1_831_555),
    )
    .await;
    let matched = ins("show", "www 1TamilMV cz - Heart Beat", 2024, Some(248_064)).await;
    let dup1 = ins("show", "www 1TamilMV eu - Heart Beat", 2024, None).await;
    let dup2 = ins("show", "www.1TamilMV.tax - Heart Beat", 2024, None).await;
    let lonely = ins("show", "www 1TamilMV cards - Sshhh", 2023, None).await;
    let locked = ins("show", "www Locked de - Kept As Is", 2020, None).await;
    sqlx::query("UPDATE titles SET locked_fields = '{title}' WHERE id = $1")
        .bind(locked)
        .execute(p)
        .await
        .unwrap();
    let normal = ins("show", "Ewww That's Growth", 2020, None).await;
    // a file on one of the duplicates, so the merge has something to move
    let src = c
        .upsert_source("s", SourceKind::Local, &json!({"root": "/tmp"}))
        .await
        .unwrap();
    sqlx::query("INSERT INTO files (source_id, path, size, title_id, state) VALUES ($1, 'x/ep1.mkv', 1, $2, 'available')")
        .bind(src.0).bind(dup1).execute(p).await.unwrap();

    let n = e.repair_site_prefixed_names(100).await.unwrap();
    assert!(n >= 4, "repaired {n}");

    let name = |id: i64| async move {
        sqlx::query_scalar::<_, Option<String>>("SELECT name FROM titles WHERE id = $1")
            .bind(id)
            .fetch_one(p)
            .await
            .ok()
            .flatten()
    };
    assert_eq!(
        name(film).await.as_deref(),
        Some("A Deadly Affair The Pamela Smart Story")
    );
    assert_eq!(
        name(matched).await.as_deref(),
        Some("Heart Beat"),
        "the matched show is the one kept"
    );
    assert_eq!(name(dup1).await, None, "merged into the matched show");
    assert_eq!(name(dup2).await, None, "merged into the matched show");
    let moved: i64 = sqlx::query_scalar("SELECT title_id FROM files WHERE path = 'x/ep1.mkv'")
        .fetch_one(p)
        .await
        .unwrap();
    assert_eq!(
        moved, matched,
        "the duplicate's file now belongs to the kept show"
    );
    assert_eq!(name(lonely).await.as_deref(), Some("Sshhh"));
    let again: bool =
        sqlx::query_scalar("SELECT NOT (metadata ? 'enrichedAt') FROM titles WHERE id = $1")
            .bind(lonely)
            .fetch_one(p)
            .await
            .unwrap();
    assert!(
        again,
        "an unmatched one is looked up again under its clean name"
    );
    assert_eq!(
        name(locked).await.as_deref(),
        Some("www Locked de - Kept As Is")
    );
    assert_eq!(name(normal).await.as_deref(), Some("Ewww That's Growth"));
    assert_eq!(
        e.repair_site_prefixed_names(100).await.unwrap(),
        0,
        "nothing left to do"
    );
    db.finish().await;
}

/// What the earlier name fixes leave behind: the same TMDB show twice under one name (one without
/// a year, below the review threshold), an unmatched title that only lacks its year, and a film
/// whose second version was read as a one-episode show. Real, different titles stay apart.
#[tokio::test]
async fn leftover_duplicates_are_merged() {
    let db = db!();
    let c = &db.cat;
    let art_dir = tempfile::tempdir().unwrap();
    let art = ArtStore::new(art_dir.path()).unwrap();
    let tmdb = TmdbClient::new(
        "key",
        Some("http://127.0.0.1:9/3"),
        Some("http://127.0.0.1:9/t/p"),
    )
    .unwrap();
    let e = Enricher::new(c.pool().clone(), tmdb, art);
    let p = c.pool();
    let lib: i64 = sqlx::query_scalar(
        "INSERT INTO libraries (name, kind, rules) VALUES ('Movies', 'movies', '{}') RETURNING id",
    )
    .fetch_one(p)
    .await
    .unwrap();
    let src = c
        .upsert_source("s", SourceKind::Local, &json!({"root": "/tmp"}))
        .await
        .unwrap();
    let ins = |kind: &'static str,
               name: &'static str,
               year: Option<i32>,
               tmdb: Option<i64>,
               meta: Value,
               library: Option<i64>| async move {
        sqlx::query_scalar::<_, i64>(
            "INSERT INTO titles (kind, name, sort_name, year, tmdb_id, metadata, library_id)
             VALUES ($1, $2, lower($2), $3, $4, $5, $6) RETURNING id",
        )
        .bind(kind)
        .bind(name)
        .bind(year)
        .bind(tmdb)
        .bind(meta)
        .bind(library)
        .fetch_one(p)
        .await
        .unwrap()
    };
    let file = |title: i64, path: &'static str| async move {
        sqlx::query("INSERT INTO files (source_id, path, size, title_id, state) VALUES ($1, $2, 1, $3, 'available')")
            .bind(src.0).bind(path).bind(title).execute(p).await.unwrap();
    };
    // 1. same TMDB show, same name; the second has the id in its metadata and a low confidence
    let owner = ins(
        "show",
        "Heart Beat",
        Some(2024),
        Some(248_064),
        json!({"enrichedAt": "2026-01-01T00:00:00Z"}),
        None,
    )
    .await;
    let twin = ins(
        "show",
        "Heart Beat",
        None,
        None,
        json!({"enrichedAt": "2026-01-01T00:00:00Z", "tmdbId": 248064, "matchSource": "auto", "matchConfidence": 0.6, "tmdbDuplicateOf": owner}),
        Some(lib),
    )
    .await;
    file(twin, "hb/s01e01.mkv").await;
    // not the same name: left to the ordinary duplicate merge and its threshold
    let other_name = ins(
        "show",
        "Heartbeat",
        None,
        None,
        json!({"enrichedAt": "2026-01-01T00:00:00Z", "tmdbId": 248064}),
        None,
    )
    .await;
    // 2. unmatched, no year, and exactly one unmatched title of that name with a year
    let with_year = ins(
        "show",
        "Sshhh",
        Some(2023),
        None,
        json!({"enrichedAt": "2026-01-01T00:00:00Z", "tmdbMatched": false}),
        None,
    )
    .await;
    let no_year = ins(
        "show",
        "Sshhh",
        None,
        None,
        json!({"enrichedAt": "2026-01-01T00:00:00Z", "tmdbMatched": false}),
        None,
    )
    .await;
    file(no_year, "sshhh/e1.mkv").await;
    // two candidates with a year: ambiguous, left alone
    let _a = ins("show", "Pilot Light", Some(2001), None, json!({}), None).await;
    let _b = ins("show", "Pilot Light", Some(2002), None, json!({}), None).await;
    let ambiguous = ins("show", "Pilot Light", None, None, json!({}), None).await;
    // 3. a film and a one-episode show of the same name and year
    let film = ins(
        "movie",
        "A Deadly Affair",
        Some(2026),
        None,
        json!({}),
        Some(lib),
    )
    .await;
    file(film, "movies/A Deadly Affair 720p.mkv").await;
    let show = ins(
        "show",
        "A Deadly Affair",
        Some(2026),
        None,
        json!({}),
        Some(lib),
    )
    .await;
    let season: i64 = sqlx::query_scalar("INSERT INTO titles (kind, parent_id, library_id, name, sort_name, season_number) VALUES ('season', $1, $2, 'Season 1', 'season 1', 1) RETURNING id").bind(show).bind(lib).fetch_one(p).await.unwrap();
    let ep: i64 = sqlx::query_scalar("INSERT INTO titles (kind, parent_id, library_id, name, sort_name, episode_number) VALUES ('episode', $1, $2, '7GB - ESub', '7gb', 1) RETURNING id").bind(season).bind(lib).fetch_one(p).await.unwrap();
    file(ep, "movies/A Deadly Affair 1080p 7GB - ESub.mkv").await;
    // a real show with a film of its name stays: it is matched on TMDB
    let real_show = ins(
        "show",
        "Heartbeat Real",
        Some(2016),
        Some(777),
        json!({"tmdbMatched": true}),
        None,
    )
    .await;
    let real_film = ins("movie", "Heartbeat Real", Some(2016), None, json!({}), None).await;
    file(real_film, "r/film.mkv").await;

    let n = e.merge_leftover_duplicates(100).await.unwrap();
    assert_eq!(n, 3, "merged {n}");
    let exists = |id: i64| async move {
        sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM titles WHERE id = $1)")
            .bind(id)
            .fetch_one(p)
            .await
            .unwrap()
    };
    let owner_of = |path: &'static str| async move {
        sqlx::query_scalar::<_, i64>("SELECT title_id FROM files WHERE path = $1")
            .bind(path)
            .fetch_one(p)
            .await
            .unwrap()
    };
    assert!(!exists(twin).await && exists(owner).await);
    assert_eq!(owner_of("hb/s01e01.mkv").await, owner);
    let lib_of: Option<i64> = sqlx::query_scalar("SELECT library_id FROM titles WHERE id = $1")
        .bind(owner)
        .fetch_one(p)
        .await
        .unwrap();
    assert_eq!(
        lib_of,
        Some(lib),
        "the kept show takes the library of the one merged in"
    );
    assert!(exists(other_name).await);
    assert!(!exists(no_year).await && exists(with_year).await);
    assert_eq!(owner_of("sshhh/e1.mkv").await, with_year);
    assert!(exists(ambiguous).await);
    assert!(!exists(show).await && !exists(season).await && !exists(ep).await);
    assert_eq!(
        owner_of("movies/A Deadly Affair 1080p 7GB - ESub.mkv").await,
        film
    );
    assert!(exists(film).await);
    assert!(exists(real_show).await && exists(real_film).await);
    assert_eq!(
        e.merge_leftover_duplicates(100).await.unwrap(),
        0,
        "nothing left to do"
    );
    db.finish().await;
}

/// Titles whose files are in no library are not queued for TMDB and not counted, when the server
/// has libraries at all; a server with none keeps matching everything.
#[tokio::test]
async fn titles_outside_every_library_are_not_looked_up() {
    let db = db!();
    let c = &db.cat;
    let art_dir = tempfile::tempdir().unwrap();
    let art = ArtStore::new(art_dir.path()).unwrap();
    let tmdb = TmdbClient::new(
        "key",
        Some("http://127.0.0.1:9/3"),
        Some("http://127.0.0.1:9/t/p"),
    )
    .unwrap();
    let e = Enricher::new(c.pool().clone(), tmdb, art);
    let p = c.pool();
    let loose: i64 = sqlx::query_scalar("INSERT INTO titles (kind, name, sort_name) VALUES ('movie', 'Loose', 'loose') RETURNING id").fetch_one(p).await.unwrap();
    assert_eq!(
        e.pending(10, &[]).await.unwrap(),
        vec![loose],
        "no libraries: everything counts"
    );
    let lib: i64 = sqlx::query_scalar(
        "INSERT INTO libraries (name, kind, rules) VALUES ('Movies', 'movies', '{}') RETURNING id",
    )
    .fetch_one(p)
    .await
    .unwrap();
    let filed: i64 = sqlx::query_scalar("INSERT INTO titles (kind, name, sort_name, library_id) VALUES ('movie', 'Filed', 'filed', $1) RETURNING id").bind(lib).fetch_one(p).await.unwrap();
    assert_eq!(e.pending(10, &[]).await.unwrap(), vec![filed]);
    assert_eq!(e.counts().await.unwrap(), (0, 1));
    db.finish().await;
}
