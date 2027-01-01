//! Library features against a real Postgres (`TACHYON_TEST_DATABASE_URL`, skipped with a note
#![allow(dead_code)]
//! when unset or unreachable): smart collections, badge rules, watchlist, playlists, queues,
//! trickplay and markers.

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

struct Hooks(
    Option<Arc<tachyon_playback::PlaybackService>>,
    std::path::PathBuf,
);
impl MediaHooks for Hooks {
    fn trickplay_dir(&self) -> Option<std::path::PathBuf> {
        Some(self.1.clone())
    }

    fn is_ready(&self, _source: &str, path: &str) -> bool {
        path.contains("E01") || path.contains("E02")
    }

    fn metadata_progress(&self) -> Option<(u64, u64)> {
        Some((3, 10))
    }

    fn playback(&self) -> Option<Arc<tachyon_playback::PlaybackService>> {
        self.0.clone()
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
        Self::with(None).await
    }

    async fn with(playback: Option<Arc<tachyon_playback::PlaybackService>>) -> Option<Self> {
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
            "tachyon_api_{}_{}",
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
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks(playback, art_dir.path().join("trickplay"))),
        )
        .with_art(art.clone());
        let app = Router::new().nest("/api/v1", router(state));
        Some(Self {
            app,
            cat,
            admin,
            name,
            token: None,
            art,
            _art_dir: art_dir,
        })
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
        if let Some(t) = &self.token {
            req = req.header("authorization", format!("Bearer {t}"));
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
        let v = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        (status, v)
    }

    async fn get(&self, path: &str) -> Value {
        let (s, v) = self.call("GET", path, None).await;
        assert_eq!(s, StatusCode::OK, "GET {path}: {v}");
        v
    }

    async fn send(&self, method: &str, path: &str, body: Option<Value>) -> StatusCode {
        self.call(method, path, body).await.0
    }

    /// Sign the first admin in; later calls use this token.
    async fn admin(&mut self) {
        let (_, v) = self
            .call(
                "POST",
                "/auth/setup",
                Some(json!({"username": "joe", "password": "correct horse"})),
            )
            .await;
        self.token = Some(v["token"].as_str().unwrap().to_owned());
    }

    /// A non-admin user limited to `libraries` (None = all), with its token and profile id.
    async fn guest(&self, name: &str, libraries: Option<Vec<i64>>) -> (String, i64) {
        let perms = match libraries {
            Some(l) => json!({"libraries": l}),
            None => json!({}),
        };
        let user = self.cat.create_user(name, "x", &perms).await.unwrap();
        let profile = self.cat.upsert_profile(user, name).await.unwrap();
        let token = Tokens::new(b"test-key".to_vec(), 3600).issue(
            user.0,
            profile.0,
            chrono::Utc::now().timestamp(),
        );
        (token, profile.0)
    }

    async fn as_token(&mut self, token: &str) -> Option<String> {
        self.token.replace(token.to_owned())
    }

    async fn library(&self, name: &str, kind: LibraryKind) -> LibraryId {
        self.cat
            .upsert_library(name, kind, &json!({}))
            .await
            .unwrap()
    }

    async fn file_for(&self, title: TitleId, path: &str, duration_ms: i64) {
        let src = self
            .cat
            .upsert_source("webdav", SourceKind::Http, &json!({}))
            .await
            .unwrap();
        let f = self
            .cat
            .upsert_file(src, path, 1_000_000, None, None, &json!({}))
            .await
            .unwrap();
        self.cat.attach_file_to_title(f, title).await.unwrap();
        sqlx::query("UPDATE files SET duration_ms = $2 WHERE id = $1")
            .bind(f.0)
            .bind(duration_ms)
            .execute(self.cat.pool())
            .await
            .unwrap();
    }

    async fn movie(&self, lib: LibraryId, name: &str, year: i32, meta: Value) -> TitleId {
        let id = self
            .cat
            .upsert_movie(&NewTitle {
                library_id: Some(lib),
                year: Some(year),
                overview: Some(format!("About {name}.")),
                metadata: Some(meta),
                ..NewTitle::new(name)
            })
            .await
            .unwrap();
        self.file_for(id, &format!("movies/{name} ({year}).mkv"), 6_000_000)
            .await;
        id
    }

    /// A show with `seasons` x `eps` episodes; returns the show and its episodes in order.
    async fn show(
        &self,
        lib: LibraryId,
        name: &str,
        year: i32,
        meta: Value,
        seasons: i32,
        eps: i32,
    ) -> (TitleId, Vec<TitleId>) {
        let show = self
            .cat
            .upsert_show(&NewTitle {
                library_id: Some(lib),
                year: Some(year),
                metadata: Some(meta),
                ..NewTitle::new(name)
            })
            .await
            .unwrap();
        let mut out = Vec::new();
        for s in 1..=seasons {
            let season = self
                .cat
                .upsert_season(show, s, &NewTitle::new(format!("Season {s}")))
                .await
                .unwrap();
            for e in 1..=eps {
                let ep = self
                    .cat
                    .upsert_episode(season, e, &NewTitle::new(format!("{name} {s}x{e}")))
                    .await
                    .unwrap();
                self.file_for(ep, &format!("shows/{name}/S{s:02}E{e:02}.mkv"), 1_500_000)
                    .await;
                out.push(ep);
            }
        }
        (show, out)
    }

    async fn set_added(&self, title: TitleId, days_ago: i32) {
        sqlx::query("UPDATE titles SET added_at = now() - make_interval(days => $2) WHERE id = $1 OR parent_id = $1 OR parent_id IN (SELECT id FROM titles WHERE parent_id = $1)")
            .bind(title.0)
            .bind(days_ago)
            .execute(self.cat.pool())
            .await
            .unwrap();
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

fn titles(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap().to_owned())
        .collect()
}

struct World {
    movies: LibraryId,
    shows: LibraryId,
    anime: LibraryId,
    heat: TitleId,
    alien: TitleId,
    aliens: TitleId,
    paddington: TitleId,
    bb: TitleId,
    bb_eps: Vec<TitleId>,
    sev: TitleId,
    bebop: TitleId,
}

async fn world(t: &T) -> World {
    let movies = t.library("Movies", LibraryKind::Movies).await;
    let shows = t.library("Shows", LibraryKind::Shows).await;
    let anime = t.library("Anime", LibraryKind::Anime).await;
    let heat = t
        .movie(
            movies,
            "Heat",
            1995,
            json!({"genres": ["Crime", "Thriller"], "rating": 8.3, "studios": ["Warner Bros."]}),
        )
        .await;
    let alien = t.movie(movies, "Alien", 1979, json!({"genres": ["Horror", "Science Fiction"], "rating": 8.5, "collection": {"name": "Alien Collection"}})).await;
    let aliens = t.movie(movies, "Aliens", 1986, json!({"genres": ["Action", "Science Fiction"], "rating": 8.4, "collection": {"name": "Alien Collection"}})).await;
    let paddington = t
        .movie(
            movies,
            "Paddington",
            2014,
            json!({"genres": ["Family", "Comedy"], "rating": 7.2, "keywords": ["bear", "london"]}),
        )
        .await;
    let (bb, bb_eps) = t
        .show(
            shows,
            "Breaking Bad",
            2008,
            json!({"status": "Ended", "networks": ["AMC"], "genres": ["Drama"], "rating": 9.5}),
            1,
            2,
        )
        .await;
    let (sev, _) = t.show(shows, "Severance", 2022, json!({"status": "Returning Series", "networks": ["Apple TV+"], "genres": ["Drama", "Science Fiction"]}), 1, 2).await;
    let (bebop, _) = t.show(anime, "Cowboy Bebop", 1998, json!({"status": "Ended", "genres": ["Animation", "Science Fiction"], "network": "TV Tokyo"}), 1, 2).await;
    for (id, days) in [
        (heat, 400),
        (alien, 300),
        (aliens, 200),
        (paddington, 3),
        (bb, 500),
        (sev, 1),
        (bebop, 600),
    ] {
        t.set_added(id, days).await;
    }
    World {
        movies,
        shows,
        anime,
        heat,
        alien,
        aliens,
        paddington,
        bb,
        bb_eps,
        sev,
        bebop,
    }
}

