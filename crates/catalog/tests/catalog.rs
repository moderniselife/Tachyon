//! Integration tests against a real Postgres. Set `TACHYON_TEST_DATABASE_URL` to a server
//! URL (a role allowed to CREATE DATABASE); each test creates and drops its own database.
//! Without it, or when the server is unreachable, the tests print a note and pass.

use std::collections::HashSet;
use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::json;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_catalog::*;

static N: AtomicU32 = AtomicU32::new(0);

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
            "tachyon_t_{}_{}",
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
}

macro_rules! db {
    () => {
        match TestDb::new().await {
            Some(d) => d,
            None => return,
        }
    };
}

#[tokio::test]
async fn migrate_is_idempotent() {
    let db = db!();
    db.cat.migrate().await.unwrap();
    db.finish().await;
}

#[tokio::test]
async fn upserts_are_idempotent() {
    let db = db!();
    let c = &db.cat;
    let s = c
        .upsert_source("webdav", SourceKind::Http, &json!({"url": "http://x"}))
        .await
        .unwrap();
    assert_eq!(
        s,
        c.upsert_source("webdav", SourceKind::Http, &json!({"url": "http://y"}))
            .await
            .unwrap()
    );
    assert_eq!(
        c.source(s).await.unwrap().unwrap().config["url"],
        "http://y"
    );

    let f1 = c
        .upsert_file(
            s,
            "a/b.mkv",
            100,
            Some("e1"),
            None,
            &json!({"res": "1080p"}),
        )
        .await
        .unwrap();
    let f2 = c
        .upsert_file(
            s,
            "a/b.mkv",
            100,
            Some("e1"),
            None,
            &json!({"res": "1080p"}),
        )
        .await
        .unwrap();
    assert_eq!(f1, f2);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM files")
        .fetch_one(c.pool())
        .await
        .unwrap();
    assert_eq!(count, 1);

    // probe, then an unchanged rescan keeps the probe, a changed one invalidates it
    c.record_probe(f1, 1000, "matroska", &[]).await.unwrap();
    c.upsert_file(
        s,
        "a/b.mkv",
        100,
        Some("e1"),
        None,
        &json!({"res": "1080p"}),
    )
    .await
    .unwrap();
    assert!(c.file(f1).await.unwrap().unwrap().probed_at.is_some());
    let f3 = c
        .upsert_file(
            s,
            "a/b.mkv",
            200,
            Some("e2"),
            None,
            &json!({"res": "1080p"}),
        )
        .await
        .unwrap();
    assert_eq!(f1, f3);
    let f = c.file(f1).await.unwrap().unwrap();
    assert_eq!(f.size, 200);
    assert!(f.probed_at.is_none());

    // missing then reappearing
    assert!(c.mark_file_missing(s, "a/b.mkv").await.unwrap());
    assert!(!c.mark_file_missing(s, "a/b.mkv").await.unwrap());
    assert_eq!(c.file(f1).await.unwrap().unwrap().state, FileState::Missing);
    let f4 = c
        .upsert_file(
            s,
            "a/b.mkv",
            200,
            Some("e2"),
            None,
            &json!({"res": "1080p"}),
        )
        .await
        .unwrap();
    assert_eq!(f1, f4);
    assert_eq!(
        c.file(f1).await.unwrap().unwrap().state,
        FileState::Available
    );

    // titles
    let lib = c
        .upsert_library("Shows", LibraryKind::Shows, &json!({}))
        .await
        .unwrap();
    let mut t = NewTitle::new("The Show");
    t.tmdb_id = Some(42);
    t.library_id = Some(lib);
    let show = c.upsert_show(&t).await.unwrap();
    assert_eq!(show, c.upsert_show(&t).await.unwrap());
    let season = c
        .upsert_season(show, 1, &NewTitle::default())
        .await
        .unwrap();
    assert_eq!(
        season,
        c.upsert_season(show, 1, &NewTitle::default())
            .await
            .unwrap()
    );
    let mut e = NewTitle::new("Pilot");
    e.air_date = chrono::NaiveDate::from_ymd_opt(2020, 1, 2);
    let ep = c.upsert_episode(season, 1, &e).await.unwrap();
    assert_eq!(ep, c.upsert_episode(season, 1, &e).await.unwrap());
    let ep_t = c.title(ep).await.unwrap().unwrap();
    assert_eq!(ep_t.library_id, Some(lib));
    assert_eq!(ep_t.parent_id, Some(season));
    assert_eq!(c.title(season).await.unwrap().unwrap().name, "Season 1");
    assert_eq!(c.title(show).await.unwrap().unwrap().sort_name, "show");
    // natural-key movie (no tmdb id)
    let m1 = c.upsert_movie(&NewTitle::new("Heat")).await.unwrap();
    assert_eq!(m1, c.upsert_movie(&NewTitle::new("HEAT")).await.unwrap());
    // bad parent
    assert!(matches!(
        c.upsert_season(TitleId(999_999), 1, &NewTitle::default())
            .await,
        Err(Error::NotFound(_))
    ));
    assert_eq!(
        c.find_by_external_id(Some(42), None, None, TitleKind::Show)
            .await
            .unwrap()
            .unwrap()
            .id,
        show
    );

    // playability follows file state up the tree
    c.attach_file_to_title(f1, ep).await.unwrap();
    assert!(c.is_playable(show).await.unwrap());
    let playable: Vec<i64> = sqlx::query_scalar("SELECT id FROM playable_titles ORDER BY id")
        .fetch_all(c.pool())
        .await
        .unwrap();
    assert_eq!(playable, vec![show.0, season.0, ep.0]);
    assert_eq!(c.files_for_title(ep).await.unwrap().len(), 1);
    c.mark_file_missing(s, "a/b.mkv").await.unwrap();
    assert!(!c.is_playable(show).await.unwrap());
    let playable: i64 = sqlx::query_scalar("SELECT count(*) FROM playable_titles")
        .fetch_one(c.pool())
        .await
        .unwrap();
    assert_eq!(playable, 0);
    db.finish().await;
}

