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
        Self::on(None).await
    }

    /// A server whose idea of today is `today` (for seasonal titles), not the wall clock.
    async fn on(today: Option<chrono::NaiveDate>) -> Option<Self> {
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
        let mut state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks),
        );
        state.today = today;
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

#[tokio::test]
async fn categories_list_page_and_home_rows() {
    let Some(t) = T::new().await else { return };
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    for i in 0..8 {
        let mut m = meta(&["Comedy"], &[], 7.0 + i as f64 * 0.1);
        m["runtimeMs"] = json!(5_040_000);
        m["keywords"] = if i < 5 {
            json!(["hilarious", "small town"])
        } else {
            json!(["hilarious"])
        };
        if i < 4 {
            m["originCountry"] = json!(["GB"]);
        }
        movie(&t, lib, &format!("Funny {i}"), 2000 + i, 100 + i as i64, m).await;
    }
    for i in 0..4 {
        let mut m = meta(&["Thriller"], &[], 7.5);
        m["runtimeMs"] = json!(7_800_000);
        m["keywords"] = json!(["suspenseful", "heist"]);
        movie(&t, lib, &format!("Tense {i}"), 1985 + i, 200 + i as i64, m).await;
    }

    // the sheet: what this profile can see, by group, empty ones left out
    let (s, v) = t.call("GET", "/categories", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let count = |v: &Value, id: &str| -> Option<i64> {
        v["groups"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["items"].as_array().unwrap().iter())
            .find(|c| c["id"] == id)
            .and_then(|c| c["count"].as_i64())
    };
    assert_eq!(count(&v, "comedies"), Some(8), "{v}");
    assert_eq!(count(&v, "thrillers"), Some(4));
    assert_eq!(count(&v, "under-90"), Some(8));
    assert_eq!(count(&v, "over-2-hours"), Some(4));
    assert_eq!(count(&v, "britain"), Some(4));
    assert_eq!(count(&v, "80s"), Some(4));
    assert!(count(&v, "feel-good").unwrap() >= 8);
    assert_eq!(count(&v, "horror"), None, "nothing to show");
    let groups: Vec<&str> = v["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["name"].as_str().unwrap())
        .collect();
    assert_eq!(groups[0], "Genres", "{groups:?}");
    let (_, shows) = t.call("GET", "/categories?kind=shows", None).await;
    assert_eq!(shows["groups"], json!([]), "no shows here");

    // a category's page: what's here, best first, and the chips that narrow it
    let (s, p) = t.call("GET", "/categories/under-90", None).await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(p["name"], "Movies under 90 minutes");
    assert_eq!(p["libraryCount"], 8);
    assert_eq!(p["only"], "movies");
    assert_eq!(p["items"].as_array().unwrap().len(), 8);
    let narrow: Vec<&str> = p["narrow"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id"].as_str().unwrap())
        .collect();
    assert!(
        narrow.contains(&"small-towns") && narrow.contains(&"british"),
        "{narrow:?}"
    );
    let (_, b) = t
        .call("GET", "/categories/under-90?with=british", None)
        .await;
    assert_eq!(b["libraryCount"], 4);
    let (_, page2) = t
        .call("GET", "/categories/under-90?limit=5&cursor=5", None)
        .await;
    assert_eq!(page2["items"].as_array().unwrap().len(), 3);
    assert_eq!(page2["nextCursor"], Value::Null);
    let (s, _) = t.call("GET", "/categories/no-such-thing", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Home: category rows with a line saying why, and labels on their cards
    let (s, h) = t.call("GET", "/home", None).await;
    assert_eq!(s, StatusCode::OK, "{h}");
    let row = h["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "category:under-90")
        .unwrap_or_else(|| panic!("{h}"));
    assert_eq!(row["title"], "Movies under 90 minutes");
    let about = &h["about"]["category:under-90"];
    assert_eq!(about["subtitle"], "Short enough for a weeknight", "{about}");
    assert_eq!(about["category"], "under-90");
    let first = row["items"][0]["id"].as_str().unwrap();
    assert_eq!(about["tags"][first], "84 min", "{about}");
    t.finish().await;
}

/// Hiding categories (Settings): a profile's hide list takes its titles out of Home, the
/// libraries (with paging), search and the sheet, and the library and search can be narrowed by
/// category (all of several). Runs with rows: comedies, anime and a title that is both.
#[tokio::test]
async fn hidden_categories_leave_every_list_and_categories_narrow_them() {
    let Some(t) = T::new().await else { return };
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let mut anime = vec![];
    for i in 0..3 {
        let mut m = meta(&["Animation"], &[], 7.5);
        m["originCountry"] = json!(["JP"]);
        anime.push(
            movie(
                &t,
                lib,
                &format!("Cartoon {i}"),
                2010 + i,
                300 + i as i64,
                m,
            )
            .await,
        );
    }
    // a funny anime is in both
    let mut m = meta(&["Animation", "Comedy"], &[], 7.5);
    m["originCountry"] = json!(["JP"]);
    movie(&t, lib, "Cartoon Funny", 2015, 310, m).await;
    for i in 0..4 {
        let mut m = meta(&["Comedy"], &[], 7.0);
        if i < 3 {
            m["originCountry"] = json!(["GB"]);
        }
        movie(
            &t,
            lib,
            &format!("Cartoon Fan {i}"),
            2000 + i,
            100 + i as i64,
            m,
        )
        .await;
    }
    // Vampire films: keywords make a finer category than "Horror"
    for i in 0..2 {
        let mut m = meta(&["Horror"], &[], 6.5);
        m["keywords"] = json!(["zombie", "slasher"]);
        movie(&t, lib, &format!("Undead {i}"), 1990 + i, 400 + i as i64, m).await;
    }
    let count = |v: &Value| v["items"].as_array().unwrap().len();
    let lib_path = |q: &str| format!("/libraries/{}/titles{q}", lib.0);

    // everything shows, and what can be hidden is offered
    let (s, all) = t.call("GET", &lib_path(""), None).await;
    assert_eq!(s, StatusCode::OK, "{all}");
    assert_eq!(count(&all), 10);
    let (s, h) = t.call("GET", "/categories/hidden", None).await;
    assert_eq!(s, StatusCode::OK, "{h}");
    let offered: Vec<&str> = h["categories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert!(
        offered.contains(&"anime") && offered.contains(&"zombies"),
        "{offered:?}"
    );
    assert!(!offered.contains(&"under-90"), "a length is not a taste");
    assert!(h["categories"]
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c["hidden"] == false));

    // the pills on a library: finer categories from keywords, with counts
    let (_, sheet) = t.call("GET", "/categories?kind=movies", None).await;
    let n = |id: &str| -> Option<i64> {
        sheet["groups"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["items"].as_array().unwrap().iter())
            .find(|c| c["id"] == id)
            .and_then(|c| c["count"].as_i64())
    };
    assert_eq!(n("zombies"), Some(2), "{sheet}");
    assert_eq!(n("slashers"), Some(2));
    assert_eq!(n("rom-coms"), None, "nothing to show");
    assert_eq!(n("anime"), Some(4));
    assert_eq!(n("animation"), None, "all the animation here is Japanese");

    // narrowing a library by category: one, several (all of them), and paged
    let (_, v) = t.call("GET", &lib_path("?categories=anime"), None).await;
    assert_eq!(count(&v), 4, "{v}");
    let (_, v) = t
        .call("GET", &lib_path("?categories=anime,comedies"), None)
        .await;
    assert_eq!(count(&v), 1, "both: the funny anime only {v}");
    let (_, v) = t
        .call("GET", &lib_path("?categories=comedies,britain"), None)
        .await;
    assert_eq!(count(&v), 3);
    let (_, v) = t
        .call("GET", &lib_path("?categories=zombies&limit=1"), None)
        .await;
    assert_eq!(count(&v), 1);
    assert_eq!(v["nextCursor"], "1");
    let (s, _) = t.call("GET", &lib_path("?categories=nope"), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // match=any: either one (the funny anime counted once); match=all is the default
    let (_, v) = t.call("GET", &lib_path("?categories=anime"), None).await;
    let n_anime = count(&v);
    let (_, v) = t.call("GET", &lib_path("?categories=comedies"), None).await;
    let comedies = count(&v);
    let (_, v) = t
        .call(
            "GET",
            &lib_path("?categories=anime,comedies&match=any"),
            None,
        )
        .await;
    assert_eq!(count(&v), n_anime + comedies - 1, "any: {v}");
    // the new orders keep the category narrowing (and the count) intact
    for sort in ["rating", "watched"] {
        let (s, v) = t
            .call(
                "GET",
                &lib_path(&format!("?categories=anime,comedies&match=any&sort={sort}")),
                None,
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{sort}: {v}");
        assert_eq!(count(&v), n_anime + comedies - 1, "{sort}: {v}");
    }
    let (_, v) = t
        .call(
            "GET",
            &lib_path("?categories=anime,comedies&match=all"),
            None,
        )
        .await;
    assert_eq!(count(&v), 1, "all: {v}");
    let (s, _) = t
        .call("GET", &lib_path("?categories=anime&match=some"), None)
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // search narrowed the same way
    let (_, v) = t.call("GET", "/search?q=Cartoon", None).await;
    assert_eq!(count(&v), 8, "{v}");
    let (_, v) = t
        .call("GET", "/search?q=Cartoon&categories=anime", None)
        .await;
    assert_eq!(count(&v), 4, "{v}");
    let (_, v) = t
        .call("GET", "/search?q=Cartoon&categories=anime,comedies", None)
        .await;
    assert_eq!(count(&v), 1);
    let (_, v) = t
        .call(
            "GET",
            "/search?q=Cartoon&categories=anime,comedies&match=any",
            None,
        )
        .await;
    assert_eq!(count(&v), 8, "{v}");

    // hide Anime: gone from the library (the count pages correctly), search, Home and the sheet
    let (s, v) = t
        .call("PUT", "/categories/hidden", Some(json!({"ids": ["anime"]})))
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["categories"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["id"] == "anime" && c["hidden"] == true));
    let (_, v) = t.call("GET", &lib_path(""), None).await;
    assert_eq!(count(&v), 6, "{v}");
    let (_, v) = t.call("GET", &lib_path("?limit=4"), None).await;
    assert_eq!((count(&v), v["nextCursor"].as_str()), (4, Some("4")));
    let (_, v) = t.call("GET", &lib_path("?limit=4&cursor=4"), None).await;
    assert_eq!((count(&v), v["nextCursor"].clone()), (2, Value::Null));
    let (_, v) = t.call("GET", "/search?q=Cartoon", None).await;
    assert_eq!(count(&v), 4, "{v}");
    let items = v["items"].to_string();
    assert!(!items.contains("Cartoon Funny") && !items.contains("Cartoon 0"));
    // what was hidden comes back apart, for the collapsed "Hidden by you" section at the bottom
    let names = |v: &Value, key: &str| -> Vec<String> {
        let mut n: Vec<String> = v[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["title"].as_str().unwrap().to_string())
            .collect();
        n.sort();
        n
    };
    assert_eq!(
        names(&v, "hidden"),
        ["Cartoon 0", "Cartoon 1", "Cartoon 2", "Cartoon Funny"],
        "{v}"
    );
    assert!(names(&v, "items")
        .iter()
        .all(|n| n.starts_with("Cartoon Fan")));
    // a search that finds nothing hidden has an empty section; narrowing by category still splits
    let (_, v) = t.call("GET", "/search?q=Undead", None).await;
    assert_eq!(
        (count(&v), v["hidden"].as_array().unwrap().len()),
        (2, 0),
        "{v}"
    );
    let (_, v) = t
        .call("GET", "/search?q=Cartoon&categories=anime", None)
        .await;
    assert_eq!(
        (count(&v), v["hidden"].as_array().unwrap().len()),
        (0, 4),
        "{v}"
    );
    let (_, home) = t.call("GET", "/home", None).await;
    let text = home.to_string();
    assert!(text.contains("Cartoon Fan"), "{text}");
    assert!(
        !text.contains("Cartoon Funny") && !text.contains("\"Cartoon 0\""),
        "{text}"
    );
    let (_, sheet) = t.call("GET", "/categories", None).await;
    assert!(!sheet.to_string().contains("\"anime\""), "{sheet}");
    let (_, p) = t.call("GET", "/categories/anime", None).await;
    assert_eq!(p["libraryCount"], 0);
    // a title asked for by name still opens
    let (s, _) = t
        .call("GET", &format!("/titles/{}", anime[0].0), None)
        .await;
    assert_eq!(s, StatusCode::OK);

    // it is this profile's: another profile on the account hides something else
    let other: i64 = sqlx::query_scalar(
        "INSERT INTO profiles (user_id, name) SELECT user_id, 'Other' FROM profiles LIMIT 1 RETURNING id",
    )
    .fetch_one(t.cat.pool())
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO profile_hidden_categories (profile_id, category_id) VALUES ($1, 'comedies')",
    )
    .bind(other)
    .execute(t.cat.pool())
    .await
    .unwrap();
    let (_, v) = t.call("GET", &lib_path(""), None).await;
    assert_eq!(count(&v), 6, "the other profile's list doesn't touch ours");
    let (_, h) = t.call("GET", "/categories/hidden", None).await;
    let hidden: Vec<&str> = h["categories"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["hidden"] == true)
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(hidden, ["anime"]);

    // only taste categories can be hidden; the list is replaced, and empty brings everything back
    let (s, _) = t
        .call(
            "PUT",
            "/categories/hidden",
            Some(json!({"ids": ["under-90"]})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = t
        .call("PUT", "/categories/hidden", Some(json!({"ids": ["nope"]})))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, v) = t
        .call(
            "PUT",
            "/categories/hidden",
            Some(json!({"ids": ["zombies", "horror"]})),
        )
        .await;
    assert_eq!(
        v["categories"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["hidden"] == true)
            .count(),
        2
    );
    let (_, v) = t.call("GET", &lib_path(""), None).await;
    assert_eq!(count(&v), 8, "anime is back, the undead are gone {v}");
    let (_, v) = t
        .call("PUT", "/categories/hidden", Some(json!({"ids": []})))
        .await;
    assert!(v["categories"]
        .as_array()
        .unwrap()
        .iter()
        .all(|c| c["hidden"] == false));
    let (_, v) = t.call("GET", &lib_path(""), None).await;
    assert_eq!(count(&v), 10);
    t.finish().await;
}

#[tokio::test]
async fn new_hot_for_you_coming_and_arrived() {
    let Some(t) = T::new().await else { return };
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let film = movie(
        &t,
        lib,
        "Fresh Film",
        2026,
        300,
        meta(&["Comedy"], &[], 7.2),
    )
    .await;
    // a show this profile watches, with an episode out tomorrow
    let shows = t
        .cat
        .upsert_library("Shows", LibraryKind::Shows, &json!({}))
        .await
        .unwrap();
    let show = t
        .cat
        .upsert_show(&NewTitle {
            library_id: Some(shows),
            tmdb_id: Some(400),
            ..NewTitle::new("Mob Show")
        })
        .await
        .unwrap();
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
    let src = t
        .cat
        .upsert_source("s", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let f = t
        .cat
        .upsert_file(src, "s/mob.mkv", 1000, None, None, &json!({}))
        .await
        .unwrap();
    t.cat.attach_file_to_title(f, ep).await.unwrap();
    let tomorrow = (chrono::Utc::now() + chrono::Duration::days(1))
        .format("%Y-%m-%d")
        .to_string();
    let mut m = meta(&["Crime", "Drama"], &[], 8.0);
    m["nextAirDate"] = json!(tomorrow);
    m["keywords"] = json!(["gangster"]);
    m["originCountry"] = json!(["GB"]);
    sqlx::query("UPDATE titles SET metadata = metadata || $2::jsonb WHERE id = $1")
        .bind(show.0)
        .bind(m)
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (s, v) = t
        .call(
            "POST",
            &format!("/titles/{}/watched", ep.0),
            Some(json!({})),
        )
        .await;
    assert!(s.is_success(), "{v}");

    let (s, v) = t.call("GET", "/new-hot", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let chips: Vec<&str> = v["chips"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(&chips[..4], &["all", "shows", "movies", "crime"]);
    let coming = v["coming"].as_array().unwrap();
    assert_eq!(coming.len(), 1, "{v}");
    assert_eq!(coming[0]["title"], "Mob Show");
    assert_eq!(coming[0]["date"], tomorrow.as_str());
    assert_eq!(coming[0]["reason"], "You watched season 1");
    // one thing this week: For you says so and looks a month ahead
    assert_eq!(v["comingTitle"], "Coming up for you", "{v}");
    assert_eq!(coming[0]["action"], "remind");
    assert_eq!(
        coming[0]["tags"],
        "Gritty \u{00B7} Drama \u{00B7} Crime \u{00B7} British"
    );
    let arrived: Vec<&str> = v["arrived"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["card"]["id"].as_str().unwrap())
        .collect();
    assert!(arrived.contains(&film.0.to_string().as_str()), "{v}");
    assert_eq!(v["arrived"][0]["tag"], "New");
    assert!(v.get("top").is_none(), "charts are off");

    // a chip filters everything
    let (_, films) = t.call("GET", "/new-hot?chip=movies", None).await;
    assert_eq!(films["coming"], json!([]));
    assert_eq!(films["chip"], "movies");
    let (_, crime) = t.call("GET", "/new-hot?chip=crime", None).await;
    assert_eq!(crime["coming"].as_array().unwrap().len(), 1);
    assert!(crime["arrived"]
        .as_array()
        .unwrap()
        .iter()
        .all(|a| a["card"]["id"] != film.0.to_string().as_str()));
    t.finish().await;
}

/// The category tree, with rows: thrillers that share keywords, drilled two levels down. Every node is a library
/// filter and a page, a parent holds all that is under it, hiding a parent hides what is under it, and search finds
/// names at every level.
#[tokio::test]
async fn categories_drill_down_filter_hide_and_search_at_every_level() {
    let Some(t) = T::new().await else { return };
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    // 12 thrillers: all "heist"; 7 of them "bank robbery"; 5 of those "vault". 3 comedies with "heist" too.
    for i in 0..12 {
        let mut m = meta(&["Thriller"], &[], 7.5);
        let mut kw = vec!["heist"];
        if i < 7 {
            kw.push("bank robbery");
        }
        if i < 5 {
            kw.push("vault");
        }
        m["keywords"] = json!(kw);
        movie(&t, lib, &format!("Job {i}"), 1990 + i, 500 + i as i64, m).await;
    }
    for i in 0..3 {
        let mut m = meta(&["Comedy"], &[], 7.0);
        m["keywords"] = json!(["heist"]);
        movie(&t, lib, &format!("Caper {i}"), 2005 + i, 600 + i as i64, m).await;
    }
    let lib_path = |q: &str| format!("/libraries/{}/titles{q}", lib.0);
    let n = |v: &Value| v["items"].as_array().unwrap().len();
    let node = |v: &Value, id: &str| -> Option<Value> {
        v["items"]
            .as_array()?
            .iter()
            .find(|c| c["id"] == id)
            .cloned()
    };

    // the groups: Topics lists the keywords, Decades the decades
    let (s, v) = t.call("GET", "/categories/tree", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let group = |id: &str| {
        v["groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["id"] == id)
            .cloned()
    };
    let topics = group("topics").expect("topics group");
    let heist = topics["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "kw-heist")
        .unwrap();
    assert_eq!(heist["count"], 15, "{topics}");
    assert!(group("decades").is_some());
    // the Home sheet carries the same groups
    let (_, sheet) = t.call("GET", "/categories", None).await;
    assert!(sheet["groups"]
        .as_array()
        .unwrap()
        .iter()
        .any(|g| g["id"] == "topics"));

    // level two: what the thrillers share (heist is in all of them, so it doesn't narrow anything)
    let (s, l1) = t
        .call("GET", "/categories/tree?parent=thrillers", None)
        .await;
    assert_eq!(s, StatusCode::OK, "{l1}");
    assert_eq!(l1["parent"]["name"], "Thrillers");
    let bank = node(&l1, "thrillers.kw-bank-robbery").expect("bank robbery");
    assert_eq!(
        (bank["count"].as_i64(), bank["hasChildren"].as_bool()),
        (Some(7), Some(false))
    );
    assert!(node(&l1, "thrillers.kw-heist").is_none(), "{l1}");
    // level three, and the breadcrumb
    let (_, l2) = t
        .call(
            "GET",
            "/categories/tree?parent=thrillers.kw-bank-robbery",
            None,
        )
        .await;
    assert_eq!(
        node(&l2, "thrillers.kw-bank-robbery.kw-vault").unwrap()["count"],
        5,
        "{l2}"
    );
    assert_eq!(l2["parent"]["path"][0]["name"], "Thrillers");
    let (s, _) = t
        .call("GET", "/categories/tree?parent=thrillers.kw-nope", None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // a group lists everything in it
    let (_, g) = t.call("GET", "/categories/tree?parent=topics", None).await;
    assert!(
        node(&g, "kw-vault").is_some() && node(&g, "kw-bank-robbery").is_some(),
        "{g}"
    );

    // every node narrows a library and a search, a parent holds what is under it
    for (id, want) in [
        ("thrillers", 12),
        ("thrillers.kw-bank-robbery", 7),
        ("thrillers.kw-bank-robbery.kw-vault", 5),
        ("kw-heist", 15),
        ("kw-vault", 5),
        ("comedies.kw-heist", 3),
    ] {
        let (s, v) = t
            .call("GET", &lib_path(&format!("?categories={id}")), None)
            .await;
        assert_eq!(s, StatusCode::OK, "{id}: {v}");
        assert_eq!(n(&v), want, "{id}");
    }
    let (_, v) = t
        .call(
            "GET",
            &lib_path("?categories=thrillers.kw-bank-robbery,kw-vault"),
            None,
        )
        .await;
    assert_eq!(n(&v), 5, "all of several");
    let (s, _) = t
        .call("GET", &lib_path("?categories=thrillers.kw-nope"), None)
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, v) = t
        .call(
            "GET",
            "/search?q=Job&categories=thrillers.kw-bank-robbery.kw-vault",
            None,
        )
        .await;
    assert_eq!(n(&v), 5, "{v}");
    let (s, p) = t
        .call("GET", "/categories/thrillers.kw-bank-robbery", None)
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(p["libraryCount"], 7);
    assert_eq!(p["description"], "Thrillers > Bank robbery");

    // search across levels
    let (_, f) = t.call("GET", "/categories/tree?q=vault", None).await;
    assert!(node(&f, "kw-vault").is_some(), "{f}");
    let deep = node(&f, "thrillers.kw-vault").expect("under Thrillers too");
    assert_eq!(deep["path"][0], "Thrillers");

    // hide a node three levels down: its titles go from every list, the ones above it stay
    let (s, h) = t
        .call(
            "PUT",
            "/categories/hidden",
            Some(json!({"ids": ["thrillers.kw-bank-robbery"]})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{h}");
    let row = h["categories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "thrillers.kw-bank-robbery")
        .expect("listed so it can be brought back");
    assert_eq!(row["name"], "Thrillers > Bank robbery");
    assert_eq!(row["hidden"], true);
    let (_, v) = t.call("GET", &lib_path(""), None).await;
    assert_eq!(n(&v), 8, "15 less the 7 bank robberies {v}");
    let (_, v) = t.call("GET", &lib_path("?categories=kw-vault"), None).await;
    assert_eq!(n(&v), 0, "the vault titles are bank robberies too");
    let (_, below) = t
        .call(
            "GET",
            "/categories/tree?parent=thrillers.kw-bank-robbery",
            None,
        )
        .await;
    assert_eq!(below["parent"]["hidden"], true, "{below}");
    assert!(
        node(&below, "thrillers.kw-bank-robbery.kw-vault").is_none(),
        "nothing visible is left under a hidden category: {below}"
    );
    // hiding a parent hides everything under it; an old hidden id still works
    let (_, h) = t
        .call(
            "PUT",
            "/categories/hidden",
            Some(json!({"ids": ["thrillers", "kw-heist"]})),
        )
        .await;
    assert_eq!(
        h["categories"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["hidden"] == true)
            .count(),
        2
    );
    let (_, v) = t.call("GET", &lib_path(""), None).await;
    assert_eq!(n(&v), 0, "every title here has the heist keyword {v}");
    let (s, _) = t
        .call(
            "PUT",
            "/categories/hidden",
            Some(json!({"ids": ["thrillers.kw-nope"]})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    t.call("PUT", "/categories/hidden", Some(json!({"ids": []})))
        .await;
    let (_, v) = t.call("GET", &lib_path(""), None).await;
    assert_eq!(n(&v), 15);
    t.finish().await;
}

#[tokio::test]
async fn tuning_asks_about_new_titles_and_saves_answers() {
    let Some(t) = T::new().await else { return };
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let mut ids = vec![];
    for (i, name) in ["Alien", "Alien: Romulus", "Heat", "Up", "Jaws", "Coco"]
        .iter()
        .enumerate()
    {
        let mut m = meta(&["Drama"], &[], 7.0);
        m["videos"] = json!([{"key": "abc123", "name": "Trailer", "type": "Trailer"}]);
        ids.push(movie(&t, lib, name, 2000, i as i64 + 1, m).await.0);
    }
    // one is already watched
    sqlx::query(
        "INSERT INTO watch_state (profile_id, title_id, played, last_played)
         SELECT id, $1, true, now() FROM profiles",
    )
    .bind(ids[2])
    .execute(t.cat.pool())
    .await
    .unwrap();

    let names = |v: &Value| -> Vec<String> {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["title"].as_str().unwrap().to_owned())
            .collect()
    };
    let (s, v) = t.call("GET", "/taste/next?count=10", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let first = names(&v);
    assert_eq!(first.len(), 5, "{first:?}");
    assert!(!first.iter().any(|n| n == "Heat"), "watched: {first:?}");
    assert!(
        first
            .windows(2)
            .all(|w| !(w[0].starts_with("Alien") && w[1].starts_with("Alien"))),
        "{first:?}"
    );
    assert_eq!(v["items"][0]["trailerKey"], "abc123");
    assert_eq!(v["items"][0]["runtimeMin"], 100);
    assert_eq!(v["items"][0]["rating"], 7.0);

    for (title, rating) in [(0, "love"), (3, "dislike"), (4, "unseen"), (5, "skip")] {
        let body = json!({"titleId": ids[title].to_string(), "rating": rating});
        let (s, v) = t.call("POST", "/taste/rate", Some(body)).await;
        assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    }
    let (_, v) = t.call("GET", "/taste/next", None).await;
    assert_eq!(names(&v), vec!["Alien: Romulus"]);
    let (_, taste) = t.call("GET", "/taste", None).await;
    assert_eq!(taste["titles"][0]["title"], "Alien");
    let rating: i16 = sqlx::query_scalar("SELECT rating FROM user_ratings WHERE title_id = $1")
        .bind(ids[3])
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(rating, 2);
    let watched: i64 = sqlx::query_scalar("SELECT count(*) FROM watch_state WHERE title_id = $1")
        .bind(ids[4])
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(watched, 0, "haven't seen it doesn't count as watched");
    let (s, _) = t
        .call(
            "POST",
            "/taste/rate",
            Some(json!({"titleId": ids[1].to_string(), "rating": "meh"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // the prompt: not on the first day, then once, then not for two weeks
    let (_, p) = t.call("GET", "/taste/prompt", None).await;
    assert_eq!(p["show"], false, "new profile");
    sqlx::query("UPDATE profiles SET created_at = now() - interval '3 days'")
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (_, p) = t.call("GET", "/taste/prompt", None).await;
    assert_eq!(p["show"], true, "{p}");
    let (s, _) = t
        .call("POST", "/taste/prompt", Some(json!({"action": "shown"})))
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, p) = t.call("GET", "/taste/prompt", None).await;
    assert_eq!(p["show"], false);
    sqlx::query("UPDATE taste_profiles SET tune_prompt_at = now() - interval '50 days'")
        .execute(t.cat.pool())
        .await
        .unwrap();
    t.call("POST", "/taste/prompt", Some(json!({"action": "never"})))
        .await;
    let (_, p) = t.call("GET", "/taste/prompt", None).await;
    assert_eq!(p["show"], false, "don't ask again");
    t.finish().await;
}

/// Seasonal titles fade once their season is over: a profile that watched Christmas films gets
/// Christmas on the billboard and in Top picks before 26 December, none from the day after, and
/// Search still finds them. `today` is injected, not the clock. Runs with rows: 4 watched and 4
/// unwatched Christmas films (keywords `christmas` / `holiday`) among 12 ordinary ones.
#[tokio::test]
async fn christmas_fades_after_christmas_but_stays_in_search() {
    use chrono::NaiveDate;
    for (today, in_season) in [
        (NaiveDate::from_ymd_opt(2026, 12, 20).unwrap(), true),
        (NaiveDate::from_ymd_opt(2026, 12, 27).unwrap(), false),
    ] {
        let Some(t) = T::on(Some(today)).await else {
            return;
        };
        let lib = t
            .cat
            .upsert_library("Movies", LibraryKind::Movies, &json!({}))
            .await
            .unwrap();
        let mut watched = vec![];
        let mut xmas = vec![];
        // unwatched ones are TMDB ids 50..54; watched ones recommend them
        for i in 0..4 {
            let mut m = meta(&["Comedy", "Family"], &[50, 51, 52, 53], 7.5);
            m["keywords"] = json!(["christmas", "family"]);
            watched.push(
                movie(
                    &t,
                    lib,
                    &format!("Christmas Watched {i}"),
                    2000 + i,
                    40 + i as i64,
                    m,
                )
                .await,
            );
        }
        for i in 0..4 {
            let mut m = meta(&["Comedy"], &[40, 41], 8.0);
            m["keywords"] = json!(if i % 2 == 0 {
                ["holiday", "snow"]
            } else {
                ["christmas", "snow"]
            });
            xmas.push(
                movie(
                    &t,
                    lib,
                    &format!("Christmas Cheer {i}"),
                    2010 + i,
                    50 + i as i64,
                    m,
                )
                .await
                .0,
            );
        }
        for i in 0..12 {
            let mut m = meta(&["Drama"], &[], 7.0);
            m["keywords"] = json!(["courtroom"]);
            movie(
                &t,
                lib,
                &format!("Plain Drama {i}"),
                2012 + i,
                100 + i as i64,
                m,
            )
            .await;
        }
        for w in &watched {
            sqlx::query(
                "INSERT INTO watch_state (profile_id, title_id, played, last_played)
                 SELECT id, $1, true, now() FROM profiles",
            )
            .bind(w.0)
            .execute(t.cat.pool())
            .await
            .unwrap();
        }
        let (s, h) = t.call("GET", "/home", None).await;
        assert_eq!(s, StatusCode::OK, "{h}");
        let xmas: Vec<String> = xmas.iter().map(|i| i.to_string()).collect();
        let mut shown: Vec<String> = vec![];
        if let Some(id) = h["hero"]["id"].as_str() {
            shown.push(id.to_owned());
        }
        for r in h["rows"].as_array().unwrap() {
            let id = r["id"].as_str().unwrap_or("");
            if id == "top-picks" || id.starts_with("because") {
                for c in r["items"].as_array().unwrap() {
                    shown.push(c["id"].as_str().unwrap().to_owned());
                }
            }
        }
        let christmassy = shown.iter().filter(|id| xmas.contains(id)).count();
        if in_season {
            assert!(christmassy > 0, "before Christmas they show: {h}");
        } else {
            assert_eq!(christmassy, 0, "from 26 December they don't: {shown:?}");
            assert!(!shown.is_empty(), "Home still recommends other things: {h}");
        }
        // Search finds them either way
        let (s, found) = t.call("GET", "/search?q=christmas", None).await;
        assert_eq!(s, StatusCode::OK, "{found}");
        let hits = found["items"].as_array().unwrap().len();
        assert!(hits >= 8, "search still finds Christmas films: {found}");
        t.finish().await;
    }
}

/// A film with its running time (minutes) and age rating.
#[allow(clippy::too_many_arguments)]
async fn film(
    t: &T,
    lib: LibraryId,
    name: &str,
    tmdb: i64,
    genres: &[&str],
    minutes: i64,
    rated: &str,
    rating: f64,
    similar: &[i64],
) -> TitleId {
    let mut m = meta(genres, similar, rating);
    m["runtimeMs"] = json!(minutes * 60_000);
    m["contentRating"] = json!(rated);
    movie(t, lib, name, 2015, tmdb, m).await
}

/// A show with one season and one playable episode, `episodes` long in the metadata.
async fn series(
    t: &T,
    lib: LibraryId,
    name: &str,
    tmdb: i64,
    minutes: i64,
    episodes: i64,
    status: &str,
) -> TitleId {
    let show = t
        .cat
        .upsert_show(&NewTitle {
            library_id: Some(lib),
            tmdb_id: Some(tmdb),
            ..NewTitle::new(name)
        })
        .await
        .unwrap();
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
    let src = t
        .cat
        .upsert_source("s", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let f = t
        .cat
        .upsert_file(src, &format!("s/{name}.mkv"), 1000, None, None, &json!({}))
        .await
        .unwrap();
    t.cat.attach_file_to_title(f, ep).await.unwrap();
    let mut m = meta(&["Drama"], &[], 7.4);
    m["runtimeMs"] = json!(minutes * 60_000);
    m["tmdbEpisodes"] = json!(episodes);
    m["status"] = json!(status);
    m["contentRating"] = json!("TV-14");
    sqlx::query("UPDATE titles SET metadata = metadata || $2::jsonb WHERE id = $1")
        .bind(show.0)
        .bind(m)
        .execute(t.cat.pool())
        .await
        .unwrap();
    show
}

#[tokio::test]
async fn what_to_watch_narrows_by_the_answers_and_has_its_shelves() {
    let Some(t) = T::new().await else { return };
    let lib = t
        .cat
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let shows = t
        .cat
        .upsert_library("Shows", LibraryKind::Shows, &json!({}))
        .await
        .unwrap();
    let pup = film(
        &t,
        lib,
        "Cozy Pup",
        1,
        &["Family", "Animation", "Comedy"],
        80,
        "G",
        7.0,
        &[],
    )
    .await;
    film(&t, lib, "Laugh Riot", 2, &["Comedy"], 85, "PG-13", 7.0, &[]).await;
    film(
        &t,
        lib,
        "Laugh Again",
        3,
        &["Comedy"],
        100,
        "PG-13",
        6.8,
        &[],
    )
    .await;
    film(
        &t,
        lib,
        "Laugh Once More",
        4,
        &["Comedy"],
        110,
        "R",
        6.5,
        &[],
    )
    .await;
    let tense = film(&t, lib, "Tense One", 5, &["Thriller"], 100, "R", 7.0, &[6]).await;
    film(&t, lib, "Dark Night", 6, &["Horror"], 95, "R", 6.6, &[]).await;
    film(
        &t,
        lib,
        "Date Film",
        7,
        &["Romance"],
        105,
        "PG-13",
        7.1,
        &[],
    )
    .await;
    film(&t, lib, "Long Epic", 8, &["Action"], 170, "PG-13", 7.2, &[]).await;
    // never watched by anyone, well reviewed
    for (i, n) in ["Gem One", "Gem Two", "Gem Three"].iter().enumerate() {
        film(
            &t,
            lib,
            n,
            20 + i as i64,
            &["Drama"],
            100,
            "PG-13",
            8.4,
            &[],
        )
        .await;
    }
    // begun and left a month ago
    let mut half = vec![];
    for (i, n) in ["Half One", "Half Two", "Half Three"].iter().enumerate() {
        half.push(
            film(
                &t,
                lib,
                n,
                30 + i as i64,
                &["Drama"],
                100,
                "PG-13",
                7.0,
                &[],
            )
            .await,
        );
    }
    // finished comedies, one of them hearted
    let mut seen = vec![];
    for (i, n) in ["Seen One", "Seen Two", "Seen Three"].iter().enumerate() {
        seen.push(
            film(
                &t,
                lib,
                n,
                40 + i as i64,
                &["Comedy"],
                95,
                "PG-13",
                7.0,
                &[],
            )
            .await,
        );
    }
    let short = series(&t, shows, "Short Series", 50, 25, 8, "Ended").await;
    let long = series(&t, shows, "Long Series", 51, 45, 60, "Ended").await;
    series(&t, shows, "Quick Series", 52, 30, 6, "Ended").await;
    series(&t, shows, "Going Series", 53, 45, 10, "Returning Series").await;
    for id in &half {
        sqlx::query(
            "INSERT INTO watch_state (profile_id, title_id, position_ms, played, last_played)
             SELECT id, $1, 2400000, false, now() - interval '30 days' FROM profiles",
        )
        .bind(id.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    }
    for id in &seen {
        sqlx::query(
            "INSERT INTO watch_state (profile_id, title_id, played, last_played)
             SELECT id, $1, true, now() - interval '200 days' FROM profiles",
        )
        .bind(id.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    }
    sqlx::query("INSERT INTO user_favorites (profile_id, title_id) SELECT id, $1 FROM profiles")
        .bind(seen[0].0)
        .execute(t.cat.pool())
        .await
        .unwrap();

    let titles = |v: &Value| -> Vec<String> {
        v["picks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["title"].as_str().unwrap().to_string())
            .collect()
    };

    // no answers: unwatched titles only, with a reason each, and the three shelves
    let (s, v) = t.call("GET", "/what-to-watch", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let all = titles(&v);
    assert!(all.len() >= 8, "{all:?}");
    for gone in ["Half One", "Seen One", "Seen Two"] {
        assert!(
            !all.contains(&gone.to_string()),
            "{gone} was watched: {all:?}"
        );
    }
    assert!(v["picks"][0]["reason"].as_str().unwrap().len() > 5, "{v}");
    let shelf = |v: &Value, id: &str| -> Vec<String> {
        v["shelves"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .map(|r| {
                r["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|i| i["title"].as_str().unwrap().to_string())
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut started = shelf(&v, "started");
    started.sort();
    assert_eq!(started, vec!["Half One", "Half Three", "Half Two"], "{v}");
    let mut again = shelf(&v, "rewatch");
    again.sort();
    assert_eq!(again, vec!["Seen One", "Seen Three", "Seen Two"], "{v}");
    let rewatch = v["shelves"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "rewatch")
        .unwrap();
    let loved = rewatch["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["title"] == "Seen One")
        .unwrap();
    assert_eq!(loved["reason"], "You loved this");
    let gems = shelf(&v, "gems");
    for g in ["Gem One", "Gem Two", "Gem Three"] {
        assert!(gems.contains(&g.to_string()), "{gems:?}");
    }
    assert!(
        !gems.contains(&"Half One".to_string()),
        "watched titles aren't hidden gems"
    );

    // films that make you laugh, under two hours: comedies only, nothing watched
    let (s, v) = t
        .call(
            "GET",
            "/what-to-watch?kind=movie&mood=laugh&time=evening",
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let got = titles(&v);
    assert_eq!(got.len(), 4, "{got:?}");
    assert!(
        got.iter()
            .all(|n| n.starts_with("Laugh") || n == "Cozy Pup"),
        "{got:?}"
    );
    assert_eq!(v["loosened"], json!([]));
    assert!(
        v["picks"][0]["detail"].as_str().unwrap().contains("min"),
        "{v}"
    );
    assert!(
        v["picks"][0]["reason"].as_str().unwrap().contains("laugh"),
        "{v}"
    );

    // a show to finish this weekend, and a long one
    let (_, v) = t
        .call("GET", "/what-to-watch?kind=show&time=weekend", None)
        .await;
    let mut weekend = titles(&v);
    weekend.sort();
    assert_eq!(weekend, ["Quick Series", "Short Series"], "{v}");
    assert_eq!(v["loosened"], json!([]));
    let short_pick = v["picks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["title"] == "Short Series")
        .unwrap();
    assert_eq!(short_pick["detail"], "8 episodes \u{00B7} 3 h");
    let (_, v) = t
        .call("GET", "/what-to-watch?kind=show&time=long", None)
        .await;
    let mut longer = titles(&v);
    longer.sort();
    assert_eq!(longer, ["Going Series", "Long Series"], "{v}");
    let _ = (short, long);

    // with the family, only what's rated for children
    let (_, v) = t
        .call("GET", "/what-to-watch?kind=movie&audience=family", None)
        .await;
    assert_eq!(titles(&v), ["Cozy Pup"], "{v}");
    assert_eq!(v["picks"][0]["id"], pup.0.to_string());

    // an answer nothing fits is loosened, and the app is told
    let (_, v) = t
        .call(
            "GET",
            "/what-to-watch?kind=movie&mood=laugh&time=weekend",
            None,
        )
        .await;
    assert_eq!(v["loosened"], json!(["time"]), "{v}");
    assert!(titles(&v).iter().any(|n| n == "Laugh Riot"), "{v}");
    let (_, v) = t
        .call(
            "GET",
            "/what-to-watch?kind=movie&mood=scary&time=quick",
            None,
        )
        .await;
    assert_eq!(v["loosened"], json!(["time", "mood"]), "{v}");
    assert!(!titles(&v).is_empty());

    // "Not this" removes a title, "More like this" lifts what is close to it, with the reason
    let (_, v) = t
        .call("GET", "/what-to-watch?kind=movie&mood=laugh", None)
        .await;
    let first = v["picks"][0]["id"].as_str().unwrap().to_string();
    let (_, v) = t
        .call(
            "GET",
            &format!("/what-to-watch?kind=movie&mood=laugh&exclude={first}"),
            None,
        )
        .await;
    assert!(
        !v["picks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == first.as_str()),
        "{v}"
    );
    let (_, v) = t
        .call(
            "GET",
            &format!("/what-to-watch?kind=movie&like={}", tense.0),
            None,
        )
        .await;
    let dark = v["picks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["title"] == "Dark Night")
        .expect("what's close to Tense One is offered");
    assert!(
        dark["reason"]
            .as_str()
            .unwrap()
            .starts_with("Like Tense One, which you liked"),
        "{dark}"
    );
    assert!(
        !titles(&v).contains(&"Tense One".to_string()),
        "the liked title isn't offered back"
    );

    // answers it doesn't know are refused in plain words
    let (s, v) = t.call("GET", "/what-to-watch?mood=spooky", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    t.finish().await;
}