async fn preview(t: &T, rules: Value) -> Vec<String> {
    let (s, v) = t
        .call(
            "POST",
            "/admin/collections/preview",
            Some(json!({"kind": "smart", "rules": rules})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{rules}: {v}");
    assert_eq!(
        v["count"].as_u64().unwrap().min(24) as usize,
        v["items"].as_array().unwrap().len()
    );
    titles(&v["items"])
}

#[tokio::test]
async fn smart_rules_are_evaluated_in_sql() {
    let mut t = t!();
    let w = world(&t).await;
    t.admin().await;

    assert_eq!(
        preview(&t, json!({"sort": "title"})).await,
        [
            "Alien",
            "Aliens",
            "Breaking Bad",
            "Cowboy Bebop",
            "Heat",
            "Paddington",
            "Severance"
        ]
    );
    assert_eq!(
        preview(&t, json!({"kind": "movie", "sort": "year"})).await,
        ["Paddington", "Heat", "Aliens", "Alien"]
    );
    assert_eq!(
        preview(&t, json!({"kind": "show", "sort": "year-asc"})).await,
        ["Cowboy Bebop", "Breaking Bad", "Severance"]
    );
    assert_eq!(
        preview(&t, json!({"library": w.anime.0, "sort": "title"})).await,
        ["Cowboy Bebop"]
    );
    assert_eq!(
        preview(
            &t,
            json!({"library": w.shows.0.to_string(), "sort": "title"})
        )
        .await,
        ["Breaking Bad", "Severance"],
        "ids may be strings"
    );
    assert_eq!(
        preview(
            &t,
            json!({"genres": ["science fiction"], "sort": "year-asc"})
        )
        .await,
        ["Alien", "Aliens", "Cowboy Bebop", "Severance"],
        "genres match any, ignoring case"
    );
    assert_eq!(
        preview(&t, json!({"genres": ["Drama", "Family"], "sort": "title"})).await,
        ["Breaking Bad", "Paddington", "Severance"]
    );
    assert_eq!(
        preview(
            &t,
            json!({"yearMin": 1990, "yearMax": 2010, "sort": "title"})
        )
        .await,
        ["Breaking Bad", "Cowboy Bebop", "Heat"]
    );
    assert_eq!(
        preview(&t, json!({"ratingMin": 8.4, "sort": "rating"})).await,
        ["Breaking Bad", "Alien", "Aliens"]
    );
    assert_eq!(preview(&t, json!({"ratingMax": 7.5})).await, ["Paddington"]);
    assert_eq!(
        preview(&t, json!({"addedWithinDays": 7, "sort": "added"})).await,
        ["Severance", "Paddington"],
        "newest first"
    );
    assert_eq!(
        preview(
            &t,
            json!({"networks": ["amc", "warner bros."], "sort": "title"})
        )
        .await,
        ["Breaking Bad", "Heat"],
        "network or studio"
    );
    assert_eq!(
        preview(&t, json!({"networks": ["TV Tokyo"]})).await,
        ["Cowboy Bebop"],
        "plain network string"
    );
    assert_eq!(
        preview(&t, json!({"keywords": ["bear"]})).await,
        ["Paddington"],
        "metadata keyword"
    );
    assert_eq!(
        preview(&t, json!({"keywords": ["ABOUT HEAT"]})).await,
        ["Heat"],
        "overview text"
    );
    assert_eq!(
        preview(&t, json!({"status": ["Ended"], "sort": "title"})).await,
        ["Breaking Bad", "Cowboy Bebop"]
    );
    assert_eq!(
        preview(&t, json!({"titleRegex": "^alien", "sort": "title"})).await,
        ["Alien", "Aliens"]
    );
    assert_eq!(
        preview(
            &t,
            json!({"titleRegex": "s$", "kind": "movie", "sort": "title"})
        )
        .await,
        ["Aliens"]
    );
    assert_eq!(
        preview(
            &t,
            json!({"tmdbCollection": "Alien Collection", "sort": "year-asc"})
        )
        .await,
        ["Alien", "Aliens"]
    );
    assert_eq!(
        preview(&t, json!({"sort": "title", "limit": 2})).await,
        ["Alien", "Aliens"]
    );
    let random = preview(&t, json!({"sort": "random"})).await;
    assert_eq!(
        random,
        preview(&t, json!({"sort": "random"})).await,
        "stable within a day"
    );
    assert_eq!(random.len(), 7);
    // several rules together
    assert_eq!(
        preview(
            &t,
            json!({"kind": "movie", "genres": ["Science Fiction"], "yearMin": 1980})
        )
        .await,
        ["Aliens"]
    );

    // watched state is per profile
    assert_eq!(
        t.send("POST", &format!("/titles/{}/watched", w.heat.0), None)
            .await,
        StatusCode::NO_CONTENT
    );
    t.send("POST", &format!("/titles/{}/watched", w.bb.0), None)
        .await;
    t.send("POST", &format!("/titles/{}/watched", w.bb_eps[0].0), None)
        .await;
    assert_eq!(
        preview(&t, json!({"watched": "watched", "sort": "title"})).await,
        ["Breaking Bad", "Heat"]
    );
    // the page itself says so, so the apps can show "Watched" with a tick after a reload
    assert_eq!(
        t.get(&format!("/titles/{}", w.heat.0)).await["watched"],
        true
    );
    assert_eq!(t.get(&format!("/titles/{}", w.bb.0)).await["watched"], true);
    assert_eq!(
        t.get(&format!("/titles/{}", w.alien.0)).await["watched"],
        false
    );
    t.send(
        "DELETE",
        &format!("/titles/{}/watched", w.bb_eps[0].0),
        None,
    )
    .await;
    assert_eq!(
        t.get(&format!("/titles/{}", w.bb.0)).await["watched"],
        false
    );
    t.send("POST", &format!("/titles/{}/watched", w.bb_eps[0].0), None)
        .await;
    assert_eq!(
        preview(
            &t,
            json!({"watched": "unwatched", "kind": "movie", "sort": "title"})
        )
        .await,
        ["Alien", "Aliens", "Paddington"]
    );
    let (token, _) = t.guest("other", None).await;
    let admin_token = t.as_token(&token).await.unwrap();
    // (a non-admin cannot preview)
    let (s, _) = t
        .call(
            "POST",
            "/admin/collections/preview",
            Some(json!({"rules": {}})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    t.as_token(&admin_token).await;

    // mistakes are 400s, not 500s
    for bad in [
        json!({"sort": "sideways"}),
        json!({"kind": "tv"}),
        json!({"limit": 0}),
        json!({"yearMin": 2000, "yearMax": 1990}),
        json!({"titleRegex": "(unclosed"}),
        json!({"watched": "maybe"}),
    ] {
        let (s, v) = t
            .call(
                "POST",
                "/admin/collections/preview",
                Some(json!({"rules": bad})),
            )
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}: {v}");
    }
    t.finish().await;
}

fn continue_titles(home: &Value) -> Vec<String> {
    home["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["id"] == "continue")
        .flat_map(|r| r["items"].as_array().unwrap().iter())
        .map(|i| {
            i["showTitle"]
                .as_str()
                .or_else(|| i["title"].as_str())
                .unwrap()
                .to_owned()
        })
        .collect()
}

/// "Mark watched" counts as watched: a film, or a whole show, stays out of Continue watching
/// (it used to bring the show back at episode one). Finishing one episode of a show still offers
/// the next one.
#[tokio::test]
async fn marked_watched_stays_out_of_continue_watching() {
    let mut t = t!();
    let w = world(&t).await;
    t.admin().await;
    assert!(continue_titles(&t.get("/home").await).is_empty());

    // one episode finished: the show is up next, at the second episode
    t.send("POST", &format!("/titles/{}/watched", w.bb_eps[0].0), None)
        .await;
    let home = t.get("/home").await;
    assert_eq!(continue_titles(&home), ["Breaking Bad"]);
    let row = home["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "continue")
        .unwrap();
    assert_eq!(row["items"][0]["id"], w.bb_eps[1].0.to_string());

    // the film and the whole show marked watched: nothing to continue
    t.send("POST", &format!("/titles/{}/watched", w.heat.0), None)
        .await;
    t.send("POST", &format!("/titles/{}/watched", w.bb.0), None)
        .await;
    let home = t.get("/home").await;
    assert!(
        continue_titles(&home).is_empty(),
        "marked watched is watched: {home}"
    );
    assert_eq!(t.get(&format!("/titles/{}", w.bb.0)).await["watched"], true);

    // unmarking one episode puts the show back, at that episode
    t.send(
        "DELETE",
        &format!("/titles/{}/watched", w.bb_eps[1].0),
        None,
    )
    .await;
    t.send("POST", &format!("/titles/{}/watched", w.bb_eps[0].0), None)
        .await;
    let home = t.get("/home").await;
    assert_eq!(continue_titles(&home), ["Breaking Bad"]);
    t.finish().await;
}

/// A half-watched episode left behind must not win over what was finished after it: with the
/// first episode left at the 10 minute mark and the second finished since, Continue watching and
/// the show's Play both offer the third (they used to go back to the first).
#[tokio::test]
async fn old_half_watched_episode_does_not_beat_a_later_finished_one() {
    let mut t = t!();
    let w = world(&t).await;
    t.admin().await;
    let (show, eps) = t
        .show(
            w.shows,
            "Resume Order",
            2015,
            json!({"genres": ["Drama"]}),
            1,
            3,
        )
        .await;
    let pid: i64 = sqlx::query_scalar("SELECT id FROM profiles ORDER BY id LIMIT 1")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    for (ep, ms, played, ago) in [(eps[0], 600_000_i64, false, 120), (eps[1], 0, true, 5)] {
        sqlx::query(
            "INSERT INTO watch_state (profile_id, title_id, position_ms, played, last_played)
             VALUES ($1, $2, $3, $4, now() - make_interval(mins => $5::int))",
        )
        .bind(pid)
        .bind(ep.0)
        .bind(ms)
        .bind(played)
        .bind(ago)
        .execute(t.cat.pool())
        .await
        .unwrap();
    }
    let home = t.get("/home").await;
    let row = home["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "continue")
        .expect("continue row");
    let items: Vec<&Value> = row["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["showId"].as_str() == Some(show.0.to_string().as_str()))
        .collect();
    assert_eq!(items.len(), 1, "{home}");
    assert_eq!(items[0]["id"], eps[2].0.to_string(), "{home}");
    let next = t.get(&format!("/titles/{}/next", show.0)).await;
    assert_eq!(next["id"], eps[2].0.to_string());
    t.finish().await;
}

/// Browse order: Top rated (the score, unrated last) and Most watched (by how many profiles
/// played it, a show counting through its episodes, ties by score), with rows to find, and
/// combined with paging (with a category: see discover.rs).
#[tokio::test]
async fn library_sorts_by_rating_and_by_watched() {
    let mut t = t!();
    let w = world(&t).await;
    t.admin().await;
    let names = |v: &Value| titles(&v["items"]);

    let movies = format!("/libraries/{}/titles", w.movies.0);
    assert_eq!(
        names(&t.get(&format!("{movies}?sort=rating")).await),
        ["Alien", "Aliens", "Heat", "Paddington"]
    );
    // paging keeps the order
    let p1 = t.get(&format!("{movies}?sort=rating&limit=3")).await;
    assert_eq!(names(&p1), ["Alien", "Aliens", "Heat"]);
    let p2 = t
        .get(&format!(
            "{movies}?sort=rating&limit=3&cursor={}",
            p1["nextCursor"].as_str().unwrap()
        ))
        .await;
    assert_eq!(names(&p2), ["Paddington"]);
    // Severance has no score: last
    let shows = format!("/libraries/{}/titles", w.shows.0);
    assert_eq!(
        names(&t.get(&format!("{shows}?sort=rating")).await),
        ["Breaking Bad", "Severance"]
    );

    // nothing watched yet: by score
    assert_eq!(
        names(&t.get(&format!("{movies}?sort=watched")).await),
        ["Alien", "Aliens", "Heat", "Paddington"]
    );
    t.send("POST", &format!("/titles/{}/watched", w.paddington.0), None)
        .await;
    assert_eq!(
        names(&t.get(&format!("{movies}?sort=watched")).await),
        ["Paddington", "Alien", "Aliens", "Heat"]
    );
    // an episode counts for its show: Severance (no score) beats nothing, Breaking Bad has none yet
    t.send("POST", &format!("/titles/{}/watched", w.bb_eps[0].0), None)
        .await;
    assert_eq!(
        names(&t.get(&format!("{shows}?sort=watched")).await),
        ["Breaking Bad", "Severance"]
    );
    t.send("POST", &format!("/titles/{}/watched", w.sev.0), None)
        .await;
    t.send(
        "DELETE",
        &format!("/titles/{}/watched", w.bb_eps[0].0),
        None,
    )
    .await;
    assert_eq!(
        names(&t.get(&format!("{shows}?sort=watched")).await),
        ["Severance", "Breaking Bad"],
        "Breaking Bad has no plays left, Severance has"
    );
    let (s, _) = t.call("GET", &format!("{movies}?sort=popular"), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    t.finish().await;
}

#[tokio::test]
async fn collections_manual_tmdb_and_home_rows() {
    let mut t = t!();
    let w = world(&t).await;
    t.admin().await;

    let (s, c1) = t.call("POST", "/admin/collections", Some(json!({"name": "Sci-fi night", "kind": "smart", "rules": {"genres": ["Science Fiction"], "sort": "year-asc"}, "pinned": true}))).await;
    assert_eq!(s, StatusCode::CREATED, "{c1}");
    assert_eq!(c1["count"], 4);
    let (_, c2) = t.call("POST", "/admin/collections", Some(json!({"name": "Hand picked", "kind": "manual", "titleIds": [w.paddington.0.to_string(), w.heat.0, w.bb.0], "pinned": true}))).await;
    assert_eq!(
        c2["titleIds"],
        json!([
            w.paddington.0.to_string(),
            w.heat.0.to_string(),
            w.bb.0.to_string()
        ]),
        "manual order kept"
    );
    let (_, c3) = t.call("POST", "/admin/collections", Some(json!({"name": "Empty", "kind": "smart", "rules": {"genres": ["Western"]}, "pinned": true}))).await;
    let (s, _) = t
        .call(
            "POST",
            "/admin/collections",
            Some(json!({"name": " ", "kind": "smart"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = t
        .call(
            "POST",
            "/admin/collections",
            Some(json!({"name": "x", "kind": "tmdb", "rules": {}})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "tmdb needs a collection name");

    // TMDB collections come from metadata: only names shared by two movies
    let v = t.call("POST", "/admin/collections/sync-tmdb", None).await.1;
    assert_eq!(
        (v["created"].as_u64(), v["existing"].as_u64()),
        (Some(1), Some(0))
    );
    let v = t.call("POST", "/admin/collections/sync-tmdb", None).await.1;
    assert_eq!(
        (v["created"].as_u64(), v["existing"].as_u64()),
        (Some(0), Some(1)),
        "idempotent"
    );

    // The list hides empty collections, pinned first.
    let list = t.get("/collections").await;
    let names: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Sci-fi night", "Hand picked", "Alien Collection"]);
    assert_eq!(list[2]["kind"], "tmdb");
    assert_eq!(list[2]["count"], 2);
    assert_eq!(list[0]["art"].as_array().unwrap().len(), 3);

    let id1 = c1["id"].as_str().unwrap();
    let page = t.get(&format!("/collections/{id1}/titles?limit=3")).await;
    assert_eq!(titles(&page["items"]), ["Alien", "Aliens", "Cowboy Bebop"]);
    assert_eq!(page["nextCursor"], "3");
    let page = t
        .get(&format!("/collections/{id1}/titles?limit=3&cursor=3"))
        .await;
    assert_eq!(titles(&page["items"]), ["Severance"]);
    assert!(page["nextCursor"].is_null());
    let id_tmdb = list[2]["id"].as_str().unwrap();
    assert_eq!(
        titles(&t.get(&format!("/collections/{id_tmdb}/titles")).await["items"]),
        ["Alien", "Aliens"],
        "release order"
    );
    assert_eq!(
        t.send("GET", "/collections/9999", None).await,
        StatusCode::NOT_FOUND
    );

    // Home rows follow the admin's order, skipping empty collections.
    let home = t.get("/home").await;
    let rows: Vec<&str> = home["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["title"].as_str().unwrap())
        .collect();
    assert_eq!(rows[..2], ["Sci-fi night", "Hand picked"], "{rows:?}");
    assert_eq!(home["rows"][0]["id"], format!("collection:{id1}"));
    let id2 = c2["id"].as_str().unwrap();
    let id3 = c3["id"].as_str().unwrap();
    assert_eq!(
        t.send(
            "PUT",
            "/admin/collections/order",
            Some(json!({"ids": [id2, id1, id3]}))
        )
        .await,
        StatusCode::NO_CONTENT
    );
    let home = t.get("/home").await;
    let rows: Vec<&str> = home["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["title"].as_str().unwrap())
        .collect();
    assert_eq!(rows[..2], ["Hand picked", "Sci-fi night"], "{rows:?}");
    assert_eq!(
        titles(&home["rows"][0]["items"]),
        ["Paddington", "Heat", "Breaking Bad"]
    );

    // Edit: unpin one, change rules.
    let (s, v) = t.call("PUT", &format!("/admin/collections/{id2}"), Some(json!({"name": "Hand picked", "kind": "manual", "titleIds": [w.heat.0], "pinned": false}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["count"], 1);
    let home = t.get("/home").await;
    assert!(home["rows"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["title"] != "Hand picked"));
    let admin = t.get("/admin/collections").await;
    assert_eq!(admin["collections"].as_array().unwrap().len(), 4);
    assert_eq!(
        t.send("DELETE", &format!("/admin/collections/{id2}"), None)
            .await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        t.send("DELETE", &format!("/admin/collections/{id2}"), None)
            .await,
        StatusCode::NOT_FOUND
    );

    // Per-user library access applies to collections.
    let (token, _) = t.guest("movies-only", Some(vec![w.movies.0])).await;
    t.as_token(&token).await;
    let list = t.get("/collections").await;
    let sci = list
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Sci-fi night")
        .unwrap();
    assert_eq!(
        sci["count"], 2,
        "only Alien and Aliens are in the movies library"
    );
    let page = t.get(&format!("/collections/{id1}/titles")).await;
    assert_eq!(titles(&page["items"]), ["Alien", "Aliens"]);
    t.finish().await;
}

#[tokio::test]
async fn badge_rules_are_configurable() {
    let mut t = t!();
    let w = world(&t).await;
    t.admin().await;
    let find = |page: &Value, name: &str| {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["title"] == name)
            .unwrap()["badge"]
            .clone()
    };
    // Binge ready needs every episode here; Returning needs a show still on the air.
    sqlx::query("UPDATE titles t SET metadata = metadata || jsonb_build_object('tmdbEpisodes', (SELECT count(*) FROM titles s JOIN titles e ON e.parent_id = s.id WHERE s.parent_id = t.id AND s.season_number > 0 AND e.playable)) WHERE kind = 'show'").execute(t.cat.pool()).await.unwrap();
    sqlx::query("UPDATE titles SET metadata = metadata || jsonb_build_object('nextAirDate', (current_date + 90)::text) WHERE name = 'Severance' AND kind = 'show'").execute(t.cat.pool()).await.unwrap();
    let page = t.get(&format!("/libraries/{}/titles", w.shows.0)).await;
    assert_eq!(find(&page, "Breaking Bad"), "binge-ready");
    assert_eq!(
        find(&page, "Severance"),
        "returning",
        "added a day ago, but it premiered in 2022: not new"
    );
    // "New" goes by air dates: a show that premiered last week is a new series.
    sqlx::query(
        "UPDATE titles SET air_date = current_date - 7 WHERE name = 'Severance' AND kind = 'show'",
    )
    .execute(t.cat.pool())
    .await
    .unwrap();
    let page = t.get(&format!("/libraries/{}/titles", w.shows.0)).await;
    assert_eq!(
        find(&page, "Severance"),
        "new-series",
        "premiered a week ago"
    );

    let cfg = t.get("/admin/badges").await;
    assert_eq!(cfg["config"], cfg["defaults"], "defaults until edited");
    let mut edited = cfg["defaults"].clone();
    edited["rules"][2]["statuses"] = json!(["Canceled"]);
    edited["rules"][1]["enabled"] = json!(false);
    let (s, v) = t.call("PUT", "/admin/badges", Some(edited.clone())).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let page = t.get(&format!("/libraries/{}/titles", w.shows.0)).await;
    assert!(
        find(&page, "Breaking Bad").is_null(),
        "Ended is no longer binge ready"
    );
    assert_eq!(
        find(&page, "Severance"),
        "returning",
        "new series switched off: the next rule applies"
    );
    assert_eq!(t.get("/admin/badges").await["config"], edited);

    let mut bad = edited.clone();
    bad["rules"][0]["withinDays"] = json!(-1);
    assert_eq!(
        t.send("PUT", "/admin/badges", Some(bad)).await,
        StatusCode::BAD_REQUEST
    );

    // Stream tags on the title page follow the tag rules.
    sqlx::query("INSERT INTO streams (file_id, idx, kind, codec, height, hdr, is_default) SELECT f.id, 0, 'video', 'hevc', 2160, 'HDR10', true FROM files f WHERE f.title_id = $1")
        .bind(w.heat.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(
        t.get(&format!("/titles/{}", w.heat.0)).await["tags"],
        json!(["4K", "HDR10"])
    );
    let mut no_hdr = edited;
    no_hdr["tags"] = json!({"resolution": true, "hdr": false, "audio": true});
    t.send("PUT", "/admin/badges", Some(no_hdr)).await;
    assert_eq!(
        t.get(&format!("/titles/{}", w.heat.0)).await["tags"],
        json!(["4K"])
    );
    // non-admins may not edit
    let (token, _) = t.guest("g", None).await;
    t.as_token(&token).await;
    assert_eq!(
        t.send("GET", "/admin/badges", None).await,
        StatusCode::FORBIDDEN
    );
    t.finish().await;
}

#[tokio::test]
async fn watchlist_favorites_and_ratings() {
    let mut t = t!();
    let w = world(&t).await;
    t.admin().await;
    let d = t.get(&format!("/titles/{}", w.heat.0)).await;
    assert_eq!(
        (
            d["inWatchlist"].clone(),
            d["favorite"].clone(),
            d["userRating"].clone()
        ),
        (json!(false), json!(false), Value::Null)
    );
    assert_eq!(d["rating"], 8.3);

    assert_eq!(
        t.send("PUT", &format!("/titles/{}/watchlist", w.heat.0), None)
            .await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        t.send("PUT", &format!("/titles/{}/watchlist", w.heat.0), None)
            .await,
        StatusCode::NO_CONTENT,
        "idempotent"
    );
    // an episode stands for its show
    assert_eq!(
        t.send("PUT", &format!("/titles/{}/watchlist", w.bb_eps[1].0), None)
            .await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        t.send("PUT", "/titles/999999/watchlist", None).await,
        StatusCode::NOT_FOUND
    );
    let list = t.get("/watchlist").await;
    assert_eq!(
        titles(&list["items"]),
        ["Breaking Bad", "Heat"],
        "most recently added first"
    );
    // the My List tabs: one kind at a time
    assert_eq!(
        titles(&t.get("/watchlist?kind=movie").await["items"]),
        ["Heat"]
    );
    assert_eq!(
        titles(&t.get("/watchlist?kind=show").await["items"]),
        ["Breaking Bad"]
    );
    assert_eq!(
        titles(&t.get("/watchlist?kind=all").await["items"]),
        ["Breaking Bad", "Heat"]
    );
    assert_eq!(
        t.get(&format!("/titles/{}", w.bb.0)).await["inWatchlist"],
        true
    );
    let home = t.get("/home").await;
    let wl = home["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "watchlist")
        .expect("watchlist row");
    assert_eq!(wl["title"], "Watchlist");
    assert_eq!(titles(&wl["items"]), ["Breaking Bad", "Heat"]);
    assert_eq!(
        t.send("DELETE", &format!("/titles/{}/watchlist", w.bb.0), None)
            .await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(titles(&t.get("/watchlist").await["items"]), ["Heat"]);

    // favourites (the Jellyfin user_favorites table) hold episodes too
    t.send("PUT", &format!("/titles/{}/favorite", w.alien.0), None)
        .await;
    t.send("PUT", &format!("/titles/{}/favorite", w.bb_eps[0].0), None)
        .await;
    let fav = t.get("/favorites").await;
    assert_eq!(fav["items"].as_array().unwrap().len(), 2);
    assert_eq!(
        t.get(&format!("/titles/{}", w.alien.0)).await["favorite"],
        true
    );
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM user_favorites")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(n, 2, "same table the Jellyfin API uses");
    t.send("DELETE", &format!("/titles/{}/favorite", w.alien.0), None)
        .await;
    assert_eq!(
        t.get("/favorites").await["items"].as_array().unwrap().len(),
        1
    );

    // ratings are per profile
    for bad in [0, 11, -3] {
        assert_eq!(
            t.send(
                "PUT",
                &format!("/titles/{}/rating", w.heat.0),
                Some(json!({"rating": bad}))
            )
            .await,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        t.send(
            "PUT",
            &format!("/titles/{}/rating", w.heat.0),
            Some(json!({"rating": 9}))
        )
        .await,
        StatusCode::NO_CONTENT
    );
    t.send(
        "PUT",
        &format!("/titles/{}/rating", w.heat.0),
        Some(json!({"rating": 7})),
    )
    .await;
    assert_eq!(
        t.get(&format!("/titles/{}", w.heat.0)).await["userRating"],
        7
    );
    let marks = t.get("/marks").await;
    assert_eq!(marks["watchlist"], json!([w.heat.0.to_string()]));
    assert_eq!(marks["ratings"][w.heat.0.to_string()], 7);
    let (token, _) = t.guest("other", None).await;
    t.as_token(&token).await;
    assert_eq!(
        t.get(&format!("/titles/{}", w.heat.0)).await["userRating"],
        Value::Null,
        "another profile sees none of it"
    );
    assert_eq!(
        t.get("/watchlist").await["items"].as_array().unwrap().len(),
        0
    );
    t.send("DELETE", &format!("/titles/{}/rating", w.heat.0), None)
        .await;
    t.finish().await;
}

#[tokio::test]
async fn playlists_keep_order_and_drive_queues() {
    let mut t = t!();
    let w = world(&t).await;
    t.admin().await;
    let (s, p) = t.call("POST", "/playlists", Some(json!({"name": "  Friday  ", "titleIds": [w.paddington.0, w.bb_eps[1].0, w.heat.0]}))).await;
    assert_eq!(s, StatusCode::CREATED, "{p}");
    assert_eq!(p["name"], "Friday");
    assert_eq!(p["count"], 3);
    assert_eq!(p["durationMs"], 6_000_000 + 1_500_000 + 6_000_000);
    let id = p["id"].as_str().unwrap().to_owned();
    let order = |p: &Value| {
        p["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["title"]["title"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        order(&p),
        ["Paddington", "Breaking Bad 1x2", "Heat"],
        "mixed movies and episodes, in the order given"
    );
    assert_eq!(p["items"][1]["title"]["code"], "S01 E02");

    // Adding a show appends its episodes in order; a title may repeat.
    let (s, p) = t
        .call(
            "POST",
            &format!("/playlists/{id}/items"),
            Some(json!({"titleIds": [w.bb.0, w.heat.0]})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(
        order(&p),
        [
            "Paddington",
            "Breaking Bad 1x2",
            "Heat",
            "Breaking Bad 1x1",
            "Breaking Bad 1x2",
            "Heat"
        ]
    );
    let item_ids: Vec<String> = p["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["itemId"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        item_ids
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        6,
        "each entry has its own id"
    );

    // Reorder: listed entries first, the rest keep their order after them.
    let (s, p) = t
        .call(
            "PUT",
            &format!("/playlists/{id}/order"),
            Some(json!({"itemIds": [item_ids[5], item_ids[3], item_ids[0]]})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(
        order(&p),
        [
            "Heat",
            "Breaking Bad 1x1",
            "Paddington",
            "Breaking Bad 1x2",
            "Heat",
            "Breaking Bad 1x2"
        ]
    );
    let ids_now: Vec<String> = p["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["itemId"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        ids_now[..3],
        [
            item_ids[5].clone(),
            item_ids[3].clone(),
            item_ids[0].clone()
        ]
    );
    assert_eq!(
        ids_now[3..],
        [
            item_ids[1].clone(),
            item_ids[2].clone(),
            item_ids[4].clone()
        ]
    );

    // Remove one entry; positions need no renumbering.
    assert_eq!(
        t.send(
            "DELETE",
            &format!("/playlists/{id}/items/{}", item_ids[3]),
            None
        )
        .await,
        StatusCode::NO_CONTENT
    );
    let p = t.get(&format!("/playlists/{id}")).await;
    assert_eq!(
        order(&p),
        [
            "Heat",
            "Paddington",
            "Breaking Bad 1x2",
            "Heat",
            "Breaking Bad 1x2"
        ]
    );
    let (s, p) = t
        .call(
            "PATCH",
            &format!("/playlists/{id}"),
            Some(json!({"name": "Saturday", "description": "Late"})),
        )
        .await;
    assert_eq!(
        (s, p["name"].clone(), p["description"].clone()),
        (StatusCode::OK, json!("Saturday"), json!("Late"))
    );
    assert_eq!(t.get("/playlists").await[0]["count"], 5);

    // Play all from an entry: server-side queue in playlist order.
    let start = ids_now[2].clone();
    let (s, q) = t
        .call(
            "POST",
            "/queues",
            Some(json!({"playlistId": id, "startItemId": start})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{q}");
    assert_eq!(
        (q["count"].clone(), q["index"].clone(), q["shuffle"].clone()),
        (json!(5), json!(1), json!(false))
    );
    let qid = q["id"].as_str().unwrap().to_owned();
    assert_eq!(q["items"][1]["title"], "Paddington");
    let step = t.call("POST", &format!("/queues/{qid}/next"), None).await.1;
    assert_eq!(
        (step["index"].clone(), step["item"]["title"].clone()),
        (json!(2), json!("Breaking Bad 1x2")),
        "{step}"
    );
    t.call("POST", &format!("/queues/{qid}/next"), None).await;
    t.call("POST", &format!("/queues/{qid}/next"), None).await;
    let end = t.call("POST", &format!("/queues/{qid}/next"), None).await.1;
    assert_eq!(
        (end["item"].clone(), end["index"].clone()),
        (Value::Null, json!(5)),
        "queue over"
    );
    let back = t
        .call("POST", &format!("/queues/{qid}/previous"), None)
        .await
        .1;
    assert_eq!(back["index"], 3);
    let jump = t
        .call(
            "PUT",
            &format!("/queues/{qid}/position"),
            Some(json!({"index": 0})),
        )
        .await
        .1;
    assert_eq!(jump["item"]["title"], "Heat");
    assert_eq!(
        t.send(
            "PUT",
            &format!("/queues/{qid}/position"),
            Some(json!({"index": 9}))
        )
        .await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(t.get(&format!("/queues/{qid}")).await["index"], 0);

    // Shuffle a whole show: every episode once, the chosen one first.
    let (_, q) = t
        .call(
            "POST",
            "/queues",
            Some(json!({"titleId": w.bb.0, "shuffle": true, "startTitleId": w.bb_eps[1].0})),
        )
        .await;
    assert_eq!(q["count"], 2);
    assert_eq!(q["items"][0]["title"], "Breaking Bad 1x2");
    assert_eq!(q["index"], 0);
    // a collection expands shows into episodes
    let (_, c) = t
        .call(
            "POST",
            "/admin/collections",
            Some(json!({"name": "Mix", "kind": "manual", "titleIds": [w.heat.0, w.bb.0]})),
        )
        .await;
    let (_, q) = t
        .call("POST", "/queues", Some(json!({"collectionId": c["id"]})))
        .await;
    assert_eq!(
        titles(&q["items"]),
        ["Heat", "Breaking Bad 1x1", "Breaking Bad 1x2"]
    );
    assert_eq!(
        t.send("POST", "/queues", Some(json!({}))).await,
        StatusCode::BAD_REQUEST
    );
    // a title with no file is not playable
    let ghost = t
        .cat
        .upsert_movie(&NewTitle {
            library_id: Some(w.movies),
            ..NewTitle::new("Ghost")
        })
        .await
        .unwrap();
    assert_eq!(
        t.send("POST", "/queues", Some(json!({"titleIds": [ghost.0]})))
            .await,
        StatusCode::BAD_REQUEST
    );

    // Another profile cannot see or use any of it.
    let (token, _) = t.guest("other", None).await;
    t.as_token(&token).await;
    assert_eq!(
        t.send("GET", &format!("/playlists/{id}"), None).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.send("POST", &format!("/queues/{qid}/next"), None).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(t.get("/playlists").await.as_array().unwrap().len(), 0);
    assert_eq!(
        t.send("DELETE", &format!("/playlists/{id}"), None).await,
        StatusCode::NOT_FOUND
    );
    t.finish().await;
}

#[tokio::test]
async fn library_access_hides_titles_in_lists() {
    let mut t = t!();
    let w = world(&t).await;
    let (token, _) = t.guest("movies-only", Some(vec![w.movies.0])).await;
    t.as_token(&token).await;
    assert_eq!(
        t.send("PUT", &format!("/titles/{}/watchlist", w.bb.0), None)
            .await,
        StatusCode::NOT_FOUND,
        "show is in a hidden library"
    );
    assert_eq!(
        t.send("PUT", &format!("/titles/{}/watchlist", w.heat.0), None)
            .await,
        StatusCode::NO_CONTENT
    );
    let (s, p) = t
        .call(
            "POST",
            "/playlists",
            Some(json!({"name": "x", "titleIds": [w.heat.0, w.bb.0, w.bb_eps[0].0]})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{p}");
    assert_eq!(p["count"], 1, "hidden titles are skipped, not an error");
    assert_eq!(
        t.send(
            "PUT",
            &format!("/titles/{}/rating", w.sev.0),
            Some(json!({"rating": 5}))
        )
        .await,
        StatusCode::NOT_FOUND
    );
    t.finish().await;
}

/// A Continue watching card with no picture of its own gets a frame from where the person
/// stopped, cut from the trickplay sheet; one with a picture keeps it; no sheet on disk, no frame.
#[tokio::test]
async fn continue_card_without_a_picture_shows_the_frame_it_stopped_at() {
    let mut t = t!();
    let w = world(&t).await;
    t.admin().await;
    let profile: i64 = sqlx::query_scalar("SELECT id FROM profiles ORDER BY id LIMIT 1")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    let ep = w.bb_eps[0];
    // a film with its own still, and an episode without any picture
    sqlx::query(
        "UPDATE titles SET metadata = metadata || '{\"thumb\": \"/api/v1/art/own\"}' WHERE id = $1",
    )
    .bind(w.heat.0)
    .execute(t.cat.pool())
    .await
    .unwrap();
    for title in [ep, w.heat] {
        let file: i64 = sqlx::query_scalar("SELECT id FROM files WHERE title_id = $1 LIMIT 1")
            .bind(title.0)
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO trickplay (file_id, title_id, interval_ms, tile_width, tile_height, tile_columns, tile_rows, thumb_count, sheet_count)
             VALUES ($1, $2, 10000, 160, 90, 10, 10, 100, 1)",
        )
        .bind(file)
        .bind(title.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO watch_state (profile_id, title_id, position_ms, played, last_played) VALUES ($1, $2, 1234567, false, now())",
        )
        .bind(profile)
        .bind(title.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    }
    let thumbs = |home: &Value| -> std::collections::HashMap<String, Value> {
        home["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["id"] == "continue")
            .flat_map(|r| r["items"].as_array().unwrap().iter())
            .map(|i| {
                (
                    i["id"].as_str().unwrap().to_owned(),
                    i["art"]["thumb"].clone(),
                )
            })
            .collect()
    };
    let home = t.get("/home").await;
    assert_eq!(thumbs(&home).len(), 2, "{home}");
    assert_eq!(
        thumbs(&home)[&ep.0.to_string()],
        Value::Null,
        "no sheet on disk yet"
    );

    // sheets on disk: 10 x 10 tiles of 160 x 90, tile n all grey 2n
    let sheet = image::RgbImage::from_fn(1600, 900, |x, y| {
        image::Rgb([(((y / 90) * 10 + x / 160) * 2) as u8; 3])
    });
    for title in [ep, w.heat] {
        let file: i64 = sqlx::query_scalar("SELECT file_id FROM trickplay WHERE title_id = $1")
            .bind(title.0)
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
        let dir = t._art_dir.path().join("trickplay").join(file.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        sheet
            .save_with_format(dir.join("sheet-0.jpg"), image::ImageFormat::Jpeg)
            .unwrap();
    }
    let home = t.get("/home").await;
    // 1234.5 s is thumbnail 123, but the manifest has 100: the last one, at 990 s
    let url = format!("/api/v1/titles/{}/frame/990000.jpg", ep.0);
    assert_eq!(thumbs(&home)[&ep.0.to_string()], json!(url), "{home}");
    assert_eq!(
        thumbs(&home)[&w.heat.0.to_string()],
        json!("/api/v1/art/own"),
        "a title with a picture keeps it"
    );

    // the address serves the 160 x 90 tile
    let res = t
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("{url}?token={}", t.token.as_ref().unwrap()))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["content-type"], "image/jpeg");
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let tile = image::load_from_memory(&bytes).unwrap().to_rgb8();
    assert_eq!((tile.width(), tile.height()), (160, 90));
    // thumbnail 99 is grey 198
    let grey = i32::from(tile.get_pixel(80, 45)[0]);
    assert!((grey - 198).abs() <= 6, "grey {grey}");
    assert_eq!(
        t.send("GET", "/titles/999999/frame/0.jpg", None).await,
        StatusCode::NOT_FOUND
    );
    t.finish().await;
}

/// Before a title has previews, its bare Continue watching card shows the frame the server grabbed
/// when the person stopped (the stored one nearest to where they are); once previews exist their
/// frame takes over; a card with a picture, or a finished title, never gets one.
#[tokio::test]
async fn continue_card_shows_the_grabbed_frame_until_there_are_previews() {
    let mut t = t!();
    let w = world(&t).await;
    t.admin().await;
    let profile: i64 = sqlx::query_scalar("SELECT id FROM profiles ORDER BY id LIMIT 1")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    let ep = w.bb_eps[0];
    sqlx::query(
        "UPDATE titles SET metadata = metadata || '{\"thumb\": \"/api/v1/art/own\"}' WHERE id = $1",
    )
    .bind(w.heat.0)
    .execute(t.cat.pool())
    .await
    .unwrap();
    for title in [ep, w.heat] {
        sqlx::query(
            "INSERT INTO watch_state (profile_id, title_id, position_ms, played, last_played) VALUES ($1, $2, 1234567, false, now())",
        )
        .bind(profile)
        .bind(title.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
        // frames grabbed at two places and, for the film, one too
        for (ms, key) in [(600_000, "a".repeat(16)), (1_230_000, "b".repeat(16))] {
            sqlx::query(
                "INSERT INTO resume_frames (title_id, position_ms, art_key) VALUES ($1, $2, $3)",
            )
            .bind(title.0)
            .bind(ms)
            .bind(key)
            .execute(t.cat.pool())
            .await
            .unwrap();
        }
    }
    let thumb_of = |home: &Value, id: TitleId| -> Value {
        home["rows"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["id"] == "continue")
            .flat_map(|r| r["items"].as_array().unwrap().iter())
            .find(|i| i["id"].as_str() == Some(id.0.to_string().as_str()))
            .map(|i| i["art"]["thumb"].clone())
            .unwrap_or_else(|| panic!("no card for {id:?} in {home}"))
    };
    let home = t.get("/home").await;
    assert_eq!(
        thumb_of(&home, ep),
        json!(format!("/api/v1/art/{}", "b".repeat(16))),
        "the frame nearest to where they stopped"
    );
    assert_eq!(
        thumb_of(&home, w.heat),
        json!("/api/v1/art/own"),
        "a title with a picture keeps it"
    );

    // previews arrive: their frame is used, not the grabbed one
    let file: i64 = sqlx::query_scalar("SELECT id FROM files WHERE title_id = $1 LIMIT 1")
        .bind(ep.0)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO trickplay (file_id, title_id, interval_ms, tile_width, tile_height, tile_columns, tile_rows, thumb_count, sheet_count)
         VALUES ($1, $2, 10000, 160, 90, 10, 10, 200, 2)",
    )
    .bind(file)
    .bind(ep.0)
    .execute(t.cat.pool())
    .await
    .unwrap();
    let dir = t._art_dir.path().join("trickplay").join(file.to_string());
    std::fs::create_dir_all(&dir).unwrap();
    image::RgbImage::from_pixel(1600, 900, image::Rgb([40, 40, 40]))
        .save_with_format(dir.join("sheet-1.jpg"), image::ImageFormat::Jpeg)
        .unwrap();
    let home = t.get("/home").await;
    assert_eq!(
        thumb_of(&home, ep),
        json!(format!("/api/v1/titles/{}/frame/1230000.jpg", ep.0)),
        "{home}"
    );

    // a finished title has no resume card, and its stored frames are never offered
    sqlx::query("UPDATE watch_state SET played = true, position_ms = 0 WHERE title_id = $1")
        .bind(ep.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    let home = t.get("/home").await;
    assert!(!home.to_string().contains(&"b".repeat(16)), "{home}");
    t.finish().await;
}

#[tokio::test]
async fn trickplay_and_markers_are_served() {
    let mut t = t!();
    let w = world(&t).await;
    t.admin().await;
    let ep = w.bb_eps[0];
    let uri = format!("/titles/{}/trickplay", ep.0);
    assert_eq!(
        t.send("GET", &uri, None).await,
        StatusCode::NOT_FOUND,
        "none generated yet"
    );

    let file: i64 = sqlx::query_scalar("SELECT id FROM files WHERE title_id = $1")
        .bind(ep.0)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO trickplay (file_id, title_id, interval_ms, tile_width, tile_height, tile_columns, tile_rows, thumb_count, sheet_count)
         VALUES ($1, $2, 10000, 160, 90, 10, 10, 150, 2)",
    )
    .bind(file)
    .bind(ep.0)
    .execute(t.cat.pool())
    .await
    .unwrap();
    let m = t.get(&uri).await;
    assert_eq!(
        (
            m["intervalMs"].clone(),
            m["tileWidth"].clone(),
            m["tileHeight"].clone(),
            m["columns"].clone(),
            m["rows"].clone()
        ),
        (json!(10000), json!(160), json!(90), json!(10), json!(10))
    );
    assert_eq!(
        (m["thumbCount"].clone(), m["sheetCount"].clone()),
        (json!(150), json!(2))
    );
    assert_eq!(
        m["sheetUrl"],
        format!("/api/v1/titles/{}/trickplay/{{n}}.jpg", ep.0)
    );

    // The sheet bytes come from <trickplay dir>/<file id>/sheet-<n>.jpg
    let dir = t._art_dir.path().join("trickplay").join(file.to_string());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("sheet-0.jpg"), [0xFF, 0xD8, 0xFF, 0xD9]).unwrap();
    let res = t
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/v1/titles/{}/trickplay/0.jpg?token={}",
                    ep.0,
                    t.token.as_ref().unwrap()
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["content-type"], "image/jpeg");
    assert_eq!(
        res.into_body().collect().await.unwrap().to_bytes().as_ref(),
        [0xFF, 0xD8, 0xFF, 0xD9]
    );
    assert_eq!(
        t.send("GET", &format!("/titles/{}/trickplay/1.jpg", ep.0), None)
            .await,
        StatusCode::NOT_FOUND,
        "sheet file missing"
    );
    assert_eq!(
        t.send("GET", &format!("/titles/{}/trickplay/2.jpg", ep.0), None)
            .await,
        StatusCode::NOT_FOUND,
        "beyond sheetCount"
    );
    assert_eq!(
        t.send(
            "GET",
            &format!("/titles/{}/trickplay/..%2Fx.jpg", ep.0),
            None
        )
        .await,
        StatusCode::NOT_FOUND
    );

    // Markers ride along in the play session.
    assert!(
        t.call("POST", &format!("/titles/{}/play", ep.0), None)
            .await
            .1
            .get("markers")
            .is_none(),
        "none detected: field absent"
    );
    sqlx::query("UPDATE files SET duration_ms = 2955000 WHERE title_id = $1")
        .bind(ep.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    sqlx::query("INSERT INTO media_markers (title_id, intro_start_ms, intro_end_ms, credits_start_ms) VALUES ($1, 12000, 95000, 2700000)").bind(ep.0).execute(t.cat.pool()).await.unwrap();
    let (s, p) = t
        .call("POST", &format!("/titles/{}/play", ep.0), None)
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(
        p["markers"],
        json!({"introStartMs": 12000, "introEndMs": 95000, "creditsStartMs": 2700000})
    );
    assert_eq!(p["trickplay"]["thumbCount"], 150);
    assert_eq!(
        t.get(&format!("/titles/{}/markers", ep.0)).await["creditsStartMs"],
        2700000
    );
    // positions found in a file of another length (another release, cut differently) are not
    // given for this one; the same length, or not knowing, still gets them
    sqlx::query("UPDATE media_markers SET file_duration_ms = 2955000 - 88000 WHERE title_id = $1")
        .bind(ep.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    assert!(
        t.call("POST", &format!("/titles/{}/play", ep.0), None)
            .await
            .1
            .get("markers")
            .is_none(),
        "found in a shorter file: not this one's"
    );
    sqlx::query("UPDATE media_markers SET file_duration_ms = 2955000 + 1000 WHERE title_id = $1")
        .bind(ep.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(
        t.call("POST", &format!("/titles/{}/play", ep.0), None)
            .await
            .1["markers"]["introEndMs"],
        95000,
        "a second's difference is the same cut"
    );
    sqlx::query("UPDATE media_markers SET file_duration_ms = NULL WHERE title_id = $1")
        .bind(ep.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    // credits only is still a marker
    sqlx::query(
        "UPDATE media_markers SET intro_start_ms = NULL, intro_end_ms = NULL WHERE title_id = $1",
    )
    .bind(ep.0)
    .execute(t.cat.pool())
    .await
    .unwrap();
    let p = t
        .call("POST", &format!("/titles/{}/play", ep.0), None)
        .await
        .1;
    assert_eq!(p["markers"], json!({"creditsStartMs": 2700000}));
    // credits that start 15 minutes into a 49 minute file (an act break taken for them by an
    // older detection) are not given; the intro stays
    sqlx::query("UPDATE media_markers SET credits_start_ms = 900000 WHERE title_id = $1")
        .bind(ep.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    let p = t
        .call("POST", &format!("/titles/{}/play", ep.0), None)
        .await
        .1;
    assert!(p.get("markers").is_none(), "credits only, and wrong: {p}");
    assert_eq!(
        t.get(&format!("/titles/{}/markers", ep.0)).await,
        json!(null)
    );
    sqlx::query(
        "UPDATE media_markers SET intro_start_ms = 12000, intro_end_ms = 95000 WHERE title_id = $1",
    )
    .bind(ep.0)
    .execute(t.cat.pool())
    .await
    .unwrap();
    let p = t
        .call("POST", &format!("/titles/{}/play", ep.0), None)
        .await
        .1;
    assert_eq!(
        p["markers"],
        json!({"introStartMs": 12000, "introEndMs": 95000})
    );
    sqlx::query("UPDATE media_markers SET intro_start_ms = NULL, intro_end_ms = NULL, credits_start_ms = 2700000 WHERE title_id = $1")
        .bind(ep.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    // an all-null row means "nothing found"
    sqlx::query("UPDATE media_markers SET credits_start_ms = NULL WHERE title_id = $1")
        .bind(ep.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    assert!(t
        .call("POST", &format!("/titles/{}/play", ep.0), None)
        .await
        .1
        .get("markers")
        .is_none());
    t.finish().await;
}

#[tokio::test]
async fn films_are_picked_for_credits_detection_and_chapters_give_markers() {
    let mut t = t!();
    let w = world(&t).await;
    t.admin().await;
    let pool = &t.cat.pool().clone();
    let file_of = |title: TitleId| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT id FROM files WHERE title_id = $1")
                .bind(title.0)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    // no film has an index yet: nothing to look at
    assert_eq!(
        tachyon_api::next_film_for_markers(pool, &[]).await.unwrap(),
        None
    );
    let heat_file = file_of(w.heat).await;
    let alien_file = file_of(w.alien).await;
    for f in [heat_file, alien_file] {
        sqlx::query("INSERT INTO index_entries (file_id, kind, bytes, location) VALUES ($1, 'open_index', 10, 'x')")
            .bind(f)
            .execute(pool)
            .await
            .unwrap();
    }
    // an indexed film, newest first (Alien was added after Heat); episodes are never offered
    let (title, file, source, path, duration) = tachyon_api::next_film_for_markers(pool, &[])
        .await
        .unwrap()
        .expect("an indexed film");
    assert_eq!((title, file), (w.alien.0, alien_file));
    assert_eq!(source, "webdav");
    assert!(path.contains("Alien"));
    assert_eq!(duration, 6_000_000);
    // the one that failed is skipped for now
    assert_eq!(
        tachyon_api::next_film_for_markers(pool, &[w.alien.0])
            .await
            .unwrap()
            .map(|f| f.0),
        Some(w.heat.0)
    );
    // too short to have credits worth skipping
    sqlx::query("UPDATE files SET duration_ms = 600000 WHERE id = $1")
        .bind(heat_file)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(
        tachyon_api::next_film_for_markers(pool, &[w.alien.0])
            .await
            .unwrap(),
        None
    );
    // looked at (even with nothing found): not again
    sqlx::query("INSERT INTO media_markers (title_id, source) VALUES ($1, 'black')")
        .bind(w.alien.0)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(
        tachyon_api::next_film_for_markers(pool, &[]).await.unwrap(),
        None
    );

    // a film's chapters give its markers in the play session, and read back as chapters
    for (i, (s, e, name)) in [
        (0, 60_000, "Opening"),
        (60_000, 5_000_000, "Chapter 2"),
        (5_000_000, 6_000_000, "End Credits"),
    ]
    .iter()
    .enumerate()
    {
        sqlx::query("INSERT INTO file_chapters (file_id, idx, start_ms, end_ms, title) VALUES ($1, $2, $3, $4, $5)")
            .bind(alien_file)
            .bind(i as i32)
            .bind(*s as i64)
            .bind(*e as i64)
            .bind(*name)
            .execute(pool)
            .await
            .unwrap();
    }
    let chapters = tachyon_api::chapters_of_file(pool, alien_file)
        .await
        .unwrap();
    assert_eq!(chapters.len(), 3);
    let p = t
        .call("POST", &format!("/titles/{}/play", w.alien.0), None)
        .await
        .1;
    assert_eq!(
        p["markers"],
        json!({"introStartMs": 0, "introEndMs": 60000, "creditsStartMs": 5000000}),
        "the empty row says nothing was detected; the chapters fill it in"
    );
    // detection and chapters together: what was detected wins, the chapters fill the gap
    sqlx::query("UPDATE media_markers SET credits_start_ms = 5400000 WHERE title_id = $1")
        .bind(w.alien.0)
        .execute(pool)
        .await
        .unwrap();
    let p = t
        .call("POST", &format!("/titles/{}/play", w.alien.0), None)
        .await
        .1;
    assert_eq!(
        p["markers"],
        json!({"introStartMs": 0, "introEndMs": 60000, "creditsStartMs": 5400000})
    );
    t.finish().await;
}

#[tokio::test]
async fn the_analysis_backlog_counts_what_each_job_would_pick() {
    let mut t = t!();
    let w = world(&t).await;
    t.admin().await;
    let pool = &t.cat.pool().clone();
    let file_of = |title: TitleId| {
        let pool = pool.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT id FROM files WHERE title_id = $1")
                .bind(title.0)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    let index = |file: i64| {
        let pool = pool.clone();
        async move {
            sqlx::query("INSERT INTO index_entries (file_id, kind, bytes, location) VALUES ($1, 'open_index', 10, 'x')")
                .bind(file)
                .execute(&pool)
                .await
                .unwrap();
        }
    };
    let count = || tachyon_api::analysis_backlog(pool);
    let b = |trickplay, markers_episodes, markers_films, loudness| tachyon_api::AnalysisBacklog {
        trickplay,
        markers_episodes,
        markers_films,
        loudness,
    };
    // nothing is indexed yet: nothing is waiting (the jobs only touch indexed files)
    assert_eq!(count().await.unwrap(), b(0, 0, 0, 0));

    // two indexed films
    let (heat, alien) = (file_of(w.heat).await, file_of(w.alien).await);
    index(heat).await;
    index(alien).await;
    assert_eq!(count().await.unwrap(), b(2, 0, 2, 2));
    // both episodes of one season indexed: the season is worth analysing (two readable episodes)
    let eps = [file_of(w.bb_eps[0]).await, file_of(w.bb_eps[1]).await];
    index(eps[0]).await;
    assert_eq!(
        count().await.unwrap(),
        b(3, 0, 2, 3),
        "one readable episode is not enough for a season"
    );
    index(eps[1]).await;
    assert_eq!(count().await.unwrap(), b(4, 2, 2, 4));
    // an episode with markers is no longer waiting; the other still is (the season has two)
    sqlx::query("INSERT INTO media_markers (title_id, source) VALUES ($1, 'audio')")
        .bind(w.bb_eps[0].0)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(count().await.unwrap(), b(4, 1, 2, 4));
    // a film too short for credits, and one already looked at
    sqlx::query("UPDATE files SET duration_ms = 600000 WHERE id = $1")
        .bind(heat)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO media_markers (title_id, source) VALUES ($1, 'black')")
        .bind(w.alien.0)
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(count().await.unwrap(), b(4, 1, 0, 4));
    // thumbnails: done, or failed lately (not again for a week), or failed long ago (again)
    for (file, title, status, days) in [
        (heat, w.heat.0, "ready", 0),
        (alien, w.alien.0, "failed", 1),
        (eps[0], w.bb_eps[0].0, "failed", 8),
    ] {
        sqlx::query("INSERT INTO trickplay (file_id, title_id, status, interval_ms, tile_width, tile_height, tile_columns, tile_rows, thumb_count, sheet_count, created_at) VALUES ($1, $2, $3, 10000, 160, 90, 10, 10, 100, 1, now() - make_interval(days => $4))")
            .bind(file)
            .bind(title)
            .bind(status)
            .bind(days)
            .execute(pool)
            .await
            .unwrap();
    }
    assert_eq!(count().await.unwrap(), b(2, 1, 0, 4));
    // loudness: measured, or failed lately, or failed long ago
    for (file, error, days) in [
        (heat, None, 0),
        (alien, Some("no audio"), 1),
        (eps[0], Some("no audio"), 8),
    ] {
        sqlx::query("INSERT INTO file_loudness (file_id, integrated_lufs, error, measured_at) VALUES ($1, -23, $2, now() - make_interval(days => $3))")
            .bind(file)
            .bind(error)
            .bind(days)
            .execute(pool)
            .await
            .unwrap();
    }
    assert_eq!(count().await.unwrap(), b(2, 1, 0, 2));
    // a file that is gone is not waiting
    sqlx::query("UPDATE files SET state = 'missing' WHERE id = $1")
        .bind(eps[1])
        .execute(pool)
        .await
        .unwrap();
    assert_eq!(count().await.unwrap(), b(1, 0, 0, 1));
    t.finish().await;
}
