//! People, credits, TMDB collections, keywords, trailers and more-like-this on the v1 routes, against a real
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
            "tachyon_people_{}_{}",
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

async fn person(t: &T, tmdb: i64, name: &str, extra: Value) -> i64 {
    let id: i64 = sqlx::query_scalar("INSERT INTO people (tmdb_id, name, photo) VALUES ($1, $2, 'https://img.example/p.jpg') RETURNING id").bind(tmdb).bind(name).fetch_one(t.cat.pool()).await.unwrap();
    if let Some(f) = extra.get("filmography") {
        sqlx::query("UPDATE people SET filmography = $2, biography = 'Bio.', birthday = '1964-09-02', detail_at = now() WHERE id = $1").bind(id).bind(f).execute(t.cat.pool()).await.unwrap();
    }
    id
}

async fn credit(
    t: &T,
    title: TitleId,
    person: i64,
    role: &str,
    character: Option<&str>,
    job: Option<&str>,
    pos: i32,
) {
    sqlx::query("INSERT INTO credits (title_id, person_id, role, character, job, position) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(title.0)
        .bind(person)
        .bind(role)
        .bind(character)
        .bind(job)
        .bind(pos)
        .execute(t.cat.pool())
        .await
        .unwrap();
}

struct Seed {
    matrix: TitleId,
    reloaded: TitleId,
    keanu: i64,
    lana: i64,
    collection: i64,
}

async fn seed(t: &T) -> Seed {
    let c = &t.cat;
    let lib = c
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let matrix = movie(
        t,
        lib,
        "The Matrix",
        1999,
        603,
        json!({"keywords": ["cyberpunk", "dystopia"], "videos": [{"key": "vKQi3bBA1y8", "name": "Official Trailer", "type": "Trailer"}],
               "recommendations": [9999, 604], "similar": [604], "collection": {"id": 2344, "name": "The Matrix Collection"},
               "ratings": {"imdb": 8.7, "imdbVotes": 2100000, "rottenTomatoes": 83, "metacritic": 73},
               "certifications": {"AU": "MA15+", "US": "R"}, "clearlogo": "/api/v1/art/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "originalTitle": "The Matrix",
               "cast": [{"name": "Old Format", "character": "X"}]}),
    )
    .await;
    let reloaded = movie(t, lib, "The Matrix Reloaded", 2003, 604, json!({"keywords": ["cyberpunk"], "collection": {"id": 2344, "name": "The Matrix Collection"}})).await;
    let film = |tmdb: i64,
                kind: &str,
                title: &str,
                year: i32,
                dept: &str,
                character: Option<&str>,
                job: Option<&str>| {
        json!({"tmdbId": tmdb, "kind": kind, "title": title, "year": year, "poster": null, "department": dept, "character": character, "job": job})
    };
    let keanu = person(
        t,
        6384,
        "Keanu Reeves",
        json!({"filmography": [
            film(245891, "movie", "John Wick", 2014, "cast", Some("John Wick"), None),
            film(604, "movie", "The Matrix Reloaded", 2003, "cast", Some("Neo"), None),
            film(603, "movie", "The Matrix", 1999, "cast", Some("Neo"), None),
            film(1234, "movie", "Producer Credit", 1986, "crew", None, Some("Producer"))]}),
    )
    .await;
    let lana = person(t, 9340, "Lana Wachowski", json!({})).await;
    credit(
        t,
        matrix,
        keanu,
        "cast",
        Some("Thomas A. Anderson / Neo"),
        None,
        0,
    )
    .await;
    credit(t, matrix, lana, "director", None, Some("Director"), 0).await;
    credit(t, matrix, lana, "writer", None, Some("Writer"), 1).await;
    credit(t, reloaded, keanu, "cast", Some("Neo"), None, 0).await;
    let coll: i64 = sqlx::query_scalar("INSERT INTO collections (name, kind, rules) VALUES ('The Matrix Collection', 'tmdb', '{\"tmdbCollection\": \"The Matrix Collection\", \"tmdbCollectionId\": 2344, \"kind\": \"movie\", \"sort\": \"year-asc\"}') RETURNING id")
        .fetch_one(c.pool())
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO tmdb_collections (tmdb_id, name, parts, collection_id) VALUES (2344, 'The Matrix Collection',
         '[{\"tmdbId\": 603, \"title\": \"The Matrix\", \"year\": 1999, \"releaseDate\": \"1999-03-30\"},
           {\"tmdbId\": 604, \"title\": \"The Matrix Reloaded\", \"year\": 2003, \"releaseDate\": \"2003-05-15\"},
           {\"tmdbId\": 624860, \"title\": \"The Matrix Resurrections\", \"year\": 2021, \"releaseDate\": \"2021-12-16\"},
           {\"tmdbId\": 605, \"title\": \"The Matrix Revolutions\", \"year\": 2003, \"releaseDate\": \"2003-11-05\"}]', $1)",
    )
    .bind(coll)
    .execute(c.pool())
    .await
    .unwrap();
    Seed {
        matrix,
        reloaded,
        keanu,
        lana,
        collection: coll,
    }
}

#[tokio::test]
async fn title_detail_carries_people_trailers_keywords_ratings_and_more_like_this() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    let (st, d) = t
        .call("GET", &format!("/titles/{}", s.matrix.0), None)
        .await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(d["cast"][0]["name"], "Keanu Reeves");
    assert_eq!(d["cast"][0]["character"], "Thomas A. Anderson / Neo");
    assert_eq!(d["cast"][0]["personId"], s.keanu.to_string());
    assert_eq!(d["cast"][0]["photo"], "https://img.example/p.jpg");
    let crew: Vec<(&str, &str)> = d["crew"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["name"].as_str().unwrap(), c["job"].as_str().unwrap()))
        .collect();
    assert_eq!(
        crew,
        vec![("Lana Wachowski", "Director"), ("Lana Wachowski", "Writer")]
    );
    assert_eq!(d["keywords"], json!(["cyberpunk", "dystopia"]));
    assert_eq!(
        d["trailers"][0],
        json!({"key": "vKQi3bBA1y8", "name": "Official Trailer", "type": "Trailer"})
    );
    assert_eq!(
        d["ratings"],
        json!({"imdb": 8.7, "imdbVotes": 2100000, "rottenTomatoes": 83, "metacritic": 73})
    );
    assert_eq!(
        d["collection"],
        json!({"id": s.collection.to_string(), "name": "The Matrix Collection"})
    );
    assert_eq!(d["certifications"]["AU"], "MA15+");
    assert_eq!(
        d["logo"],
        "/api/v1/art/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
    );
    // Recommendations the library lacks (9999) are left out; the one it has is listed once.
    let more: Vec<&str> = d["moreLikeThis"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(more, vec![s.reloaded.0.to_string()]);

    // A title without any of it still answers, with empty lists.
    let (st, d2) = t
        .call("GET", &format!("/titles/{}", s.reloaded.0), None)
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(d2["cast"][0]["name"], "Keanu Reeves");
    assert!(d2.get("ratings").is_none());
    assert_eq!(d2["collection"]["name"], "The Matrix Collection");
    assert_eq!(d2["moreLikeThis"], json!([]));
    t.finish().await;
}

#[tokio::test]
async fn old_style_cast_in_metadata_is_the_fallback() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    sqlx::query("DELETE FROM credits WHERE title_id = $1")
        .bind(s.matrix.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (_, d) = t
        .call("GET", &format!("/titles/{}", s.matrix.0), None)
        .await;
    assert_eq!(d["cast"][0]["name"], "Old Format");
    assert_eq!(d["cast"][0]["personId"], Value::Null);
    t.finish().await;
}

#[tokio::test]
async fn person_page_splits_the_filmography_by_library() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    let (st, p) = t.call("GET", &format!("/people/{}", s.keanu), None).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["name"], "Keanu Reeves");
    assert_eq!(p["biography"], "Bio.");
    assert_eq!(p["birthday"], "1964-09-02");
    let lib: Vec<(&str, &str)> = p["filmography"]["inLibrary"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["title"].as_str().unwrap(),
                i["character"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        lib,
        vec![("The Matrix Reloaded", "Neo"), ("The Matrix", "Neo")]
    );
    assert_eq!(
        p["filmography"]["inLibrary"][0]["card"]["id"],
        s.reloaded.0.to_string()
    );
    assert_eq!(
        p["filmography"]["inLibrary"][0]["titleId"],
        s.reloaded.0.to_string()
    );
    let not: Vec<&str> = p["filmography"]["notInLibrary"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap())
        .collect();
    assert_eq!(not, vec!["John Wick", "Producer Credit"]);
    assert_eq!(p["filmography"]["notInLibrary"][0]["titleId"], Value::Null);

    // A person whose own page has not been fetched still lists the library titles they are credited on.
    let (_, l) = t.call("GET", &format!("/people/{}", s.lana), None).await;
    let lib: Vec<(&str, &str)> = l["filmography"]["inLibrary"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["title"].as_str().unwrap(),
                i["department"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(lib, vec![("The Matrix", "crew"), ("The Matrix", "crew")]);
    assert_eq!(l["biography"], Value::Null);

    assert_eq!(
        t.call("GET", "/people/999999", None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.call("GET", "/people/abc", None).await.0,
        StatusCode::NOT_FOUND
    );
    t.finish().await;
}

#[tokio::test]
async fn tmdb_collection_lists_the_films_the_library_lacks() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    let (st, c) = t
        .call("GET", &format!("/collections/{}", s.collection), None)
        .await;
    assert_eq!(st, StatusCode::OK, "{c}");
    assert_eq!(c["kind"], "tmdb");
    assert_eq!(c["count"], 2);
    let missing: Vec<&str> = c["missing"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        missing,
        vec!["The Matrix Revolutions", "The Matrix Resurrections"],
        "oldest first"
    );
    // The list view stays light.
    let (_, all) = t.call("GET", "/collections", None).await;
    assert!(all[0].get("missing").is_none());
    t.finish().await;
}

#[tokio::test]
async fn keyword_chips_search_by_keyword_and_hero_shows_the_logo() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    let (_, r) = t.call("GET", "/search?q=dystopia", None).await;
    let ids: Vec<&str> = r["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![s.matrix.0.to_string()]);
    let (_, r) = t.call("GET", "/search?q=cyberpunk", None).await;
    assert_eq!(r["items"].as_array().unwrap().len(), 2);

    // The billboard takes a title with a real poster and backdrop.
    sqlx::query("UPDATE titles SET metadata = metadata || '{\"clearlogo\": \"/api/v1/art/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\", \"poster\": \"/art/p\", \"backdrop\": \"/art/b\"}'").execute(t.cat.pool()).await.unwrap();
    let (st, h) = t.call("GET", "/home", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        h["hero"]["logo"],
        "/api/v1/art/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
    );
    t.finish().await;
}

#[tokio::test]
async fn every_movie_and_show_can_ask_for_a_trailer() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    // known from TMDB already
    let (st, d) = t
        .call("GET", &format!("/titles/{}/trailer", s.matrix.0), None)
        .await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(d["key"], "vKQi3bBA1y8");
    // nothing listed and nowhere to look (no TMDB, no YouTube here): a 404, remembered for a week
    let (st, _) = t
        .call("GET", &format!("/titles/{}/trailer", s.reloaded.0), None)
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let checked: Option<String> =
        sqlx::query_scalar("SELECT metadata->>'trailerCheckedAt' FROM titles WHERE id = $1")
            .bind(s.reloaded.0)
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert!(checked.is_some());
    let (st, _) = t.call("GET", "/titles/999999/trailer", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn watch_together_keeps_everyone_in_step() {
    let Some(mut t) = T::new().await else { return };
    let s = seed(&t).await;
    let joe = t.token.clone();
    let (st, p) = t
        .call(
            "POST",
            "/parties",
            Some(json!({"titleId": s.matrix.0.to_string(), "positionMs": 60_000, "playing": true})),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    let code = p["code"].as_str().unwrap().to_owned();
    assert_eq!(p["title"], "The Matrix");
    assert_eq!(p["host"], true);
    assert_eq!(p["members"].as_array().unwrap().len(), 1);
    let v1 = p["version"].as_i64().unwrap();

    // a friend on the same server joins by code (any case, any dash) with a beat
    let (st, _) = t
        .call(
            "POST",
            "/admin/users",
            Some(json!({"name": "sam", "password": "pw resu 2026"})),
        )
        .await;
    assert!(st.is_success());
    t.token.clear();
    let (_, l) = t
        .call(
            "POST",
            "/auth/login",
            Some(json!({"username": "sam", "password": "pw resu 2026"})),
        )
        .await;
    t.token = l["token"].as_str().unwrap().to_owned();
    let lower = format!("{}-{}", &code[..3], &code[3..]).to_lowercase();
    let (st, _) = t
        .call(
            "POST",
            &format!("/parties/{code}/control"),
            Some(json!({"playing": false, "positionMs": 1})),
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "only members steer the party");
    let (st, p) = t
        .call(
            "POST",
            &format!("/parties/{lower}/beat"),
            Some(json!({"positionMs": 0, "buffering": true})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["host"], false);
    assert_eq!(p["members"].as_array().unwrap().len(), 2);
    assert!(p["positionNowMs"].as_i64().unwrap() >= 60_000);
    // sam pauses at 75s
    let (st, p) = t
        .call(
            "POST",
            &format!("/parties/{code}/control"),
            Some(json!({"playing": false, "positionMs": 75_000})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["version"].as_i64().unwrap(), v1 + 1);

    // joe's next beat sees it
    t.token = joe.clone();
    let (_, p) = t
        .call(
            "POST",
            &format!("/parties/{code}/beat"),
            Some(json!({"positionMs": 76_000})),
        )
        .await;
    assert_eq!(p["playing"], false);
    assert_eq!(p["positionNowMs"], 75_000);
    assert_eq!(p["version"].as_i64().unwrap(), v1 + 1);
    assert_eq!(p["changedBy"], "sam");
    // moving the party on to another title
    let (st, p) = t
        .call(
            "POST",
            &format!("/parties/{code}/control"),
            Some(json!({"playing": true, "positionMs": 0, "titleId": s.reloaded.0.to_string()})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["titleId"], s.reloaded.0.to_string());

    // a wrong code, then everyone leaving ends the party
    let (st, _) = t.call("POST", "/parties/ZZZZZZ/beat", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = t
        .call("POST", &format!("/parties/{code}/leave"), None)
        .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    t.token = l["token"].as_str().unwrap().to_owned();
    let (st, _) = t
        .call("POST", &format!("/parties/{code}/leave"), None)
        .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, _) = t.call("GET", &format!("/parties/{code}"), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    t.finish().await;
}

#[tokio::test]
async fn watch_together_on_live_tv_moves_everyone_to_the_same_channel() {
    let Some(t) = T::new().await else { return };
    seed(&t).await;
    let pool = t.cat.pool().clone();
    let tuner: i64 = sqlx::query_scalar(
        "INSERT INTO tv_tuners (name, kind, url) VALUES ('test', 'm3u', 'http://example.invalid/x.m3u') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let mut ch = vec![];
    for (n, name) in [("1", "Seven"), ("2", "Nine")] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO tv_channels (tuner_id, source_key, number, name, stream_url) VALUES ($1, $2, $2, $3, 'http://example.invalid/s') RETURNING id",
        )
        .bind(tuner)
        .bind(n)
        .bind(name)
        .fetch_one(&pool)
        .await
        .unwrap();
        ch.push(id.to_string());
    }

    let (st, p) = t
        .call("POST", "/parties", Some(json!({"channelId": ch[0]})))
        .await;
    assert_eq!(st, StatusCode::CREATED, "{p}");
    assert_eq!(p["kind"], "live");
    assert_eq!(p["channelId"], ch[0]);
    assert_eq!(p["title"], "Seven");
    assert_eq!(p["titleId"], "");
    let code = p["code"].as_str().unwrap().to_owned();
    let v1 = p["version"].as_i64().unwrap();

    // changing channel moves the party, and the version tells the others
    let (st, p) = t
        .call(
            "POST",
            &format!("/parties/{code}/control"),
            Some(json!({"channelId": ch[1]})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["channelId"], ch[1]);
    assert_eq!(p["title"], "Nine");
    assert!(p["version"].as_i64().unwrap() > v1);

    // a live party can't be turned into a film, nor a film party into a channel; no such channel
    let (st, _) = t
        .call(
            "POST",
            &format!("/parties/{code}/control"),
            Some(json!({"titleId": "1"})),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = t
        .call("POST", "/parties", Some(json!({"channelId": "999999"})))
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = t.call("POST", "/parties", Some(json!({}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    t.finish().await;
}

#[tokio::test]
async fn impressions_add_up_and_passed_over_titles_sink() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    let pool = t.cat.pool().clone();
    let m = s.matrix.0.to_string();
    // seen three times at the front of a row, never opened; one short glimpse doesn't count
    for _ in 0..3 {
        let (st, _) = t
            .call("POST", "/events/impressions", Some(json!({"items": [
                {"titleId": m, "surface": "home-top", "slot": 0, "visibleMs": 4000, "focusMs": 0, "opened": false},
                {"titleId": "999999999", "surface": "home-top", "slot": 1, "visibleMs": 4000},
            ]})))
            .await;
        assert_eq!(st, StatusCode::NO_CONTENT);
    }
    t.call(
        "POST",
        "/events/impressions",
        Some(json!({"items": [{"titleId": m, "slot": 0, "visibleMs": 200}]})),
    )
    .await;
    let (shown, exposure, opened): (i32, f32, i32) =
        sqlx::query_as("SELECT shown, exposure, opened FROM title_impressions WHERE title_id = $1")
            .bind(s.matrix.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(shown, 3);
    assert!((exposure - 3.0).abs() < 0.05, "{exposure}");
    assert_eq!(opened, 0);
    // opening it counts; further along a row counts for less
    t.call(
        "POST",
        "/events/impressions",
        Some(json!({"items": [{"titleId": m, "slot": 6, "visibleMs": 3000, "opened": true}]})),
    )
    .await;
    let (shown, exposure, opened): (i32, f32, i32) =
        sqlx::query_as("SELECT shown, exposure, opened FROM title_impressions WHERE title_id = $1")
            .bind(s.matrix.0)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((shown, opened), (4, 1));
    assert!(exposure > 3.2 && exposure < 3.5, "{exposure}");
    // too many in one go is refused
    let many: Vec<_> = (0..301)
        .map(|_| json!({"titleId": m, "visibleMs": 2000}))
        .collect();
    let (st, _) = t
        .call("POST", "/events/impressions", Some(json!({"items": many})))
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    t.finish().await;
}

#[tokio::test]
async fn the_recommendation_check_runs_on_real_history() {
    let Some(t) = T::new().await else { return };
    let _s = seed(&t).await;
    let (st, v) = t.call("GET", "/admin/recommendations/eval", None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert!(v["current"]["profiles"].is_number(), "{v}");
    assert!(v["withoutAlsoWatched"]["hit10"].is_number(), "{v}");
    t.finish().await;
}

#[tokio::test]
async fn music_requests_finish_when_the_library_has_the_album() {
    let Some(t) = T::new().await else { return };
    let pool = t.cat.pool().clone();
    let user: i64 = sqlx::query_scalar("SELECT id FROM users ORDER BY id LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    let lib = t
        .cat
        .upsert_library("Music", LibraryKind::Music, &json!({}))
        .await
        .unwrap();
    let artist: i64 = sqlx::query_scalar(
        "INSERT INTO music_artists (library_id, name, sort_name, match_key) VALUES ($1, 'Radiohead', 'radiohead', 'radiohead') RETURNING id",
    )
    .bind(lib.0)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO music_albums (library_id, artist_id, title, sort_title, match_key) VALUES ($1, $2, 'OK Computer', 'ok computer', 'ok computer')",
    )
    .bind(lib.0)
    .bind(artist)
    .execute(&pool)
    .await
    .unwrap();
    let parent: i64 = sqlx::query_scalar(
        "INSERT INTO extra_requests (kind, ext_id, title, creator, user_id, status) VALUES ('artist', 'a', 'Radiohead', 'Radiohead', $1, 'approved') RETURNING id",
    )
    .bind(user)
    .fetch_one(&pool)
    .await
    .unwrap();
    for (mbid, title) in [("b", "OK Computer"), ("c", "Kid A")] {
        sqlx::query(
            "INSERT INTO extra_requests (kind, ext_id, title, creator, user_id, status, parent_id) VALUES ('album', $1, $2, 'Radiohead', $3, 'sent', $4)",
        )
        .bind(mbid)
        .bind(title)
        .bind(user)
        .bind(parent)
        .execute(&pool)
        .await
        .unwrap();
    }
    tachyon_api::music_requests::tick(&pool).await.unwrap();
    let status = |mbid: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, String>("SELECT status FROM extra_requests WHERE ext_id = $1")
                .bind(mbid)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(status("b").await, "available", "by artist and album name");
    assert_eq!(status("c").await, "sent");
    assert_eq!(status("a").await, "approved", "one album still to come");
    sqlx::query("UPDATE extra_requests SET status = 'declined' WHERE ext_id = 'c'")
        .execute(&pool)
        .await
        .unwrap();
    tachyon_api::music_requests::tick(&pool).await.unwrap();
    assert_eq!(status("a").await, "available");
    let (st, v) = t.call("GET", "/music/requests", None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["requests"].as_array().unwrap().len(), 3, "{v}");
    let (st, _) = t
        .call(
            "POST",
            "/music/requests",
            Some(json!({"kind": "album", "mbid": "not-an-id"})),
        )
        .await;
    assert_ne!(
        st,
        StatusCode::OK,
        "music requests need Tachyon's own requests set up"
    );
    t.finish().await;
}

#[tokio::test]
async fn a_request_isnt_ready_while_its_only_copy_is_hidden_for_its_language() {
    let Some(t) = T::new().await else { return };
    let s = seed(&t).await;
    let pool = t.cat.pool().clone();
    let user: i64 = sqlx::query_scalar("SELECT id FROM users ORDER BY id LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE titles SET lang_hidden = true WHERE id = $1")
        .bind(s.matrix.0)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO media_requests (user_id, profile_id, media_type, tmdb_id, title, backend, status)
         VALUES ($1, (SELECT id FROM profiles WHERE user_id = $1 ORDER BY id LIMIT 1), 'movie', 603, 'The Matrix', 'native', 'sent')",
    )
    .bind(user)
    .execute(&pool)
    .await
    .unwrap();
    let (st, v) = t.call("GET", "/requests", None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let r = &v["items"][0];
    assert_eq!(
        r["status"], "sent",
        "a copy in another language isn't the request done: {v}"
    );
    assert!(
        r["titleId"].is_null(),
        "no Play for a title the profile can't open: {v}"
    );
    sqlx::query("UPDATE titles SET lang_hidden = false WHERE id = $1")
        .bind(s.matrix.0)
        .execute(&pool)
        .await
        .unwrap();
    let (_, v) = t.call("GET", "/requests", None).await;
    assert_eq!(v["items"][0]["status"], "available", "{v}");
    assert_eq!(v["items"][0]["titleId"], s.matrix.0.to_string());
    t.finish().await;
}

#[tokio::test]
async fn book_requests_finish_when_a_books_library_has_it_in_that_form() {
    let Some(t) = T::new().await else { return };
    let pool = t.cat.pool().clone();
    let user: i64 = sqlx::query_scalar("SELECT id FROM users ORDER BY id LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    let lib = t
        .cat
        .upsert_library("Books", LibraryKind::Books, &json!({}))
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO books (library_id, kind, ident, title, sort_title, author, format) VALUES ($1, 'audiobook', 'dune', 'Dune: Book One', 'dune', 'Frank Herbert', 'm4b')",
    )
    .bind(lib.0)
    .execute(&pool)
    .await
    .unwrap();
    for (kind, work) in [("audiobook", "OL1W"), ("ebook", "OL2W")] {
        sqlx::query(
            "INSERT INTO extra_requests (kind, ext_id, title, creator, user_id, status) VALUES ($1, $2, 'Dune', 'Frank Herbert', $3, 'sent')",
        )
        .bind(kind)
        .bind(work)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
    }
    tachyon_api::book_requests::tick(&pool).await.unwrap();
    let status = |work: &'static str| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, String>("SELECT status FROM extra_requests WHERE ext_id = $1")
                .bind(work)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(status("OL1W").await, "available", "the audiobook is there");
    assert_eq!(status("OL2W").await, "sent", "the e-book isn't");
    let (st, v) = t.call("GET", "/books/requests", None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["requests"].as_array().unwrap().len(), 2, "{v}");
    t.finish().await;
}

#[tokio::test]
async fn a_music_file_read_again_under_a_better_name_leaves_no_empty_album_behind() {
    let Some(t) = T::new().await else { return };
    let pool = t.cat.pool().clone();
    let lib = t
        .cat
        .upsert_library("Music", LibraryKind::Music, &json!({}))
        .await
        .unwrap();
    let profile: i64 = sqlx::query_scalar("SELECT id FROM profiles ORDER BY id LIMIT 1")
        .fetch_one(&pool)
        .await
        .unwrap();
    let track = |file_id: i64, artist: &str, album: &str| NewTrack {
        file_id,
        library_id: lib.0,
        artist: artist.into(),
        artist_key: artist.to_lowercase(),
        artist_sort: artist.to_lowercase(),
        album: album.into(),
        album_key: album.to_lowercase(),
        album_sort: album.to_lowercase(),
        title: format!("Track {file_id}"),
        disc: 1,
        ..Default::default()
    };
    // first read: the folder name, scene style
    let scene = "Rebstar-Bad_Karma-2012-ThePirateBay";
    let old = t
        .cat
        .store_track(&track(9001, "music", scene))
        .await
        .unwrap();
    t.cat
        .store_track(&track(9002, "music", scene))
        .await
        .unwrap();
    sqlx::query("INSERT INTO music_plays (profile_id, file_id, album_id, artist_id) SELECT $1, 9001, album_id, artist_id FROM music_tracks WHERE file_id = 9001")
        .bind(profile)
        .execute(&pool)
        .await
        .unwrap();
    // read again: one file moves, the album keeps the other
    let new = t
        .cat
        .store_track(&track(9001, "Rebstar", "Bad Karma"))
        .await
        .unwrap();
    assert_ne!(old, new);
    let albums = |id: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM music_albums WHERE id = $1")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    assert_eq!(albums(old).await, 1, "the old album still holds a track");
    let played: i64 = sqlx::query_scalar("SELECT album_id FROM music_plays WHERE file_id = 9001")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(played, new, "the play follows its track");
    // the last file moves: the old album and the artist called "music" go
    t.cat
        .store_track(&track(9002, "Rebstar", "Bad Karma"))
        .await
        .unwrap();
    assert_eq!(albums(old).await, 0);
    let stray: i64 = sqlx::query_scalar("SELECT count(*) FROM music_artists WHERE name = 'music'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(stray, 0);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM music_plays")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1,
        "no plays lost"
    );
    t.finish().await;
}