#[tokio::test]
async fn files_route_to_one_partition_per_source() {
    let db = db!();
    let c = &db.cat;
    let mut sources = Vec::new();
    for i in 0..24 {
        sources.push(
            c.upsert_source(&format!("s{i}"), SourceKind::Local, &json!({}))
                .await
                .unwrap(),
        );
    }
    for s in &sources {
        for j in 0..5 {
            c.upsert_file(*s, &format!("f{j}.mkv"), 1, None, None, &json!({}))
                .await
                .unwrap();
        }
    }
    let rows: Vec<(i64, String)> =
        sqlx::query_as("SELECT source_id, tableoid::regclass::text FROM files")
            .fetch_all(c.pool())
            .await
            .unwrap();
    assert_eq!(rows.len(), 24 * 5);
    let mut by_source = std::collections::HashMap::new();
    for (s, p) in &rows {
        assert!(p.starts_with("files_p"), "{p}");
        by_source
            .entry(*s)
            .or_insert_with(HashSet::new)
            .insert(p.clone());
    }
    assert!(
        by_source.values().all(|p| p.len() == 1),
        "a source must live in a single partition"
    );
    let used: HashSet<_> = rows.iter().map(|r| r.1.clone()).collect();
    assert!(
        used.len() >= 4,
        "sources should spread over partitions, used {used:?}"
    );
    let n: i64 =
        sqlx::query_scalar("SELECT count(*) FROM pg_inherits WHERE inhparent = 'files'::regclass")
            .fetch_one(c.pool())
            .await
            .unwrap();
    assert_eq!(n, 8);
    // ids are globally unique across partitions
    let distinct: i64 = sqlx::query_scalar("SELECT count(DISTINCT id) FROM files")
        .fetch_one(c.pool())
        .await
        .unwrap();
    assert_eq!(distinct, 120);
    // the same path under two sources is two files
    assert_ne!(
        c.upsert_file(sources[0], "same.mkv", 1, None, None, &json!({}))
            .await
            .unwrap(),
        c.upsert_file(sources[1], "same.mkv", 1, None, None, &json!({}))
            .await
            .unwrap()
    );
    db.finish().await;
}

