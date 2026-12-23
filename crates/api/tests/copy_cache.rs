//! The automatic local cache's candidates: scored from Continue watching, what is playing now,
//! watchlists, recent arrivals and Discover, with reasons in plain words, against a real Postgres
//! (`TACHYON_TEST_DATABASE_URL`; skipped with a note when unset or unreachable).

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
            "tachyon_cache_{}_{}",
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

    async fn call_as(
        &self,
        token: &str,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if !token.is_empty() {
            req = req.header("authorization", format!("Bearer {token}"));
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

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        self.call_as(&self.token, method, path, body).await
    }
}

use chrono::{DateTime, Duration, Utc};
use tachyon_api::copy_cache::{self, Options, Signal};

/// A moment in the simulated clock: the tests never read the real one.
fn day(n: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(1_800_000_000 + n * 86_400, 0).unwrap()
}

struct World {
    joe: i64,
    sam: i64,
    lost: Vec<TitleId>,
    dark: Vec<TitleId>,
    heat: TitleId,
    alien: TitleId,
    #[allow(dead_code)]
    local_episode: TitleId,
    library: LibraryId,
    dav: SourceId,
}

async fn show(c: &Catalog, lib: LibraryId, dav: SourceId, name: &str, eps: usize) -> Vec<TitleId> {
    let show = c
        .upsert_show(&NewTitle {
            library_id: Some(lib),
            year: Some(2004),
            ..NewTitle::new(name)
        })
        .await
        .unwrap();
    let season = c
        .upsert_season(
            show,
            1,
            &NewTitle {
                library_id: Some(lib),
                ..NewTitle::new("")
            },
        )
        .await
        .unwrap();
    let mut out = Vec::new();
    for n in 1..=eps {
        let e = c
            .upsert_episode(
                season,
                n as i32,
                &NewTitle {
                    library_id: Some(lib),
                    ..NewTitle::new(format!("Chapter {n}"))
                },
            )
            .await
            .unwrap();
        let f = c
            .upsert_file(
                dav,
                &format!("{name}/S01E{n:02}.mkv"),
                1_000_000_000,
                None,
                None,
                &json!({}),
            )
            .await
            .unwrap();
        c.attach_file_to_title(f, e).await.unwrap();
        out.push(e);
    }
    out
}

async fn movie(c: &Catalog, lib: LibraryId, dav: SourceId, name: &str) -> TitleId {
    let m = c
        .upsert_movie(&NewTitle {
            library_id: Some(lib),
            year: Some(1995),
            ..NewTitle::new(name)
        })
        .await
        .unwrap();
    let f = c
        .upsert_file(
            dav,
            &format!("{name}.mkv"),
            4_000_000_000,
            None,
            None,
            &json!({}),
        )
        .await
        .unwrap();
    c.attach_file_to_title(f, m).await.unwrap();
    m
}

async fn world(t: &T) -> World {
    let c = &t.cat;
    let pool = c.pool();
    c.upsert_source(
        "disk",
        SourceKind::Local,
        &json!({"root": "/tmp/tachyon-cache-test"}),
    )
    .await
    .unwrap();
    let dav = c
        .upsert_source("dav", SourceKind::Http, &json!({}))
        .await
        .unwrap();
    let lib = c
        .upsert_library("Mixed", LibraryKind::Mixed, &json!({}))
        .await
        .unwrap();
    let lost = show(c, lib, dav, "Lost", 6).await;
    let dark = show(c, lib, dav, "Dark", 3).await;
    let heat = movie(c, lib, dav, "Heat").await;
    let alien = movie(c, lib, dav, "Alien").await;
    // Joe is the first profile; Sam another
    let joe: i64 = sqlx::query_scalar("SELECT id FROM profiles ORDER BY id LIMIT 1")
        .fetch_one(pool)
        .await
        .unwrap();
    let user: i64 = sqlx::query_scalar("SELECT user_id FROM profiles WHERE id = $1")
        .bind(joe)
        .fetch_one(pool)
        .await
        .unwrap();
    let sam: i64 =
        sqlx::query_scalar("INSERT INTO profiles (user_id, name) VALUES ($1, 'Sam') RETURNING id")
            .bind(user)
            .fetch_one(pool)
            .await
            .unwrap();
    sqlx::query("UPDATE profiles SET name = 'Joe' WHERE id = $1")
        .bind(joe)
        .execute(pool)
        .await
        .unwrap();
    // an episode that also exists on the local disk (so it needs no copy)
    let local_episode = lost[4];
    let disk: i64 = sqlx::query_scalar("SELECT id FROM sources WHERE name = 'disk'")
        .fetch_one(pool)
        .await
        .unwrap();
    let f = c
        .upsert_file(
            SourceId(disk),
            "Lost/S01E05.mkv",
            1_000_000_000,
            None,
            None,
            &json!({}),
        )
        .await
        .unwrap();
    c.attach_file_to_title(f, local_episode).await.unwrap();
    World {
        joe,
        sam,
        lost,
        dark,
        heat,
        alien,
        local_episode,
        library: lib,
        dav,
    }
}

