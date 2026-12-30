//! Link previews against a real Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a note when
//! unset or unreachable): a shared link's page carries the preview tags, its card is a real
//! picture, and a title that must not be shown (hidden, adult, unrated, missing, switched off)
//! gets the plain card, byte for byte.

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
    fn is_ready(&self, _source: &str, _path: &str) -> bool {
        false
    }
}

struct T {
    app: Router,
    state: ApiState,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    poster_key: String,
    _dirs: Vec<tempfile::TempDir>,
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, 90])
    });
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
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
            "tachyon_linkpreview_{}_{}",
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
        let web_dir = tempfile::tempdir().unwrap();
        std::fs::write(
            web_dir.path().join("index.html"),
            "<!doctype html><html><head><title>Tachyon</title></head><body><div id=\"root\"></div></body></html>",
        )
        .unwrap();
        let art = ArtStore::new(art_dir.path()).unwrap();
        let poster_key = art.put(&png(300, 450)).await.unwrap();
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks),
        )
        .with_art(art);
        let app = Router::new().nest("/api/v1", router(state.clone())).merge(
            tachyon_api::linkpreview::pages(state.clone(), web_dir.path().to_path_buf()),
        );
        let t = Self {
            app,
            state,
            cat,
            admin,
            name,
            poster_key,
            _dirs: vec![art_dir, web_dir],
        };
        // someone to host parties
        let req = Request::builder()
            .method("POST")
            .uri("/api/v1/auth/setup")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"username": "joe", "password": "correct horse"}).to_string(),
            ))
            .unwrap();
        assert!(t
            .app
            .clone()
            .oneshot(req)
            .await
            .unwrap()
            .status()
            .is_success());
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

    /// A GET from `ip` (each test uses its own, so the per-address limit is not shared).
    async fn get(&self, path: &str, ip: &str) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        self.get_with(path, ip, &[]).await
    }

    async fn get_with(
        &self,
        path: &str,
        ip: &str,
        extra: &[(&str, &str)],
    ) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        let mut req = Request::builder()
            .uri(path)
            .header("host", "tv.example.com")
            .header("x-forwarded-proto", "https")
            .header("x-forwarded-for", ip);
        for (k, v) in extra {
            req = req.header(*k, *v);
        }
        let res = self
            .app
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let (status, headers) = (res.status(), res.headers().clone());
        (
            status,
            headers,
            res.into_body().collect().await.unwrap().to_bytes().to_vec(),
        )
    }

    async fn page(&self, path: &str, ip: &str) -> String {
        let (st, h, b) = self.get(path, ip).await;
        assert_eq!(st, StatusCode::OK, "{path}");
        assert!(h[axum::http::header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .starts_with("text/html"));
        String::from_utf8(b).unwrap()
    }

    async fn title(&self, lib: LibraryId, name: &str, tmdb: i64, meta: Value) -> TitleId {
        let id = self
            .cat
            .upsert_movie(&NewTitle {
                library_id: Some(lib),
                year: Some(2015),
                tmdb_id: Some(tmdb),
                overview: Some("A man is stranded.".into()),
                ..NewTitle::new(name)
            })
            .await
            .unwrap();
        sqlx::query("UPDATE titles SET metadata = metadata || $2::jsonb WHERE id = $1")
            .bind(id.0)
            .bind(meta)
            .execute(self.cat.pool())
            .await
            .unwrap();
        id
    }

    fn poster(&self) -> String {
        format!("/api/v1/art/{}", self.poster_key)
    }
}

fn open_meta(t: &T) -> Value {
    json!({"rating": 7.74, "genres": ["Drama", "Adventure"], "contentRating": "PG-13", "poster": t.poster(), "backdrop": t.poster(), "runtimeMs": 8_640_000})
}

fn is_card(bytes: &[u8]) -> bool {
    image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
        .map(|i| (i.width(), i.height()) == (1200, 630))
        .unwrap_or(false)
}