#[tokio::test]
async fn probe_queue_streams_and_index_entries() {
    let db = db!();
    let c = &db.cat;
    let s = c
        .upsert_source("s", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let mut ids = Vec::new();
    for i in 0..5 {
        ids.push(
            c.upsert_file(s, &format!("{i}.mkv"), 10, None, None, &json!({}))
                .await
                .unwrap(),
        );
    }
    c.mark_file_missing(s, "1.mkv").await.unwrap();
    let q = c.files_needing_probe(10).await.unwrap();
    assert_eq!(
        q.iter().map(|f| f.id).collect::<Vec<_>>(),
        vec![ids[0], ids[2], ids[3], ids[4]]
    );
    assert_eq!(c.files_needing_probe(2).await.unwrap().len(), 2);

    let streams = vec![
        StreamInfo {
            idx: 0,
            kind: StreamKind::Video,
            codec: Some("hevc".into()),
            language: None,
            channels: None,
            bitrate: Some(5_000_000),
            width: Some(1920),
            height: Some(1080),
            hdr: Some("hdr10".into()),
            is_default: true,
            pix_fmt: None,
        },
        StreamInfo {
            idx: 1,
            kind: StreamKind::Audio,
            codec: Some("aac".into()),
            language: Some("jpn".into()),
            channels: Some(2),
            bitrate: None,
            width: None,
            height: None,
            hdr: None,
            is_default: true,
            pix_fmt: None,
        },
    ];
    c.record_probe(ids[0], 1_440_000, "matroska", &streams)
        .await
        .unwrap();
    // probing again replaces streams rather than duplicating them
    c.record_probe(ids[0], 1_440_000, "matroska", &streams)
        .await
        .unwrap();
    let got = c.streams(ids[0]).await.unwrap();
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].hdr.as_deref(), Some("hdr10"));
    assert_eq!(got[1].language.as_deref(), Some("jpn"));
    let f = c.file(ids[0]).await.unwrap().unwrap();
    assert_eq!(
        (f.duration_ms, f.container.as_deref()),
        (Some(1_440_000), Some("matroska"))
    );
    assert_eq!(c.files_needing_probe(10).await.unwrap().len(), 3);
    assert!(matches!(
        c.record_probe(FileId(987_654), 1, "x", &[]).await,
        Err(Error::NotFound(_))
    ));

    c.record_index_entry(ids[0], IndexKind::OpenIndex, 1000, "/cache/a")
        .await
        .unwrap();
    c.record_index_entry(ids[0], IndexKind::OpenIndex, 2000, "/cache/b")
        .await
        .unwrap();
    c.record_index_entry(ids[0], IndexKind::StartChunk, 3000, "/cache/c")
        .await
        .unwrap();
    let e = c
        .use_index_entry(ids[0], IndexKind::OpenIndex)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((e.bytes, e.location.as_str()), (2000, "/cache/b"));
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM index_entries")
        .fetch_one(c.pool())
        .await
        .unwrap();
    assert_eq!(n, 2);

    assert!(c.delete_file(ids[0]).await.unwrap());
    for t in ["streams", "index_entries"] {
        let n: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {t}"))
            .fetch_one(c.pool())
            .await
            .unwrap();
        assert_eq!(n, 0, "{t}");
    }
    db.finish().await;
}