async fn watched(t: &T, profile: i64, title: TitleId, played: bool, pos: i64, when: DateTime<Utc>) {
    sqlx::query(
        "INSERT INTO watch_state (profile_id, title_id, position_ms, played, play_count, last_played, updated_at)
         VALUES ($1, $2, $3, $4, 1, $5, $5)",
    )
    .bind(profile)
    .bind(title.0)
    .bind(pos)
    .bind(played)
    .bind(when)
    .execute(t.cat.pool())
    .await
    .unwrap();
}

async fn list(t: &T, now: DateTime<Utc>) -> Vec<copy_cache::Candidate> {
    copy_cache::candidates(t.cat.pool(), now, &Options::default())
        .await
        .unwrap()
}

#[tokio::test]
async fn candidates_are_scored_from_what_people_watch_and_list() {
    let Some(t) = T::new().await else { return };
    let w = world(&t).await;
    let now = day(10);
    // Joe finished Lost 1 and 2 yesterday
    watched(&t, w.joe, w.lost[0], true, 0, day(8)).await;
    watched(&t, w.joe, w.lost[1], true, 0, day(9)).await;
    // the movie is on both watchlists, the other film on Sam's, but Sam has seen it
    for (p, m) in [(w.joe, w.heat), (w.sam, w.heat), (w.sam, w.alien)] {
        sqlx::query("INSERT INTO user_watchlist (profile_id, title_id) VALUES ($1, $2)")
            .bind(p)
            .bind(m.0)
            .execute(t.cat.pool())
            .await
            .unwrap();
    }
    watched(&t, w.sam, w.alien, true, 0, day(1)).await;
    // Sam lists Dark and has not started it
    sqlx::query("INSERT INTO user_watchlist (profile_id, title_id) VALUES ($1, (SELECT parent_id FROM titles WHERE id = (SELECT parent_id FROM titles WHERE id = $2)))")
        .bind(w.sam)
        .bind(w.dark[0].0)
        .execute(t.cat.pool())
        .await
        .unwrap();

    let c = list(&t, now).await;
    let by = |id: TitleId| c.iter().find(|c| c.title_id == id.0);
    // next up for Joe: episodes 3, 4 and 5, nearest first
    let (e3, e4, e5, e6) = (
        by(w.lost[2]).unwrap(),
        by(w.lost[3]).unwrap(),
        by(w.lost[4]).unwrap(),
        by(w.lost[5]),
    );
    assert_eq!(e3.reason, "Next up for Joe");
    assert!(e3.score > e4.score && e4.score > e5.score);
    assert!(e6.is_none(), "only three ahead");
    assert!(
        by(w.lost[0]).is_none() && by(w.lost[1]).is_none(),
        "watched episodes are not wanted"
    );
    // the one that is also on the local disk is flagged, the others are not
    assert!(e5.already_local && !e3.already_local);
    // both profiles list Heat; the film Sam finished is not wanted
    let heat = by(w.heat).unwrap();
    assert_eq!(heat.reason, "On 2 watchlists");
    assert_eq!(heat.signal, Signal::Watchlist);
    assert!(by(w.alien).is_none());
    // Dark, listed but not started: its first two episodes
    let d1 = by(w.dark[0]).unwrap();
    assert_eq!(d1.reason, "On Sam's watchlist");
    assert!(by(w.dark[1]).is_some() && by(w.dark[2]).is_none());
    // best first
    assert!(c.windows(2).all(|p| p[0].score >= p[1].score));
    assert!(
        e3.score > heat.score && heat.score > d1.score,
        "next up beats a shared watchlist beats a lone one"
    );

    // a month on with nobody touching Lost: no longer next up (watchlists stay)
    let later = list(&t, day(45)).await;
    assert!(
        later
            .iter()
            .all(|c| !w.lost.iter().any(|l| l.0 == c.title_id)),
        "{later:?}"
    );
    assert!(later.iter().any(|c| c.title_id == w.heat.0));
    // the setting decides how long
    let long = copy_cache::candidates(
        t.cat.pool(),
        day(45),
        &Options {
            stale_days: 90,
            ..Options::default()
        },
    )
    .await
    .unwrap();
    assert!(long.iter().any(|c| c.title_id == w.lost[2].0));
    t.finish().await;
}

