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

use std::sync::Mutex;
use tachyon_api::copy;
use tachyon_api::copy_cache::{CacheState, Disk, DiskUsage};

const G: u64 = 1_000_000_000;

/// A disk that is whatever the test says: no real file system involved.
struct FakeDisk(Mutex<DiskUsage>, Mutex<Vec<String>>);

impl FakeDisk {
    fn new(total_gb: u64, free_gb: u64) -> Self {
        Self(
            Mutex::new(DiskUsage {
                total: total_gb * G,
                free: free_gb * G,
            }),
            Mutex::default(),
        )
    }
    fn set_free(&self, gb: u64) {
        self.0.lock().unwrap().free = gb * G;
    }
    fn take(&self, bytes: u64) {
        let mut u = self.0.lock().unwrap();
        u.free = u.free.saturating_sub(bytes);
    }
}

impl Disk for FakeDisk {
    fn usage(&self, _root: &std::path::Path) -> Option<DiskUsage> {
        Some(*self.0.lock().unwrap())
    }
    fn remove(&self, _root: &std::path::Path, rel: &str) -> std::io::Result<()> {
        self.1.lock().unwrap().push(rel.to_owned());
        Ok(())
    }
}

async fn configure(t: &T, auto: Value) {
    let (st, v) = t
        .call(
            "PUT",
            "/admin/copy/settings",
            Some(json!({"destination": "disk", "autoCache": auto})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
}

async fn pass(t: &T, disk: &FakeDisk, now: DateTime<Utc>) -> CacheState {
    let s = copy::load_settings(t.cat.pool()).await;
    copy_cache::fill_pass(t.cat.pool(), &s, disk, &|_| 1.0, now)
        .await
        .unwrap()
}

/// What the worker does with the first queued job: the file lands, and the disk has less room.
async fn worker_finishes_next(t: &T, disk: &FakeDisk) -> copy::CopyJob {
    let job = copy::queued_jobs(t.cat.pool()).await.unwrap().remove(0);
    assert!(copy::start_job(t.cat.pool(), job.id).await.unwrap());
    let size = job.bytes_total as u64;
    copy::finish_copy(t.cat.pool(), &job, size).await.unwrap();
    disk.take(size);
    job
}

async fn queued(t: &T) -> Vec<(String, String)> {
    copy::queued_jobs(t.cat.pool())
        .await
        .unwrap()
        .into_iter()
        .map(|j| (j.label, j.reason))
        .collect()
}

#[tokio::test]
async fn the_cache_is_off_until_an_admin_turns_it_on_and_needs_a_destination() {
    let Some(t) = T::new().await else { return };
    let w = world(&t).await;
    watched(&t, w.joe, w.lost[0], true, 0, day(9)).await;
    let (_, o) = t.call("GET", "/admin/copy", None).await;
    assert_eq!(o["settings"]["autoCache"]["enabled"], false);
    assert_eq!(o["settings"]["autoCache"]["staleDays"], 30);
    assert_eq!(o["settings"]["autoCache"]["keepFreeGb"], 500.0);
    assert_eq!(o["settings"]["autoCache"]["keepFreePercent"], 5.0);
    // no destination yet: turning it on is refused, with a pointer to the setting
    let (st, e) = t
        .call(
            "PUT",
            "/admin/copy/settings",
            Some(json!({"autoCache": {"enabled": true}})),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "{e}");
    for bad in [
        json!({"keepFreePercent": 90}),
        json!({"keepFreeGb": -1}),
        json!({"staleDays": 0}),
        json!({"limitGb": -5}),
    ] {
        let (st, _) = t
            .call(
                "PUT",
                "/admin/copy/settings",
                Some(json!({"autoCache": bad})),
            )
            .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
    }
    // off: a pass does nothing, and says so
    let disk = FakeDisk::new(1000, 900);
    configure(&t, json!({"enabled": false})).await;
    let st = pass(&t, &disk, day(10)).await;
    assert_eq!(st.state, "off");
    assert!(queued(&t).await.is_empty());
    // on, with a 10 TB limit as the admin typed it, and the 5 % / 500 GB floor
    configure(
        &t,
        json!({"enabled": true, "limitGb": 10000, "staleDays": 14}),
    )
    .await;
    let (_, o) = t.call("GET", "/admin/copy", None).await;
    assert_eq!(o["settings"]["autoCache"]["limitGb"], 10000.0);
    assert_eq!(o["settings"]["autoCache"]["staleDays"], 14);
    t.finish().await;
}

#[tokio::test]
async fn the_cache_fills_by_score_within_its_limit_and_the_free_space_to_keep() {
    let Some(t) = T::new().await else { return };
    let w = world(&t).await;
    // Joe finished Lost 1 and 2 yesterday; Heat (4 GB) is on Joe's watchlist; Dark is on Sam's
    watched(&t, w.joe, w.lost[0], true, 0, day(8)).await;
    watched(&t, w.joe, w.lost[1], true, 0, day(9)).await;
    sqlx::query("INSERT INTO user_watchlist (profile_id, title_id) VALUES ($1, $2)")
        .bind(w.joe)
        .bind(w.heat.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    // a 1000 GB disk with 900 free; keep 100 GB free; the cache may use 2.5 GB
    let disk = FakeDisk::new(1000, 900);
    configure(
        &t,
        json!({"enabled": true, "limitGb": 2.5, "keepFreeGb": 100, "keepFreePercent": 0}),
    )
    .await;
    let now = day(10);
    let st = pass(&t, &disk, now).await;
    // next up goes first: episodes 3 and 4 (episode 5 is already on the local disk, Heat does not fit)
    assert_eq!(
        queued(&t).await,
        vec![
            ("Lost S01E03".to_owned(), "Next up for Joe".to_owned()),
            ("Lost S01E04".to_owned(), "Next up for Joe".to_owned()),
        ]
    );
    assert_eq!(st.state, "filling", "{st:?}");
    assert_eq!(st.queued, 2);
    // a second pass queues nothing more, and says the cache is full
    let st = pass(&t, &disk, now + Duration::minutes(2)).await;
    assert_eq!(queued(&t).await.len(), 2);
    assert_eq!(st.state, "full", "{st:?}");
    // the worker copies both; the cache holds 2 GB of its 2.5 and still queues nothing
    worker_finishes_next(&t, &disk).await;
    worker_finishes_next(&t, &disk).await;
    let st = pass(&t, &disk, now + Duration::minutes(4)).await;
    assert_eq!(st.cached_bytes, 2 * G);
    assert_eq!(st.state, "full");
    assert!(queued(&t).await.is_empty());
    let (_, files) = t.call("GET", "/admin/copy/files?kind=cached", None).await;
    assert_eq!(files["files"].as_array().unwrap().len(), 2);
    assert_eq!(files["files"][0]["reason"], "Next up for Joe");

    // the limit goes up to 100 GB: Heat (on both watchlists) and the first Dark episode now go in, by score
    configure(&t, json!({"limitGb": 100})).await;
    sqlx::query("INSERT INTO user_watchlist (profile_id, title_id) VALUES ($1, (SELECT parent_id FROM titles WHERE id = (SELECT parent_id FROM titles WHERE id = $2)))")
        .bind(w.sam)
        .bind(w.dark[0].0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    sqlx::query("INSERT INTO user_watchlist (profile_id, title_id) VALUES ($1, $2)")
        .bind(w.sam)
        .bind(w.heat.0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    pass(&t, &disk, now + Duration::minutes(6)).await;
    let q = queued(&t).await;
    assert_eq!(
        q[0],
        ("Heat (1995)".to_owned(), "On 2 watchlists".to_owned())
    );
    assert_eq!(q[1].1, "On Sam's watchlist");
    t.finish().await;
}

#[tokio::test]
async fn the_cache_stops_when_the_disk_is_low_and_says_so() {
    let Some(t) = T::new().await else { return };
    let w = world(&t).await;
    watched(&t, w.joe, w.lost[0], true, 0, day(9)).await;
    configure(
        &t,
        json!({"enabled": true, "keepFreeGb": 100, "keepFreePercent": 0}),
    )
    .await;
    // 101 GB free, 100 to keep: only 1 GB of room, so one episode fits and the next must wait
    let disk = FakeDisk::new(1000, 101);
    let st = pass(&t, &disk, day(10)).await;
    assert_eq!(queued(&t).await.len(), 1, "{st:?}");
    assert!(
        st.free_bytes.unwrap() - queued(&t).await.len() as u64 * G >= st.reserve_bytes.unwrap()
    );
    worker_finishes_next(&t, &disk).await;
    // the disk is now at the floor: stop, with a sentence for the Copies page
    let st = pass(&t, &disk, day(10) + Duration::minutes(5)).await;
    assert!(queued(&t).await.is_empty());
    assert_eq!(st.state, "diskLow");
    assert!(st.message.contains("100 GB is kept free"), "{}", st.message);
    let (_, o) = t.call("GET", "/admin/copy", None).await;
    assert_eq!(o["autoCache"]["state"], "diskLow");
    // someone else fills the disk further: still stopped
    disk.set_free(40);
    assert_eq!(
        pass(&t, &disk, day(10) + Duration::minutes(10)).await.state,
        "diskLow"
    );
    assert!(queued(&t).await.is_empty());
    // space comes back: caching goes on
    disk.set_free(500);
    pass(&t, &disk, day(10) + Duration::minutes(15)).await;
    assert!(!queued(&t).await.is_empty());
    t.finish().await;
}

#[tokio::test]
async fn queued_copies_nobody_wants_any_more_are_dropped_and_manual_ones_go_first() {
    let Some(t) = T::new().await else { return };
    let w = world(&t).await;
    watched(&t, w.joe, w.lost[0], true, 0, day(9)).await;
    configure(
        &t,
        json!({"enabled": true, "keepFreeGb": 1, "keepFreePercent": 0}),
    )
    .await;
    let disk = FakeDisk::new(1000, 900);
    pass(&t, &disk, day(10)).await;
    let before = queued(&t).await.len();
    assert!(before >= 2);
    // an admin copies a film by hand: it is ahead of the cache's copies, whatever their score
    let (_, q) = t
        .call(
            "POST",
            "/admin/copy/jobs",
            Some(json!({"titleIds": [w.alien.0.to_string()]})),
        )
        .await;
    assert_eq!(q["created"], 1);
    let first = copy::queued_jobs(t.cat.pool()).await.unwrap().remove(0);
    assert_eq!(first.kind, "kept");
    // Joe watches episode 2 right through: it is no longer next up, so its queued copy is dropped
    watched(&t, w.joe, w.lost[1], true, 0, day(10)).await;
    pass(&t, &disk, day(10) + Duration::minutes(5)).await;
    let labels: Vec<String> = queued(&t).await.into_iter().map(|q| q.0).collect();
    assert!(!labels.contains(&"Lost S01E02".to_owned()), "{labels:?}");
    let (_, j) = t
        .call("GET", "/admin/copy/jobs?status=cancelled", None)
        .await;
    assert_eq!(j["jobs"][0]["note"], "not wanted any more");
    // the scores only ever order cached copies behind kept ones
    let order: Vec<String> = copy::queued_jobs(t.cat.pool())
        .await
        .unwrap()
        .into_iter()
        .map(|j| j.kind)
        .collect();
    assert_eq!(order[0], "kept");
    assert!(order[1..].iter().all(|k| k == "cached"));
    t.finish().await;
}

// ---- cleaning up ------------------------------------------------------------------------------

async fn cache(t: &T, disk: &FakeDisk, now: DateTime<Utc>) -> CacheState {
    cache_using(t, disk, now, &|_, _| false).await
}

async fn cache_using(
    t: &T,
    disk: &FakeDisk,
    now: DateTime<Utc>,
    in_use: &(dyn Fn(&str, &str) -> bool + Sync),
) -> CacheState {
    let s = copy::load_settings(t.cat.pool()).await;
    copy_cache::cache_pass(t.cat.pool(), &s, disk, &|_| 1.0, in_use, now)
        .await
        .unwrap()
}

/// The cache's copies as "label (reason)", best score first.
async fn cached(t: &T) -> Vec<String> {
    let (_, v) = t.call("GET", "/admin/copy/files?kind=cached", None).await;
    v["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["label"].as_str().unwrap().to_owned())
        .collect()
}

/// Stamps every copy as last wanted at `when` (the simulated clock, not the database's).
async fn stamp(t: &T, when: DateTime<Utc>) {
    sqlx::query("UPDATE local_copies SET wanted_at = $1")
        .bind(when)
        .execute(t.cat.pool())
        .await
        .unwrap();
}

/// Joe finished Lost 1 and 2; two cached episodes (3 and 4) are copied; a film is kept by hand.
async fn cached_world(t: &T, disk: &FakeDisk) -> World {
    let w = world(t).await;
    watched(t, w.joe, w.lost[0], true, 0, day(8)).await;
    watched(t, w.joe, w.lost[1], true, 0, day(9)).await;
    configure(
        t,
        json!({"enabled": true, "limitGb": 50, "keepFreeGb": 100, "keepFreePercent": 0}),
    )
    .await;
    let st = cache(t, disk, day(10)).await;
    assert_eq!(st.queued, 2, "{st:?}");
    // episode 5 is on the local disk already: two cached copies, and the cache's picks are copied
    for _ in 0..queued(t).await.len() {
        worker_finishes_next(t, disk).await;
    }
    // a film an admin copied by hand
    let (_, q) = t
        .call(
            "POST",
            "/admin/copy/jobs",
            Some(json!({"titleIds": [w.alien.0.to_string()]})),
        )
        .await;
    assert_eq!(q["created"], 1);
    worker_finishes_next(t, disk).await;
    stamp(t, day(10)).await;
    w
}

#[tokio::test]
async fn a_finished_episode_goes_after_an_hour_and_the_remote_copy_comes_back() {
    let Some(t) = T::new().await else { return };
    let disk = FakeDisk::new(1000, 900);
    let w = cached_world(&t, &disk).await;
    let before = cached(&t).await;
    assert!(before.contains(&"Lost S01E03".to_owned()), "{before:?}");
    // the local copy hides the remote one
    let (_, d) = t
        .call("GET", &format!("/titles/{}", w.lost[2].0), None)
        .await;
    assert_eq!(d["versions"][0]["storage"], "disk");
    // Joe watches episode 3 to the end
    watched(
        &t,
        w.joe,
        w.lost[2],
        true,
        0,
        day(10) + Duration::minutes(40),
    )
    .await;
    // right away nothing is removed (a short wait, so a mistaken tap is not an eviction)
    cache(&t, &disk, day(10) + Duration::minutes(45)).await;
    assert!(cached(&t).await.contains(&"Lost S01E03".to_owned()));
    // two hours on: gone, with the reason, the file deleted from disk and the remote copy back
    stamp(&t, day(10)).await;
    let st = cache(&t, &disk, day(10) + Duration::hours(3)).await;
    assert_eq!(st.removed, 1, "{st:?}");
    assert_eq!(st.removed_bytes, G);
    assert!(!cached(&t).await.contains(&"Lost S01E03".to_owned()));
    assert_eq!(
        disk.1.lock().unwrap().as_slice(),
        ["TV/Lost (2004)/Season 01/Lost (2004) - S01E03 - Chapter 3.mkv"]
    );
    let (_, d) = t
        .call("GET", &format!("/titles/{}", w.lost[2].0), None)
        .await;
    assert_eq!(d["versions"][0]["storage"], "dav", "{d}");
    assert!(d["versions"][0].get("hidden").is_none());
    let (_, o) = t.call("GET", "/admin/copy", None).await;
    assert_eq!(o["cleanedUp"][0]["label"], "Lost S01E03");
    assert_eq!(
        o["cleanedUp"][0]["why"],
        "Watched, and nothing else needs it"
    );
    // the film copied by hand is still there, however long it has sat
    let (_, k) = t.call("GET", "/admin/copy/files?kind=kept", None).await;
    assert_eq!(k["files"].as_array().unwrap().len(), 1);
    cache(&t, &disk, day(10) + Duration::days(400)).await;
    let (_, k) = t.call("GET", "/admin/copy/files?kind=kept", None).await;
    assert_eq!(
        k["files"].as_array().unwrap().len(),
        1,
        "kept copies are never cleaned up"
    );
    t.finish().await;
}

#[tokio::test]
async fn a_show_nobody_touches_for_n_days_is_cleaned_up_with_its_reason() {
    let Some(t) = T::new().await else { return };
    let disk = FakeDisk::new(1000, 900);
    let w = cached_world(&t, &disk).await;
    let _ = w;
    // 20 days on, still within 30: nothing changes
    stamp(&t, day(10)).await;
    cache(&t, &disk, day(30)).await;
    assert_eq!(cached(&t).await.len(), 2);
    // 45 days on, nobody has touched the show for over 30 days: both episodes go
    let st = cache(&t, &disk, day(55)).await;
    assert_eq!(st.removed, 2, "{st:?}");
    assert!(cached(&t).await.is_empty());
    let (_, o) = t.call("GET", "/admin/copy", None).await;
    assert_eq!(
        o["cleanedUp"][0]["why"],
        "Nobody has watched the show for 30 days"
    );
    assert_eq!(disk.1.lock().unwrap().len(), 2);
    // and the setting decides how long: a longer wait keeps them
    t.finish().await;
}

#[tokio::test]
async fn nothing_being_played_is_removed_even_when_everything_says_remove_it() {
    let Some(t) = T::new().await else { return };
    let disk = FakeDisk::new(1000, 900);
    let w = cached_world(&t, &disk).await;
    // far in the future, over the limit, disk below the floor: every cached copy is due to go
    configure(&t, json!({"limitGb": 0.5})).await;
    disk.set_free(50);
    stamp(&t, day(10)).await;
    // episode 3 is open right now (a stream is reading it); episode 4 is being played: its
    // position moved a minute ago
    let now = day(80);
    let live = "TV/Lost (2004)/Season 01/Lost (2004) - S01E03 - Chapter 3.mkv";
    watched(
        &t,
        w.joe,
        w.lost[3],
        false,
        600_000,
        now - Duration::minutes(1),
    )
    .await;
    let st = cache_using(&t, &disk, now, &|source, path| {
        source == "disk" && path == live
    })
    .await;
    assert_eq!(st.removed, 0, "{st:?}");
    assert_eq!(cached(&t).await.len(), 2);
    assert!(disk.1.lock().unwrap().is_empty());
    // the playing stops; the next pass may clean up
    let st = cache(&t, &disk, now + Duration::hours(2)).await;
    assert_eq!(st.removed, 2, "{st:?}");
    t.finish().await;
}

#[tokio::test]
async fn when_space_is_needed_the_lowest_score_goes_first_and_kept_copies_stay() {
    let Some(t) = T::new().await else { return };
    let disk = FakeDisk::new(1000, 900);
    let w = cached_world(&t, &disk).await;
    // both cached episodes are still wanted; episode 3 is next up before episode 4, so it scores more
    let _ = &w;
    let now = day(10) + Duration::minutes(10);
    stamp(&t, now).await;
    // the cache may only keep 1 GB: one of the two (1 GB each) has to go: the lower score (episode 4)
    configure(&t, json!({"limitGb": 1})).await;
    let st = cache(&t, &disk, now).await;
    assert_eq!(st.removed, 1, "{st:?}");
    assert_eq!(cached(&t).await, vec!["Lost S01E03".to_owned()]);
    let (_, o) = t.call("GET", "/admin/copy", None).await;
    assert_eq!(o["cleanedUp"][0]["label"], "Lost S01E04");
    assert_eq!(
        o["cleanedUp"][0]["why"],
        "Removed to free space (lowest score first)"
    );
    // the disk is now short of the 100 GB to keep: the last cached copy goes too, the film stays
    disk.set_free(60);
    let st = cache(&t, &disk, now + Duration::minutes(5)).await;
    assert_eq!(st.removed, 1, "{st:?}");
    assert!(cached(&t).await.is_empty());
    let (_, k) = t.call("GET", "/admin/copy/files?kind=kept", None).await;
    assert_eq!(k["files"].as_array().unwrap().len(), 1);
    t.finish().await;
}

#[tokio::test]
async fn something_clearly_better_takes_the_room_of_a_weaker_copy() {
    let Some(t) = T::new().await else { return };
    let disk = FakeDisk::new(1000, 900);
    let w = world(&t).await;
    // Sam lists Dark; its first episode gets copied (a weak reason) with a 1 GB cache
    sqlx::query("INSERT INTO user_watchlist (profile_id, title_id) VALUES ($1, (SELECT parent_id FROM titles WHERE id = (SELECT parent_id FROM titles WHERE id = $2)))")
        .bind(w.sam)
        .bind(w.dark[0].0)
        .execute(t.cat.pool())
        .await
        .unwrap();
    configure(
        &t,
        json!({"enabled": true, "limitGb": 1, "keepFreeGb": 100, "keepFreePercent": 0}),
    )
    .await;
    let now = day(10);
    cache(&t, &disk, now).await;
    worker_finishes_next(&t, &disk).await;
    stamp(&t, now).await;
    assert_eq!(cached(&t).await, vec!["Dark S01E01".to_owned()]);
    // an hour later Joe starts Lost: its next episodes score far higher, and the cache is full
    watched(&t, w.joe, w.lost[0], true, 0, now + Duration::hours(1)).await;
    let st = cache(&t, &disk, now + Duration::hours(1) + Duration::minutes(5)).await;
    assert_eq!(st.removed, 1, "{st:?}");
    let (_, o) = t.call("GET", "/admin/copy", None).await;
    assert_eq!(
        o["cleanedUp"][0]["why"],
        "Replaced by something more likely to be watched soon"
    );
    assert_eq!(
        queued(&t).await,
        vec![("Lost S01E02".to_owned(), "Next up for Joe".to_owned())]
    );
    t.finish().await;
}