#[tokio::test]
async fn recently_added_is_newest_first_per_library() {
    let db = db!();
    let c = &db.cat;
    let movies = c
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let other = c
        .upsert_library("Other", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    for (i, name) in ["First", "Second", "Third", "Fourth"].iter().enumerate() {
        let mut t = NewTitle::new(*name);
        t.library_id = Some(if i == 1 { other } else { movies });
        c.upsert_movie(&t).await.unwrap();
    }
    let got: Vec<String> = c
        .recently_added(movies, 10)
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert_eq!(got, ["Fourth", "Third", "First"]);
    assert_eq!(c.recently_added(movies, 2).await.unwrap().len(), 2);
    // seasons and episodes never show up as top-level additions
    let mut sh = NewTitle::new("Show");
    sh.library_id = Some(movies);
    let show = c.upsert_show(&sh).await.unwrap();
    let season = c
        .upsert_season(show, 1, &NewTitle::default())
        .await
        .unwrap();
    c.upsert_episode(season, 1, &NewTitle::new("Ep"))
        .await
        .unwrap();
    let got = c.recently_added(movies, 10).await.unwrap();
    assert_eq!(got.len(), 4);
    assert_eq!(got[0].name, "Show");
    let kids = c.children(show).await.unwrap();
    assert_eq!(kids.len(), 1);
    assert_eq!(kids[0].kind, TitleKind::Season);
    db.finish().await;
}

#[tokio::test]
async fn search_ranks_best_match_first() {
    let db = db!();
    let c = &db.cat;
    for (name, overview) in [
        ("The Matrix", "A hacker learns reality is a simulation"),
        ("The Matrix Reloaded", "Neo fights on"),
        ("Matrix of Leadership", "A documentary"),
        ("Inception", "Dreams within dreams, a matrix of layers"),
        ("Heat", "A heist"),
    ] {
        let mut t = NewTitle::new(name);
        t.overview = Some(overview.into());
        c.upsert_movie(&t).await.unwrap();
    }
    let hits = c.search("the matrix", 10).await.unwrap();
    assert_eq!(hits[0].title.name, "The Matrix");
    assert!(hits.iter().all(|h| h.title.name != "Heat"));
    assert!(hits.windows(2).all(|w| w[0].score >= w[1].score));
    // partial word and typo
    assert_eq!(
        c.search("matri", 10).await.unwrap()[0].title.name,
        "The Matrix"
    );
    assert_eq!(
        c.search("incepton", 10).await.unwrap()[0].title.name,
        "Inception"
    );
    // full text hits the overview
    assert_eq!(c.search("heist", 10).await.unwrap()[0].title.name, "Heat");
    // exact beats the rest
    assert_eq!(c.search("heat", 1).await.unwrap().len(), 1);
    assert!(c.search("   ", 10).await.unwrap().is_empty());
    assert!(c.search("100%_", 10).await.unwrap().is_empty());
    db.finish().await;
}

#[tokio::test]
async fn watch_state_round_trip() {
    let db = db!();
    let c = &db.cat;
    let user = c
        .create_user("joe", "hash", &json!({"admin": true}))
        .await
        .unwrap();
    let p1 = c.upsert_profile(user, "Joe").await.unwrap();
    assert_eq!(p1, c.upsert_profile(user, "Joe").await.unwrap());
    let p2 = c.upsert_profile(user, "Kid").await.unwrap();
    let m = c.upsert_movie(&NewTitle::new("Heat")).await.unwrap();

    assert!(c.watch_state(p1, m).await.unwrap().is_none());
    c.set_watch_state(p1, m, 5_000, false).await.unwrap();
    let w = c.watch_state(p1, m).await.unwrap().unwrap();
    assert_eq!((w.position_ms, w.played, w.play_count), (5_000, false, 0));
    c.set_watch_state(p1, m, 7_000_000, true).await.unwrap();
    c.set_watch_state(p1, m, 7_000_000, true).await.unwrap();
    let w = c.watch_state(p1, m).await.unwrap().unwrap();
    assert_eq!(
        (w.position_ms, w.played, w.play_count),
        (7_000_000, true, 1)
    );
    assert!(w.last_played.is_some());
    // profiles are independent
    assert!(c.watch_state(p2, m).await.unwrap().is_none());
    // rewatch counts again
    c.set_watch_state(p1, m, 0, false).await.unwrap();
    c.set_watch_state(p1, m, 100, true).await.unwrap();
    assert_eq!(c.watch_state(p1, m).await.unwrap().unwrap().play_count, 2);
    db.finish().await;
}

#[tokio::test]
async fn event_queue_with_two_concurrent_workers() {
    let db = db!();
    let c = db.cat.clone();
    let s = c
        .upsert_source("s", SourceKind::Http, &json!({}))
        .await
        .unwrap();
    const N_EVENTS: usize = 300;
    for i in 0..N_EVENTS {
        c.record_file_event(s, &format!("f{i}.mkv"), EventKind::Added, &json!({"i": i}))
            .await
            .unwrap();
    }
    let mut workers = Vec::new();
    for _ in 0..2 {
        let c = c.clone();
        workers.push(tokio::spawn(async move {
            let mut mine = Vec::new();
            loop {
                let batch = c.next_unprocessed_events(7).await.unwrap();
                if batch.is_empty() {
                    break;
                }
                for e in batch {
                    tokio::task::yield_now().await;
                    c.mark_event_processed(e.id).await.unwrap();
                    mine.push(e.id);
                }
            }
            mine
        }));
    }
    let a = workers.pop().unwrap().await.unwrap();
    let b = workers.pop().unwrap().await.unwrap();
    let all: HashSet<_> = a.iter().chain(b.iter()).copied().collect();
    assert_eq!(a.len() + b.len(), N_EVENTS, "no event handed out twice");
    assert_eq!(all.len(), N_EVENTS);
    assert!(
        !a.is_empty() && !b.is_empty(),
        "both workers should get work ({} / {})",
        a.len(),
        b.len()
    );
    assert!(c.next_unprocessed_events(10).await.unwrap().is_empty());
    db.finish().await;
}

#[tokio::test]
async fn claimed_events_are_hidden_until_the_lease_expires() {
    let db = db!();
    let c = db
        .cat
        .clone()
        .with_event_lease(std::time::Duration::from_millis(300));
    let s = c
        .upsert_source("s", SourceKind::Http, &json!({}))
        .await
        .unwrap();
    let id = c
        .record_file_event(s, "x.mkv", EventKind::Changed, &json!({}))
        .await
        .unwrap();
    let first = c.next_unprocessed_events(5).await.unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].id, id);
    assert!(c.next_unprocessed_events(5).await.unwrap().is_empty());
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let again = c.next_unprocessed_events(5).await.unwrap();
    assert_eq!(again.len(), 1);
    c.mark_event_processed(id).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(c.next_unprocessed_events(5).await.unwrap().is_empty());
    db.finish().await;
}

