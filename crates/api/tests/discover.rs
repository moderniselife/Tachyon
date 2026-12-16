//! Taste onboarding, ratings and Discover on the v1 routes, against a real
//! Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a note when unset or unreachable).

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
            "tachyon_discover_{}_{}",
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

async fn movie(t: &T, lib: LibraryId, name: &str, year: i32, tmdb: i64, meta: Value) -> TitleId {
    let c = &t.cat;
    let id = c
        .upsert_movie(&NewTitle {
            library_id: Some(lib),
            year: Some(year),
            tmdb_id: Some(tmdb),
            ..NewTitle::new(name)
        })
        .await
        .unwrap();
    let src = c
        .upsert_source("s", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let f = c
        .upsert_file(src, &format!("m/{name}.mkv"), 1000, None, None, &json!({}))
        .await
        .unwrap();
    c.attach_file_to_title(f, id).await.unwrap();
    sqlx::query("UPDATE titles SET metadata = metadata || $2::jsonb WHERE id = $1")
        .bind(id.0)
        .bind(meta)
        .execute(c.pool())
        .await
        .unwrap();
    id
}

fn meta(genres: &[&str], similar: &[i64], rating: f64) -> Value {
    json!({"poster": "/api/v1/art/p", "backdrop": "/api/v1/art/b", "genres": genres, "similar": similar, "recommendations": [], "rating": rating, "runtimeMs": 6_000_000})
}

#[tokio::test]
async fn onboarding_picks_shape_discover_and_ratings_stick() {
    let Some(t) = T::new().await else { return };
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let arrival = movie(
        &t,
        lib,
        "Arrival",
        2016,
        1,
        meta(&["Science Fiction", "Drama"], &[2, 3, 4, 5, 6], 7.9),
    )
    .await;
    let mut similar = vec![];
    for (i, name) in ["Interstellar", "Contact", "Annihilation", "Gravity", "Moon"]
        .iter()
        .enumerate()
    {
        similar.push(
            movie(
                &t,
                lib,
                name,
                2010 + i as i32,
                2 + i as i64,
                meta(&["Science Fiction"], &[1], 7.5),
            )
            .await,
        );
    }
    let comedy = movie(&t, lib, "Barbie", 2023, 20, meta(&["Comedy"], &[], 7.0)).await;
    let horror = movie(
        &t,
        lib,
        "Get Out",
        2017,
        21,
        meta(&["Horror", "Mystery"], &[], 8.5),
    )
    .await;

    // A new profile is asked once.
    let (s, v) = t.call("GET", "/taste", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["needsOnboarding"], true);
    let (_, g) = t.call("GET", "/taste/genres", None).await;
    let scifi = g
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["id"] == "scifi")
        .expect("sci-fi is offered");
    assert_eq!(scifi["art"], "/api/v1/art/b");
    assert!(
        !g.as_array().unwrap().iter().any(|x| x["id"] == "western"),
        "only genres the library has"
    );
    let (_, c) = t.call("GET", "/taste/titles?kind=movie", None).await;
    assert_eq!(c["items"].as_array().unwrap().len(), 8);
    let (_, c) = t.call("GET", "/taste/titles?kind=show", None).await;
    assert!(c["items"].as_array().unwrap().is_empty());

    // Before any picks, Home has no recommendation rows (nothing to go on).
    let (_, h) = t.call("GET", "/home", None).await;
    assert!(
        !h["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == "top-picks"),
        "{h}"
    );
    // Before any picks, Discover is a shuffle.
    let (s, d) = t.call("GET", "/discover", None).await;
    assert_eq!(s, StatusCode::OK, "{d}");
    assert_eq!(d["personalised"], false);
    assert_eq!(d["pick"]["reason"], "Picked at random from your library");

    let (s, v) = t
        .call("PUT", "/taste", Some(json!({"genres": {"love": ["scifi", "nonsense"], "avoid": ["horror"]}, "titles": [arrival.0.to_string()], "done": true})))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["needsOnboarding"], false);
    assert_eq!(v["genres"]["love"], json!(["scifi"]));
    assert_eq!(v["titles"][0]["id"], arrival.0.to_string());

    let (_, d) = t.call("GET", "/discover", None).await;
    assert_eq!(d["personalised"], true, "{d}");
    let everything: Vec<String> = d["rows"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|r| {
            r["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| i["id"].as_str().unwrap().to_string())
        })
        .chain(std::iter::once(
            d["pick"]["id"].as_str().unwrap().to_string(),
        ))
        .collect();
    assert!(
        !everything.contains(&arrival.0.to_string()),
        "never suggest what they told us they love"
    );
    let because = d["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["title"] == "Because you loved Arrival")
        .expect("a row for the pick");
    let pick = d["pick"]["id"].as_str().unwrap().to_string();
    assert!(
        similar.iter().any(|s| s.0.to_string() == pick),
        "the pick is one of Arrival's neighbours: {d}"
    );
    assert_eq!(d["pick"]["reason"], "Because you loved Arrival");
    assert!(because["items"].as_array().unwrap().len() >= 4);
    assert_eq!(d["genres"][0]["id"], "scifi", "loved genres first");
    // Not for me sinks: never the pick, never in the first row (the ranking itself is unit-tested).
    let horror_id = horror.0.to_string();
    assert_ne!(d["pick"]["id"], horror_id.as_str());
    assert!(!d["rows"][0]["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["id"] == horror_id.as_str()));

    // Home recommends too: the day's pick is the billboard, then Top picks and Because you liked.
    let (s, _) = t
        .call(
            "PUT",
            &format!("/titles/{}/watchlist", horror.0),
            Some(json!({})),
        )
        .await;
    assert!(s.is_success());
    let (s, h) = t.call("GET", "/home", None).await;
    assert_eq!(s, StatusCode::OK, "{h}");
    assert_eq!(h["hero"]["id"], d["pick"]["id"], "{h}");
    assert_eq!(h["hero"]["label"], "Because you loved Arrival");
    let ids: Vec<&str> = h["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&"top-picks"), "{ids:?}");
    // the watchlist comes right after Top picks
    let at = |id: &str| ids.iter().position(|i| *i == id).unwrap();
    assert_eq!(at("watchlist"), at("top-picks") + 1, "{ids:?}");
    assert!(
        ids.iter().any(|i| i.starts_with("for-you:because:")),
        "{ids:?}"
    );
    let top = h["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "top-picks")
        .unwrap();
    assert!(
        top["title"].as_str().unwrap().starts_with("Top picks for "),
        "{top}"
    );
    // A hearted title stays where it can be found again until it's watched (it may be among the
    // Top picks), but the billboard is something new.
    assert_ne!(h["hero"]["id"], arrival.0.to_string().as_str(), "{h}");

    // Something else.
    let (_, d2) = t.call("GET", "/discover?pick=1", None).await;
    assert_ne!(d2["pick"]["id"], d["pick"]["id"]);
    // A genre chip.
    let (_, dc) = t.call("GET", "/discover?genre=comedy", None).await;
    assert_eq!(dc["pick"]["id"], comedy.0.to_string());

    // Not interested: gone from Discover.
    let (s, _) = t
        .call(
            "POST",
            &format!("/titles/{}/not-interested", similar[0].0),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    for p in 0..3 {
        let (_, d) = t.call("GET", &format!("/discover?pick={p}"), None).await;
        assert!(
            !d.to_string()
                .contains(&format!("\"id\":\"{}\"", similar[0].0)),
            "dismissed stays gone"
        );
    }

    // The heart on a title page is a loved title in the taste profile too; a low rating sinks
    // a title's neighbours.
    let (s, _) = t
        .call("PUT", &format!("/titles/{}/favorite", comedy.0), None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, v) = t.call("GET", "/taste", None).await;
    assert_eq!(v["titles"].as_array().unwrap().len(), 2);
    let (s, _) = t
        .call(
            "PUT",
            &format!("/titles/{}/rating", arrival.0),
            Some(json!({"rating": 2})),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, d) = t.call("GET", "/discover", None).await;
    assert!(
        !d["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["title"] == "Because you loved Arrival"),
        "a 1/5 cancels the heart: {d}"
    );

    // Opening a title page is recorded (at most once an hour).
    for _ in 0..2 {
        t.call("POST", &format!("/titles/{}/warm", similar[1].0), None)
            .await;
    }
    let views: i64 = sqlx::query_scalar("SELECT count(*) FROM title_events WHERE kind = 'view'")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(views, 1);

    // Skipping also stops the question.
    let (_, v) = t.call("PUT", "/taste", Some(json!({"skip": true}))).await;
    assert_eq!(v["needsOnboarding"], false);
    assert_eq!(v["skipped"], true);
    t.finish().await;
}