#[tokio::test]
async fn a_shared_film_gets_tags_and_a_card() {
    let Some(t) = T::new().await else { return };
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let id = t
        .title(lib, "The \"Martian\" <b>& Co", 286217, open_meta(&t))
        .await;
    // credits: a director, three cast, in order
    for (i, (name, role, job)) in [
        ("Ridley Scott", "director", Some("Director")),
        ("Matt Damon", "cast", None),
        ("Jessica Chastain", "cast", None),
        ("Kristen Wiig", "cast", None),
        ("Sean Bean", "cast", None),
        ("A Writer", "writer", Some("Writer")),
    ]
    .into_iter()
    .enumerate()
    {
        let p: i64 =
            sqlx::query_scalar("INSERT INTO people (tmdb_id, name) VALUES ($1, $2) RETURNING id")
                .bind(100 + i as i64)
                .bind(name)
                .fetch_one(t.cat.pool())
                .await
                .unwrap();
        sqlx::query("INSERT INTO credits (title_id, person_id, role, job, position) VALUES ($1, $2, $3, $4, $5)")
            .bind(id.0).bind(p).bind(role).bind(job).bind(i as i32)
            .execute(t.cat.pool()).await.unwrap();
    }
    // the queries, with rows to find
    let said = tachyon_api::linkpreview::preview_for_test(&t.state, id.0)
        .await
        .expect("a preview");
    assert_eq!(said["label"], "Movie");
    assert_eq!(said["facts"], json!(["2015", "2h 24m", "PG-13"]));
    assert_eq!(said["rating"].as_f64().unwrap(), 7.7_f32 as f64);
    assert_eq!(said["genres"], json!(["Drama", "Adventure"]));
    assert_eq!(said["directedBy"], "Ridley Scott");
    assert_eq!(
        said["starring"],
        "Matt Damon, Jessica Chastain, Kristen Wiig"
    );
    assert_eq!(said["synopsis"], "A man is stranded.");
    assert_eq!(said["posterKey"], t.poster_key);

    let html = t
        .page(&format!("/title/{}?from=share", id.0), "10.1.0.1")
        .await;
    assert!(
        html.contains("<title>The &quot;Martian&quot; &lt;b&gt;&amp; Co (2015)</title>"),
        "{html}"
    );
    assert!(
        html.contains("og:title\" content=\"The &quot;Martian&quot; &lt;b&gt;&amp; Co (2015)\"")
    );
    assert!(!html.contains("<b>"), "escaped");
    assert!(html.contains("og:type\" content=\"video.movie\""));
    assert!(html.contains("twitter:card\" content=\"summary_large_image\""));
    assert!(html.contains(&format!(
        "og:url\" content=\"https://tv.example.com/title/{}\"",
        id.0
    )));
    let image = html
        .split("og:image\" content=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_owned();
    assert!(
        image.starts_with(&format!(
            "https://tv.example.com/api/v1/share/title/{}/card.jpg?v=",
            id.0
        )),
        "{image}"
    );
    assert!(html.contains("<div id=\"root\">"), "still the web app");

    // the card itself: public (no sign-in), a 1200x630 JPEG, not the plain one
    let path = image.strip_prefix("https://tv.example.com").unwrap();
    let (st, h, bytes) = t.get(path, "10.1.0.1").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(h[axum::http::header::CONTENT_TYPE], "image/jpeg");
    assert!(is_card(&bytes));
    let (_, _, plain) = t.get("/api/v1/share/card.jpg", "10.1.0.1").await;
    assert!(is_card(&plain));
    assert_ne!(bytes, plain);
    // asked again with its tag: not modified
    let etag = h[axum::http::header::ETAG].to_str().unwrap().to_owned();
    let (st, _, body) = t
        .get_with(path, "10.1.0.1", &[("if-none-match", &etag)])
        .await;
    assert_eq!(st, StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
    t.finish().await;
}

#[tokio::test]
async fn what_must_stay_private_gets_the_plain_card() {
    let Some(t) = T::new().await else { return };
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let open = t.title(lib, "Open Film", 1, open_meta(&t)).await;
    let hidden = t.title(lib, "Hidden Film", 2, open_meta(&t)).await;
    sqlx::query("UPDATE titles SET lang_hidden = true WHERE id = $1")
        .bind(hidden.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    let adult = t
        .title(
            lib,
            "Adult Film",
            3,
            json!({"contentRating": "R18+", "poster": t.poster()}),
        )
        .await;
    let unrated = t
        .title(lib, "Unrated Film", 4, json!({"poster": t.poster()}))
        .await;
    let (_, _, plain) = t.get("/api/v1/share/card.jpg", "10.2.0.1").await;

    let mut n = 0;
    for (what, id) in [
        ("hidden", hidden.0.to_string()),
        ("adult", adult.0.to_string()),
        ("unrated", unrated.0.to_string()),
        ("missing", "987654".into()),
        ("not a number", "abc".into()),
    ] {
        n += 1;
        let ip = format!("10.2.1.{n}");
        let (st, _, bytes) = t
            .get(&format!("/api/v1/share/title/{id}/card.jpg"), &ip)
            .await;
        assert_eq!(st, StatusCode::OK, "{what}");
        assert_eq!(bytes, plain, "{what}: the plain card");
        let html = t.page(&format!("/title/{id}"), &ip).await;
        assert!(
            html.contains("og:title\" content=\"Tachyon\""),
            "{what}: {html}"
        );
        assert!(
            html.contains("https://tv.example.com/api/v1/share/card.jpg"),
            "{what}"
        );
        for secret in ["Hidden Film", "Adult Film", "Unrated Film"] {
            assert!(!html.contains(secret), "{what} leaked {secret}");
        }
    }

    // a season or an episode speaks for its show
    let show = t
        .cat
        .upsert_show(&NewTitle {
            library_id: Some(lib),
            year: Some(2020),
            tmdb_id: Some(50),
            ..NewTitle::new("Open Show")
        })
        .await
        .unwrap();
    sqlx::query("UPDATE titles SET metadata = metadata || $2::jsonb WHERE id = $1")
        .bind(show.0)
        .bind(json!({"contentRating": "TV-MA", "poster": t.poster(), "rating": 8.1}))
        .execute(t.cat.pool())
        .await
        .unwrap();
    let s1 = t
        .cat
        .upsert_season(show, 1, &NewTitle::new("Season 1"))
        .await
        .unwrap();
    let s2 = t
        .cat
        .upsert_season(show, 2, &NewTitle::new("Season 2"))
        .await
        .unwrap();
    let ep = t
        .cat
        .upsert_episode(s1, 1, &NewTitle::new("Pilot"))
        .await
        .unwrap();
    t.cat
        .upsert_episode(s1, 2, &NewTitle::new("Second"))
        .await
        .unwrap();
    t.cat
        .upsert_episode(s2, 1, &NewTitle::new("Third"))
        .await
        .unwrap();
    for id in [show, s1, ep] {
        let said = tachyon_api::linkpreview::preview_for_test(&t.state, id.0)
            .await
            .expect("the show's preview");
        assert_eq!(said["label"], "Show");
        assert_eq!(
            said["facts"],
            json!(["2020", "2 seasons", "3 episodes", "TV-MA"])
        );
        assert_eq!(said["title"], "Open Show (2020)");
    }

    // an episode of a hidden show stays hidden
    sqlx::query("UPDATE titles SET lang_hidden = true WHERE id = $1")
        .bind(show.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    assert!(tachyon_api::linkpreview::preview_for_test(&t.state, ep.0)
        .await
        .is_none());

    // switched off: even an open film gets the plain card
    assert!(tachyon_api::linkpreview::preview_for_test(&t.state, open.0)
        .await
        .is_some());
    sqlx::query("INSERT INTO settings (key, value) VALUES ('link_previews', 'false'::jsonb)")
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (_, _, bytes) = t
        .get(
            &format!("/api/v1/share/title/{}/card.jpg", open.0),
            "10.2.2.1",
        )
        .await;
    assert_eq!(bytes, plain);
    let html = t.page(&format!("/title/{}", open.0), "10.2.2.1").await;
    assert!(!html.contains("Open Film") && html.contains("<div id=\"root\">"));
    t.finish().await;
}

#[tokio::test]
async fn a_film_without_a_poster_still_gets_a_card() {
    let Some(t) = T::new().await else { return };
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    // no poster at all, and one hosted elsewhere
    let a = t
        .title(
            lib,
            "No Poster",
            10,
            json!({"contentRating": "PG", "genres": ["Drama"]}),
        )
        .await;
    let b = t
        .title(
            lib,
            "Far Poster",
            11,
            json!({"contentRating": "PG", "poster": "https://image.example/p.jpg"}),
        )
        .await;
    let (_, _, plain) = t.get("/api/v1/share/card.jpg", "10.3.0.1").await;
    for id in [a, b] {
        let (st, _, bytes) = t
            .get(
                &format!("/api/v1/share/title/{}/card.jpg", id.0),
                "10.3.0.1",
            )
            .await;
        assert_eq!(st, StatusCode::OK);
        assert!(is_card(&bytes));
        assert_ne!(bytes, plain, "it is the film's own card");
    }
    t.finish().await;
}

#[tokio::test]
async fn a_watch_party_link_names_its_title() {
    let Some(t) = T::new().await else { return };
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let id = t.title(lib, "Party Film", 20, open_meta(&t)).await;
    let adult = t
        .title(lib, "Adult Party", 21, json!({"contentRating": "R18+"}))
        .await;
    let host: i64 = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    for (code, title) in [("ABC23X", id.0), ("ZZZ999", adult.0)] {
        sqlx::query("INSERT INTO watch_parties (code, host_user, title_id) VALUES ($1, $2, $3)")
            .bind(code)
            .bind(host)
            .bind(title)
            .execute(t.cat.pool())
            .await
            .unwrap();
    }
    let html = t.page("/party/abc23x", "10.4.0.1").await;
    assert!(
        html.contains("og:title\" content=\"Watch Party Film together on Tachyon\""),
        "{html}"
    );
    assert!(html.contains("https://tv.example.com/api/v1/share/party/ABC23X/card.jpg?v="));
    let (_, _, plain) = t.get("/api/v1/share/card.jpg", "10.4.0.1").await;
    let (st, _, card) = t
        .get("/api/v1/share/party/ABC23X/card.jpg", "10.4.0.1")
        .await;
    assert_eq!(st, StatusCode::OK);
    assert!(is_card(&card));
    assert_ne!(card, plain);
    // a party of a private title, or one that does not exist: the plain card
    for code in ["ZZZ999", "QQQQQQ", "x"] {
        let (_, _, bytes) = t
            .get(&format!("/api/v1/share/party/{code}/card.jpg"), "10.4.0.2")
            .await;
        assert_eq!(bytes, plain, "{code}");
        let html = t.page(&format!("/party/{code}"), "10.4.0.2").await;
        assert!(
            html.contains("og:title\" content=\"Tachyon\"") && !html.contains("Adult Party"),
            "{code}"
        );
    }
    t.finish().await;
}

#[tokio::test]
async fn too_many_asks_get_the_web_app_without_tags() {
    let Some(t) = T::new().await else { return };
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let id = t.title(lib, "Busy Film", 30, open_meta(&t)).await;
    let mut cards = 0;
    for _ in 0..100 {
        let (st, h, _) = t
            .get(
                &format!("/api/v1/share/title/{}/card.jpg", id.0),
                "10.5.0.1",
            )
            .await;
        match st {
            StatusCode::OK | StatusCode::NOT_MODIFIED => cards += 1,
            StatusCode::TOO_MANY_REQUESTS => assert_eq!(h["retry-after"], "60"),
            s => panic!("{s}"),
        }
    }
    assert_eq!(cards, 90);
    // the page still opens, as the plain web app
    let html = t.page(&format!("/title/{}", id.0), "10.5.0.1").await;
    assert!(!html.contains("og:title") && html.contains("<div id=\"root\">"));
    // another address is not held up
    assert!(t
        .page(&format!("/title/{}", id.0), "10.5.0.2")
        .await
        .contains("og:title"));
    t.finish().await;
}