#[tokio::test]
async fn playable_flag_follows_files() {
    let db = db!();
    let c = &db.cat;
    let flag = |id: TitleId| {
        let pool = c.pool().clone();
        async move {
            sqlx::query_scalar::<_, bool>("SELECT playable FROM titles WHERE id = $1")
                .bind(id.0)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    let src = c
        .upsert_source("s", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let show = c.upsert_show(&NewTitle::new("Flag Show")).await.unwrap();
    let season = c
        .upsert_season(show, 1, &NewTitle::new("Season 1"))
        .await
        .unwrap();
    let e1 = c
        .upsert_episode(season, 1, &NewTitle::new("One"))
        .await
        .unwrap();
    let e2 = c
        .upsert_episode(season, 2, &NewTitle::new("Two"))
        .await
        .unwrap();
    assert!(
        !flag(show).await && !flag(e1).await,
        "nothing is playable without files"
    );

    let f1 = c
        .upsert_file(src, "a/e1.mkv", 10, None, None, &json!({}))
        .await
        .unwrap();
    c.attach_file_to_title(f1, e1).await.unwrap();
    assert!(
        flag(e1).await && flag(season).await && flag(show).await,
        "a file lights up the episode, season and show"
    );
    assert!(!flag(e2).await);

    let f2 = c
        .upsert_file(src, "a/e2.mkv", 10, None, None, &json!({}))
        .await
        .unwrap();
    c.attach_file_to_title(f2, e2).await.unwrap();
    c.mark_file_missing(src, "a/e1.mkv").await.unwrap();
    assert!(!flag(e1).await, "missing file");
    assert!(flag(show).await, "still one available episode");
    c.mark_file_missing(src, "a/e2.mkv").await.unwrap();
    assert!(!flag(season).await && !flag(show).await, "nothing left");

    // a re-scan brings a file back
    c.upsert_file(src, "a/e2.mkv", 10, None, None, &json!({}))
        .await
        .unwrap();
    assert!(flag(e2).await && flag(show).await);
    c.delete_file(f2).await.unwrap();
    assert!(!flag(show).await, "deleted");
    db.finish().await;
}

#[tokio::test]
async fn quality_view_scores_from_probe_then_name_and_keeps_playable_flag() {
    let db = db!();
    let c = &db.cat;
    let src = c
        .upsert_source("s", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let movie = c.upsert_movie(&NewTitle::new("Heat")).await.unwrap();
    let add = |path: &'static str, release: serde_json::Value| {
        let c = c.clone();
        async move {
            let f = c
                .upsert_file(src, path, 1_000_000, None, None, &release)
                .await
                .unwrap();
            c.attach_file_to_title(f, movie).await.unwrap();
            f
        }
    };
    let remux = add("a.mkv", json!({"source": "Remux", "resolution": 2160, "hdr": ["DolbyVision", "Hdr10"], "video_codec": "H265", "audio": {"codec": "DtsHdMa", "channels": "7.1", "atmos": false}})).await;
    let cam = add("b.mkv", json!({"source": "Cam", "resolution": 1080})).await;
    let bare = add("c.mkv", json!({})).await;
    let web = add(
        "d.mkv",
        json!({"source": "WebDl", "resolution": 1080, "edition": "Extended"}),
    )
    .await;
    // the playable flag still follows the files
    let playable: bool = sqlx::query_scalar("SELECT playable FROM titles WHERE id = $1")
        .bind(movie.0)
        .fetch_one(c.pool())
        .await
        .unwrap();
    assert!(playable);

    let v = versions(c.pool(), &[movie.0])
        .await
        .unwrap()
        .remove(&movie.0)
        .unwrap();
    let order: Vec<i64> = v.iter().map(|x| x.file_id).collect();
    assert_eq!(
        order,
        vec![remux.0, web.0, bare.0, cam.0],
        "remux > web-dl > unknown > cam: {v:?}"
    );
    let r = &v[0];
    assert_eq!(
        (
            r.tier,
            r.hdr.as_deref(),
            r.vcodec.as_deref(),
            r.src.as_deref(),
            r.channels,
            r.acodec.as_deref()
        ),
        (
            Some(2160),
            Some("dv"),
            Some("hevc"),
            Some("remux"),
            Some(8),
            Some("dtshdma")
        )
    );
    assert_eq!(r.label(), "4K Dolby Vision · Remux · 7.1");
    assert_eq!(v[1].edition.as_deref(), Some("Extended"));
    assert!(v[3].score < 0, "a cam copy scores below zero");

    // a probe overrides the name: the "cam 1080p" is really a 4K HDR10 stream
    let vs = StreamInfo {
        idx: 0,
        kind: StreamKind::Video,
        codec: Some("hevc".into()),
        language: None,
        channels: None,
        bitrate: None,
        width: Some(3840),
        height: Some(1600),
        hdr: Some("hdr10".into()),
        is_default: true,
        pix_fmt: None,
    };
    let before = v[3].score;
    c.record_probe(cam, 600_000, "mkv", &[vs]).await.unwrap();
    let after = versions(c.pool(), &[movie.0])
        .await
        .unwrap()
        .remove(&movie.0)
        .unwrap();
    let cam_now = after.iter().find(|x| x.file_id == cam.0).unwrap();
    assert_eq!(
        (cam_now.tier, cam_now.hdr.as_deref()),
        (Some(2160), Some("hdr10")),
        "scope 3840x1600 is still 4K"
    );
    assert!(cam_now.score > before);

    // a missing file is not a version
    sqlx::query("UPDATE files SET state = 'missing' WHERE id = $1")
        .bind(web.0)
        .execute(c.pool())
        .await
        .unwrap();
    assert_eq!(
        versions(c.pool(), &[movie.0]).await.unwrap()[&movie.0].len(),
        3
    );
    assert_eq!(multi_version(c.pool()).await.unwrap().len(), 3);
    db.finish().await;
}

#[tokio::test]
async fn a_copy_its_source_keeps_refusing_is_retired_until_it_changes() {
    let db = db!();
    let c = &db.cat;
    let s = c
        .upsert_source("rd", SourceKind::Http, &json!({}))
        .await
        .unwrap();
    let f = c
        .upsert_file(s, "shows/x/S01E01.mkv", 100, Some("e1"), None, &json!({}))
        .await
        .unwrap();
    // three failures within minutes: not yet (a bad hour, not a dead file)
    for _ in 0..3 {
        assert!(!c.file_failed(f, "answered 503").await.unwrap());
    }
    // the first one was over an hour ago: the next retires it
    sqlx::query(
        "UPDATE file_failures SET first_at = now() - interval '2 hours' WHERE file_id = $1",
    )
    .bind(f)
    .execute(c.pool())
    .await
    .unwrap();
    assert!(c.file_failed(f, "answered 503").await.unwrap());
    assert_eq!(c.file(f).await.unwrap().unwrap().state, FileState::Dead);
    // an unchanged re-sync leaves it retired; a changed file (repaired torrent) brings it back
    c.upsert_file(s, "shows/x/S01E01.mkv", 100, Some("e1"), None, &json!({}))
        .await
        .unwrap();
    assert_eq!(c.file(f).await.unwrap().unwrap().state, FileState::Dead);
    c.upsert_file(s, "shows/x/S01E01.mkv", 120, Some("e2"), None, &json!({}))
        .await
        .unwrap();
    assert_eq!(
        c.file(f).await.unwrap().unwrap().state,
        FileState::Available
    );
    // a served file forgets its failures
    c.file_failed(f, "answered 503").await.unwrap();
    c.file_served(f).await.unwrap();
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM file_failures")
        .fetch_one(c.pool())
        .await
        .unwrap();
    assert_eq!(n, 0);
    db.finish().await;
}