#[tokio::test]
async fn what_is_playing_now_and_the_rest_of_its_season_score_highest() {
    let Some(t) = T::new().await else { return };
    let w = world(&t).await;
    let now = day(10) + Duration::hours(3);
    // Sam is 20 minutes into Dark episode 1, position saved 2 minutes ago
    watched(
        &t,
        w.sam,
        w.dark[0],
        false,
        1_200_000,
        now - Duration::minutes(2),
    )
    .await;
    // Joe, mid Lost episode 2 hours ago: next up, not playing
    watched(
        &t,
        w.joe,
        w.lost[0],
        false,
        900_000,
        now - Duration::hours(2),
    )
    .await;
    let c = list(&t, now).await;
    let by = |id: TitleId| c.iter().find(|c| c.title_id == id.0).unwrap();
    assert_eq!(by(w.dark[0]).reason, "Playing now");
    assert!(by(w.dark[0]).playing && by(w.dark[1]).playing && by(w.dark[2]).playing);
    assert!(!by(w.lost[0]).playing);
    assert_eq!(by(w.lost[0]).reason, "Next up for Joe");
    assert_eq!(c[0].title_id, w.dark[0].0, "playing now first");
    assert!(by(w.dark[2]).score > by(w.lost[0]).score);
    // an hour later it is only next up
    let later = list(&t, now + Duration::hours(1)).await;
    assert!(later.iter().all(|c| !c.playing));
    t.finish().await;
}

#[tokio::test]
async fn refreshing_gives_cached_copies_their_reason_and_leaves_kept_ones_alone() {
    let Some(t) = T::new().await else { return };
    let w = world(&t).await;
    watched(&t, w.joe, w.lost[0], true, 0, day(9)).await;
    let now = day(10);
    for (file, title, kind) in [(9001i64, w.lost[1], "cached"), (9002, w.lost[2], "kept")] {
        sqlx::query("INSERT INTO local_copies (dest_file_id, title_id, kind, reason, score, wanted_at) VALUES ($1, $2, $3, 'old', 1, $4)")
            .bind(file)
            .bind(title.0)
            .bind(kind)
            .bind(day(0))
            .execute(t.cat.pool())
            .await
            .unwrap();
    }
    let c = list(&t, now).await;
    let n = copy_cache::refresh_copies(t.cat.pool(), &c, now)
        .await
        .unwrap();
    assert_eq!(n, 1, "only the cached copy");
    let rows: Vec<(i64, String, f32, DateTime<Utc>)> = sqlx::query_as(
        "SELECT dest_file_id, reason, score, wanted_at FROM local_copies ORDER BY 1",
    )
    .fetch_all(t.cat.pool())
    .await
    .unwrap();
    assert_eq!(rows[0].1, "Next up for Joe");
    assert!(rows[0].2 > 50.0);
    assert_eq!(rows[0].3, now);
    assert_eq!(
        (rows[1].1.as_str(), rows[1].2, rows[1].3),
        ("old", 1.0, day(0))
    );
    t.finish().await;
}

#[tokio::test]
async fn discover_picks_are_read_for_profiles_that_watch() {
    let Some(t) = T::new().await else { return };
    let w = world(&t).await;
    watched(&t, w.joe, w.lost[0], true, 0, day(9)).await;
    // a film nobody listed or watched, with a poster so Discover knows it
    let ronin = movie(&t.cat, w.library, w.dav, "Ronin").await;
    sqlx::query("UPDATE titles SET metadata = jsonb_build_object('poster', '/p.jpg', 'rating', 7.8) WHERE kind IN ('movie', 'show')")
        .execute(t.cat.pool())
        .await
        .unwrap();
    tachyon_api::discover::forget_universe();
    let c = list(&t, day(10)).await;
    let picks: Vec<_> = c
        .iter()
        .filter(|c| c.signal == Signal::Recommended)
        .collect();
    assert!(
        picks
            .iter()
            .any(|c| c.title_id == ronin.0 && c.reason == "Recommended for Joe"),
        "{c:?}"
    );
    assert!(
        picks.iter().all(|c| c.title_id != w.lost[0].0),
        "nothing already watched"
    );
    assert!(
        picks
            .iter()
            .all(|c| c.score <= copy_cache::RECOMMENDED + 4.0 * 2.0),
        "the weakest signal"
    );
    // and can be switched off
    let off = copy_cache::candidates(
        t.cat.pool(),
        day(10),
        &Options {
            recommended_per_profile: 0,
            ..Options::default()
        },
    )
    .await
    .unwrap();
    assert!(off.iter().all(|c| c.signal != Signal::Recommended));
    t.finish().await;
}
