//! Integration tests against a real Postgres, in the style of `crates/catalog/tests`: set
//! `TACHYON_TEST_DATABASE_URL` to a server URL (a role allowed to CREATE DATABASE); each test
//! creates and drops its own database. Without it, or when the server is unreachable, the tests
//! print a note and pass.

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use serde_json::json;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::Row;
use tachyon_catalog::*;
use tachyon_ingest::FileEvent;
use tachyon_ingest::*; // the ingest event, not the catalog's event-log row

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
            "tachyon_i_{}_{}",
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

    async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(self.cat.pool())
            .await
            .unwrap()
    }

    /// (id, xmin) of every row: unchanged rows keep their xmin, so equal snapshots mean no writes.
    async fn row_versions(&self, table: &str) -> Vec<(i64, String)> {
        sqlx::query(&format!(
            "SELECT id, xmin::text AS x FROM {table} ORDER BY id"
        ))
        .fetch_all(self.cat.pool())
        .await
        .unwrap()
        .into_iter()
        .map(|r| (r.get::<i64, _>("id"), r.get::<String, _>("x")))
        .collect()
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

fn ev(source: &str, path: &str, size: u64) -> FileEvent {
    FileEvent::added(source, path, Some(size))
}

async fn source(c: &Catalog, name: &str) -> SourceId {
    c.upsert_source(name, SourceKind::Http, &json!({"base_url": "http://x"}))
        .await
        .unwrap()
}

// ---- synthetic library ------------------------------------------------------------------------

const SYL: [&str; 16] = [
    "ka", "ro", "mi", "ta", "ve", "lu", "no", "si", "pa", "do", "fe", "gu", "ha", "zi", "bo", "ne",
];

fn word(mut n: usize, syllables: usize) -> String {
    let mut s = String::new();
    for _ in 0..syllables {
        s.push_str(SYL[n % 16]);
        n /= 16;
    }
    let mut c = s.chars();
    c.next().unwrap().to_uppercase().collect::<String>() + c.as_str()
}

/// A two-word title that is unique per `n` (up to 4096).
fn name(n: usize) -> String {
    format!("{} {}", word(n, 3), word(n * 7 + 3, 2))
}

struct Synth {
    events: Vec<FileEvent>,
    movies: usize,
    shows: usize,
    seasons: usize,
    episodes: usize,
    files: usize,
}

/// Movies (some with two copies), shows (some folders without a year), anime with absolute
/// numbers, specials, and junk that must be skipped.
fn synth(source: &str, movies: usize, shows: usize, anime: usize) -> Synth {
    let mut events = Vec::new();
    let mut files = 0;
    let mut size = 1_000_000_000u64;
    let mut push = |events: &mut Vec<FileEvent>, p: String| {
        size += 7919;
        events.push(ev(source, &p, size));
    };
    for m in 0..movies {
        let (n, year) = (name(m), 1950 + (m % 70));
        let dotted = n.replace(' ', ".");
        push(
            &mut events,
            format!("Movies/{n} ({year})/{dotted}.{year}.1080p.BluRay.x264-GRP.mkv"),
        );
        files += 1;
        if m % 6 == 0 {
            push(
                &mut events,
                format!("Movies/{n} ({year})/{dotted}.{year}.2160p.UHD.BluRay.x265-ALT.mkv"),
            );
            files += 1;
        }
    }
    let (mut seasons, mut episodes) = (0, 0);
    for s in 0..shows {
        let n = name(1000 + s);
        let year = 1990 + (s % 30);
        let folder = if s % 5 == 0 {
            n.clone()
        } else {
            format!("{n} ({year})")
        };
        let dotted = n.replace(' ', ".");
        for season in 1..=3 {
            seasons += 1;
            for e in 1..=8 {
                push(&mut events, format!("Shows/{folder}/Season {season:02}/{dotted}.S{season:02}E{e:02}.1080p.WEB-DL.DDP5.1.H.264-GRP.mkv"));
                files += 1;
                episodes += 1;
            }
        }
        if s % 4 == 0 {
            seasons += 1;
            for e in 1..=3 {
                push(
                    &mut events,
                    format!("Shows/{folder}/Specials/{dotted}.S00E{e:02}.720p.HDTV.x264-GRP.mkv"),
                );
                files += 1;
                episodes += 1;
            }
        }
    }
    for a in 0..anime {
        let n = name(2000 + a);
        seasons += 1;
        for e in 1..=30 {
            push(
                &mut events,
                format!(
                    "Anime/{n}/[SubsPlease] {n} - {e:03} (1080p) [{:08X}].mkv",
                    a * 1000 + e
                ),
            );
            files += 1;
            episodes += 1;
        }
    }
    // junk: samples, extras, non-video, hidden
    for j in 0..20 {
        events.push(ev(
            source,
            &format!("Movies/{} ({})/Sample/sample.mkv", name(j), 1950 + j % 70),
            100,
        ));
        events.push(ev(
            source,
            &format!("Movies/{} ({})/poster.jpg", name(j), 1950 + j % 70),
            100,
        ));
        events.push(ev(source, &format!("Shows/.hidden/{j}.mkv"), 100));
    }
    Synth {
        events,
        movies,
        shows: shows + anime,
        seasons,
        episodes,
        files,
    }
}

#[tokio::test]
async fn ingests_two_thousand_paths_idempotently() {
    let db = db!();
    let c = &db.cat;
    source(c, "dav").await;
    let movies_lib = c
        .upsert_library(
            "Movies",
            LibraryKind::Movies,
            &json!({"path_prefixes": ["Movies"]}),
        )
        .await
        .unwrap();
    let shows_lib = c
        .upsert_library(
            "Shows",
            LibraryKind::Shows,
            &json!({"path_prefixes": ["Shows"]}),
        )
        .await
        .unwrap();
    let anime_lib = c
        .upsert_library(
            "Anime",
            LibraryKind::Anime,
            &json!({"path_prefixes": ["Anime"]}),
        )
        .await
        .unwrap();

    let s = synth("dav", 600, 40, 10);
    assert!(
        s.files >= 1900,
        "synthetic set is about 2,000 files: {}",
        s.files
    );
    let ing = Ingester::new(c.clone());

    let t = Instant::now();
    let st = ing.ingest_events(s.events.clone()).await.unwrap();
    let secs = t.elapsed().as_secs_f64();
    eprintln!(
        "synthetic ingest: {} files in {:.2}s = {:.0} files/s ({} events incl. junk)",
        s.files,
        secs,
        s.files as f64 / secs,
        s.events.len()
    );

    assert_eq!(st.added as usize, s.files);
    assert_eq!(st.skipped as usize, 60);
    assert_eq!(
        (
            st.changed,
            st.relinked,
            st.unchanged,
            st.unmatched,
            st.failed
        ),
        (0, 0, 0, 0, 0)
    );
    assert_eq!(
        db.count("SELECT count(*) FROM files").await as usize,
        s.files
    );
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'movie'")
            .await as usize,
        s.movies
    );
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'show'")
            .await as usize,
        s.shows
    );
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'season'")
            .await as usize,
        s.seasons
    );
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'episode'")
            .await as usize,
        s.episodes
    );
    // every file has a title; movies with two copies have two files
    assert_eq!(
        db.count("SELECT count(*) FROM files WHERE title_id IS NULL")
            .await,
        0
    );
    assert_eq!(db.count("SELECT count(*) FROM (SELECT title_id FROM files GROUP BY title_id HAVING count(*) = 2) x").await, 100);
    // anime: season 1, episode numbers are the absolute numbers
    assert_eq!(
        db.count("SELECT count(*) FROM titles e JOIN titles s ON s.id = e.parent_id JOIN titles sh ON sh.id = s.parent_id
                  WHERE e.kind = 'episode' AND sh.library_id IS NOT NULL AND s.season_number = 1
                    AND e.absolute_number = e.episode_number AND e.episode_number BETWEEN 1 AND 30").await,
        300
    );
    // specials live in season 0, named "Specials"
    assert_eq!(db.count("SELECT count(*) FROM titles WHERE kind = 'season' AND season_number = 0 AND name = 'Specials'").await, 10);
    assert_eq!(db.count("SELECT count(*) FROM titles e JOIN titles s ON s.id = e.parent_id WHERE e.kind = 'episode' AND s.season_number = 0").await, 30);
    // shows without a year in the folder but with one nowhere else stay yearless; the rest carry it
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'show' AND year IS NULL")
            .await,
        8 + 10
    );
    // libraries follow the path rules, and seasons and episodes inherit
    for (lib, kind) in [
        (movies_lib, "movie"),
        (shows_lib, "show"),
        (anime_lib, "show"),
    ] {
        let n: i64 =
            sqlx::query_scalar("SELECT count(*) FROM titles WHERE library_id = $1 AND kind = $2")
                .bind(lib)
                .bind(kind)
                .fetch_one(c.pool())
                .await
                .unwrap();
        assert!(n > 0, "library {lib:?} has {kind}s");
    }
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE library_id IS NULL")
            .await,
        0
    );
    assert_eq!(
        db.count(&format!(
            "SELECT count(*) FROM titles WHERE library_id = {} AND kind = 'episode'",
            anime_lib.0
        ))
        .await,
        300
    );
    assert!(c.is_playable(TitleId(1)).await.unwrap());

    // ---- idempotency: same events again change nothing, not even row versions
    let (tv, fv) = (
        db.row_versions("titles").await,
        db.row_versions("files").await,
    );
    let again = ing.ingest_events(s.events.clone()).await.unwrap();
    assert_eq!(again.unchanged as usize, s.files);
    assert_eq!((again.added, again.changed, again.relinked), (0, 0, 0));
    assert_eq!(db.row_versions("titles").await, tv);
    assert_eq!(db.row_versions("files").await, fv);

    // a fresh ingester (empty caches), another batch size and a shuffled order: still nothing
    let ing2 = Ingester::with_config(c.clone(), IngestConfig { batch_size: 37 });
    let mut shuffled = s.events.clone();
    shuffled.reverse();
    let third = ing2.ingest_events(shuffled).await.unwrap();
    assert_eq!(third.unchanged as usize, s.files);
    assert_eq!((third.added, third.changed, third.relinked), (0, 0, 0));
    assert_eq!(db.row_versions("titles").await, tv);
    assert_eq!(db.row_versions("files").await, fv);

    // and as a stream
    let fourth = ing2
        .ingest_stream(futures::stream::iter(s.events.clone()))
        .await
        .unwrap();
    assert_eq!(fourth.unchanged as usize, s.files);
    assert_eq!(db.row_versions("files").await, fv);
    db.finish().await;
}

#[tokio::test]
#[ignore = "throughput measurement; run with --release --ignored --nocapture (INGEST_PERF_FILES=400000)"]
async fn throughput_at_scale() {
    let db = db!();
    let c = &db.cat;
    source(c, "dav").await;
    let target: usize = std::env::var("INGEST_PERF_FILES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100_000);
    // ~55% episodes, 35% movies, 10% anime; names repeat in a pattern that keeps them unique
    let per_show = 24 + 3;
    let shows = target * 55 / 100 / per_show;
    let movies = target * 35 / 100;
    let anime = target * 10 / 100 / 30;
    let mut events = Vec::new();
    // `name` is unique per index only up to 4096; widen with a numeric-free suffix word
    let wide = |i: usize| format!("{} {}", name(i % 4096), word(i / 4096 * 5 + 1, 3));
    for m in 0..movies {
        let (n, y) = (wide(m), 1950 + m % 70);
        events.push(ev(
            "dav",
            &format!(
                "Movies/{n} ({y})/{}.{y}.1080p.BluRay.x264-GRP.mkv",
                n.replace(' ', ".")
            ),
            1_000_000 + m as u64,
        ));
    }
    for s in 0..shows {
        let n = wide(100_000 + s);
        for season in 1..=3 {
            for e in 1..=8 {
                events.push(ev("dav", &format!("Shows/{n}/Season {season:02}/{}.S{season:02}E{e:02}.1080p.WEB-DL.x265-GRP.mkv", n.replace(' ', ".")), 5_000_000 + e));
            }
        }
        for e in 1..=3 {
            events.push(ev(
                "dav",
                &format!("Shows/{n}/Specials/{}.S00E{e:02}.mkv", n.replace(' ', ".")),
                7_000_000 + e,
            ));
        }
    }
    for a in 0..anime {
        let n = wide(300_000 + a);
        for e in 1..=30 {
            events.push(ev(
                "dav",
                &format!("Anime/{n}/[SubsPlease] {n} - {e:03} (1080p) [ABCD{e:04}].mkv"),
                9_000_000 + e,
            ));
        }
    }
    let total = events.len();
    let ing = Ingester::new(c.clone());
    let t = Instant::now();
    let st = ing.ingest_events(events.clone()).await.unwrap();
    let secs = t.elapsed().as_secs_f64();
    eprintln!(
        "PERF first ingest: {total} files in {secs:.1}s = {:.0} files/s  {st:?}",
        total as f64 / secs
    );
    let t = Instant::now();
    let st = Ingester::new(c.clone())
        .ingest_events(events)
        .await
        .unwrap();
    let secs = t.elapsed().as_secs_f64();
    eprintln!(
        "PERF re-run (fresh caches): {total} files in {secs:.1}s = {:.0} files/s  {st:?}",
        total as f64 / secs
    );
    assert_eq!(st.unchanged as usize, total);
    db.finish().await;
}

// ---- matching ---------------------------------------------------------------------------------

#[tokio::test]
async fn year_fallback_stays_inside_a_library() {
    let db = db!();
    let c = &db.cat;
    source(c, "w").await;
    c.upsert_library(
        "Shows",
        LibraryKind::Shows,
        &json!({"rules": [{"path_prefixes": ["tvs"]}]}),
    )
    .await
    .unwrap();
    c.upsert_library(
        "Anime",
        LibraryKind::Anime,
        &json!({"rules": [{"path_prefixes": ["misc/anime"]}]}),
    )
    .await
    .unwrap();
    let ing = Ingester::new(c.clone());
    ing.refresh_libraries().await.unwrap();
    ing.ingest_events(vec![ev(
        "w",
        "misc/anime/One Piece/[SubsPlease] One Piece - 1092 (1080p).mkv",
        10,
    )])
    .await
    .unwrap();
    ing.ingest_events(vec![
        ev(
            "w",
            "tvs/ONE PIECE (2023)/Season 1/ONE PIECE (2023) - S01E01 - Romance Dawn.mkv",
            20,
        ),
        // a yearless folder in the same library still joins the 2023 show
        ev("w", "tvs/One Piece/Season 1/One.Piece.S01E02.1080p.mkv", 30),
    ])
    .await
    .unwrap();
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'show'")
            .await,
        2,
        "anime and live action are separate"
    );
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'show' AND year = 2023")
            .await,
        1
    );
    assert_eq!(
        db.count("SELECT count(*) FROM titles e JOIN titles s ON s.id = e.parent_id JOIN titles sh ON sh.id = s.parent_id WHERE sh.year = 2023").await,
        2
    );
    db.finish().await;
}

#[tokio::test]
async fn matching_uses_normalised_title_and_year() {
    let db = db!();
    let c = &db.cat;
    source(c, "a").await;
    source(c, "b").await;
    let ing = Ingester::new(c.clone());
    ing.ingest_events(vec![
        ev(
            "a",
            "Movies/Spider-Man (2002)/Spider-Man.2002.1080p.BluRay.x264-A.mkv",
            10,
        ),
        ev("b", "movies/Spider.Man.2002.2160p.WEB-DL.H.265-B.mkv", 20),
        ev("a", "Movies/The Thing (1982)/The.Thing.1982.1080p.mkv", 30),
        ev("a", "Movies/The Thing (2011)/The.Thing.2011.1080p.mkv", 40),
        // shows: year in the folder only, in the file only, and neither
        ev(
            "a",
            "Shows/Fargo (2014)/Season 01/Fargo.S01E01.1080p.mkv",
            50,
        ),
        ev("b", "Shows/Fargo/Season 01/Fargo.S01E02.1080p.mkv", 60),
        ev("b", "Fargo.2014.S01E03.720p.HDTV.mkv", 70),
        // the same episode from two sources is one episode with two files
        ev("b", "Shows/Fargo/Season 01/Fargo.S01E01.720p.WEB.mkv", 80),
        ev(
            "a",
            "Shows/Fargo (2014)/Season 02/Fargo.S02E01.1080p.mkv",
            90,
        ),
    ])
    .await
    .unwrap();
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'movie'")
            .await,
        3,
        "Spider-Man once; The Thing twice (two years)"
    );
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'show'")
            .await,
        1
    );
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'episode'")
            .await,
        4
    );
    let spidey = c.search("Spider", 10).await.unwrap();
    assert_eq!(spidey.len(), 1);
    assert_eq!(
        c.files_for_title(spidey[0].title.id).await.unwrap().len(),
        2
    );
    let fargo = c.search("Fargo", 10).await.unwrap()[0].title.clone();
    assert_eq!(fargo.year, Some(2014));
    let seasons = c.children(fargo.id).await.unwrap();
    assert_eq!(seasons.len(), 2);
    let e1 = &c.children(seasons[0].id).await.unwrap()[0];
    assert_eq!(c.files_for_title(e1.id).await.unwrap().len(), 2);
    db.finish().await;
}

#[tokio::test]
async fn yearless_show_in_one_chunk_joins_the_year_it_is_named_with() {
    let db = db!();
    source(&db.cat, "a").await;
    // yearless first, dated second, in the same batch
    Ingester::new(db.cat.clone())
        .ingest_events(vec![
            ev("a", "Shows/Severance/Season 01/Severance.S01E01.mkv", 1),
            ev(
                "a",
                "Shows/Severance (2022)/Season 01/Severance.S01E02.mkv",
                2,
            ),
        ])
        .await
        .unwrap();
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'show'")
            .await,
        1
    );
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'episode'")
            .await,
        2
    );
    db.finish().await;
}

#[tokio::test]
async fn absolute_and_numbered_forms_meet_in_one_episode() {
    let db = db!();
    source(&db.cat, "a").await;
    Ingester::new(db.cat.clone())
        .ingest_events(vec![
            ev(
                "a",
                "Anime/Bleach/[Group] Bleach - 005 (1080p) [ABCD1234].mkv",
                1,
            ),
            ev("a", "Anime/Bleach/Season 01/Bleach.S01E05.720p.mkv", 2),
            ev(
                "a",
                "Anime/Bleach/[Group] Bleach - 006 (1080p) [ABCD1235].mkv",
                3,
            ),
        ])
        .await
        .unwrap();
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'show'")
            .await,
        1
    );
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'season'")
            .await,
        1
    );
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'episode'")
            .await,
        2
    );
    db.finish().await;
}

#[tokio::test]
async fn reuses_titles_that_metadata_already_enriched() {
    let db = db!();
    let c = &db.cat;
    source(c, "a").await;
    // a movie created elsewhere, with a TMDB id, so the natural unique index does not cover it
    let existing = c
        .upsert_movie(&NewTitle {
            name: "Blade Runner".into(),
            year: Some(1982),
            tmdb_id: Some(78),
            ..Default::default()
        })
        .await
        .unwrap();
    Ingester::new(c.clone())
        .ingest_events(vec![ev(
            "a",
            "Movies/Blade Runner (1982)/Blade.Runner.1982.1080p.mkv",
            1,
        )])
        .await
        .unwrap();
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'movie'")
            .await,
        1
    );
    assert_eq!(c.files_for_title(existing).await.unwrap().len(), 1);
    db.finish().await;
}

#[tokio::test]
async fn unplaceable_files_are_stored_without_a_title() {
    let db = db!();
    let c = &db.cat;
    let src = source(c, "a").await;
    let st = Ingester::new(c.clone())
        .ingest_events(vec![
            ev("a", "2160p.mkv", 5),
            ev("a", "Movies/Real (2001)/Real.2001.mkv", 6),
        ])
        .await
        .unwrap();
    assert_eq!((st.added, st.unmatched), (2, 1));
    assert_eq!(
        db.count("SELECT count(*) FROM files WHERE title_id IS NULL")
            .await,
        1
    );
    assert_eq!(db.count("SELECT count(*) FROM titles").await, 1);
    let _ = src;
    db.finish().await;
}

// ---- change detection ---------------------------------------------------------------------------

#[tokio::test]
async fn changed_size_or_etag_reprobes_and_drops_cached_index() {
    let db = db!();
    let c = &db.cat;
    let src = source(c, "a").await;
    let ing = Ingester::new(c.clone());
    let path = "Movies/Heat (1995)/Heat.1995.1080p.mkv";
    let mtime = chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap();
    let first = FileEvent::added("a", path, Some(100))
        .with_etag("v1")
        .with_mtime(mtime);
    ing.ingest_events(vec![first.clone()]).await.unwrap();
    let f = c.files_needing_probe(10).await.unwrap().pop().unwrap();
    c.record_probe(f.id, 1000, "matroska", &[]).await.unwrap();
    c.record_index_entry(f.id, IndexKind::OpenIndex, 10, "/cache/a")
        .await
        .unwrap();
    c.record_index_entry(f.id, IndexKind::StartChunk, 10, "/cache/b")
        .await
        .unwrap();
    assert!(c.files_needing_probe(10).await.unwrap().is_empty());

    // identical event, and one that knows less (no size, no etag): nothing changes
    let st = ing.ingest_events(vec![first.clone()]).await.unwrap();
    assert_eq!(st.unchanged, 1);
    let st = ing
        .ingest_events(vec![FileEvent::new(FileEventKind::Changed, "a", path)])
        .await
        .unwrap();
    assert_eq!(st.unchanged, 1);
    assert!(c
        .use_index_entry(f.id, IndexKind::OpenIndex)
        .await
        .unwrap()
        .is_some());
    assert!(c.files_needing_probe(10).await.unwrap().is_empty());

    // size changes
    let mut e = first.clone();
    e.kind = FileEventKind::Changed;
    e.size = Some(101);
    let st = ing.ingest_events(vec![e]).await.unwrap();
    assert_eq!(st.changed, 1);
    assert_eq!(c.files_needing_probe(10).await.unwrap().len(), 1);
    assert!(c
        .use_index_entry(f.id, IndexKind::OpenIndex)
        .await
        .unwrap()
        .is_none());
    assert!(c
        .use_index_entry(f.id, IndexKind::StartChunk)
        .await
        .unwrap()
        .is_none());
    assert_eq!(c.file(f.id).await.unwrap().unwrap().size, 101);

    // probe again, then only the etag changes
    c.record_probe(f.id, 1000, "matroska", &[]).await.unwrap();
    c.record_index_entry(f.id, IndexKind::OpenIndex, 10, "/cache/a")
        .await
        .unwrap();
    let mut e = FileEvent::new(FileEventKind::Changed, "a", path).with_etag("v2");
    e.size = Some(101);
    let st = ing.ingest_events(vec![e]).await.unwrap();
    assert_eq!(st.changed, 1);
    assert_eq!(c.files_needing_probe(10).await.unwrap().len(), 1);
    assert!(c
        .use_index_entry(f.id, IndexKind::OpenIndex)
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        c.file(f.id).await.unwrap().unwrap().etag.as_deref(),
        Some("v2")
    );
    // same file id throughout: one row
    assert_eq!(db.count("SELECT count(*) FROM files").await, 1);
    let _ = src;
    db.finish().await;
}

#[tokio::test]
async fn removed_files_go_missing_and_come_back() {
    let db = db!();
    let c = &db.cat;
    source(c, "a").await;
    let ing = Ingester::new(c.clone());
    let path = "Movies/Ronin (1998)/Ronin.1998.1080p.mkv";
    ing.ingest_events(vec![ev("a", path, 10)]).await.unwrap();
    let f = c.files_needing_probe(1).await.unwrap().pop().unwrap();
    let title = c.file(f.id).await.unwrap().unwrap().title_id.unwrap();
    c.record_probe(f.id, 1, "matroska", &[]).await.unwrap();
    assert!(c.is_playable(title).await.unwrap());

    let st = ing
        .ingest_events(vec![
            FileEvent::removed("a", path),
            FileEvent::removed("a", "never/seen.mkv"),
        ])
        .await
        .unwrap();
    assert_eq!(st.removed, 1);
    assert!(!c.is_playable(title).await.unwrap());
    assert_eq!(
        c.file(f.id).await.unwrap().unwrap().state,
        FileState::Missing
    );
    // removing again is a no-op
    assert_eq!(
        ing.ingest_events(vec![FileEvent::removed("a", path)])
            .await
            .unwrap()
            .removed,
        0
    );

    // it comes back: available again and queued for a fresh probe, same row, same title
    let st = ing.ingest_events(vec![ev("a", path, 10)]).await.unwrap();
    assert_eq!(st.changed, 1);
    assert!(c.is_playable(title).await.unwrap());
    assert_eq!(c.files_needing_probe(10).await.unwrap().len(), 1);

    // within one batch the last event for a path wins
    let st = ing
        .ingest_events(vec![FileEvent::removed("a", path), ev("a", path, 10)])
        .await
        .unwrap();
    assert_eq!((st.removed, st.unchanged, st.skipped), (0, 1, 1));
    db.finish().await;
}

// ---- library rules ----------------------------------------------------------------------------

#[tokio::test]
async fn library_rules_pick_first_match_and_fill_in_later() {
    let db = db!();
    let c = &db.cat;
    source(c, "debrid").await;
    source(c, "nas").await;
    let kids = c
        .upsert_library(
            "Kids",
            LibraryKind::Mixed,
            &json!({"rules": [{"sources": ["nas"], "path_prefixes": ["kids"]}]}),
        )
        .await
        .unwrap();
    let movies = c
        .upsert_library(
            "Movies",
            LibraryKind::Movies,
            &json!({"path_prefixes": ["movies", "kids"]}),
        )
        .await
        .unwrap();
    let ing = Ingester::new(c.clone());
    ing.ingest_events(vec![
        ev("nas", "kids/Up (2009)/Up.2009.1080p.mkv", 1),
        ev("debrid", "kids/Cars (2006)/Cars.2006.1080p.mkv", 2),
        ev("debrid", "movies/Heat (1995)/Heat.1995.1080p.mkv", 3),
        ev("debrid", "misc/Nothing (1999)/Nothing.1999.1080p.mkv", 4),
    ])
    .await
    .unwrap();
    let lib_of = |q: &'static str| {
        let c = c.clone();
        async move { c.search(q, 1).await.unwrap()[0].title.library_id }
    };
    assert_eq!(
        lib_of("Up").await,
        Some(kids),
        "first matching library by id"
    );
    assert_eq!(
        lib_of("Cars").await,
        Some(movies),
        "kids rule is nas-only, so the movies rule takes it"
    );
    assert_eq!(lib_of("Heat").await, Some(movies));
    assert_eq!(lib_of("Nothing").await, None);

    // a library added later takes titles that had none, on the next sight of their files
    let misc = c
        .upsert_library(
            "Misc",
            LibraryKind::Mixed,
            &json!({"path_prefixes": ["misc"]}),
        )
        .await
        .unwrap();
    ing.refresh_libraries().await.unwrap();
    let st = ing
        .ingest_events(vec![ev(
            "debrid",
            "misc/Nothing (1999)/Nothing.1999.1080p.mkv",
            4,
        )])
        .await
        .unwrap();
    assert_eq!(st.unchanged, 1);
    assert_eq!(lib_of("Nothing").await, Some(misc));
    // ... but never takes a title away from the library it has
    ing.ingest_events(vec![ev("debrid", "misc/Heat (1995)/Heat.1995.720p.mkv", 5)])
        .await
        .unwrap();
    assert_eq!(lib_of("Heat").await, Some(movies));
    db.finish().await;
}

#[tokio::test]
async fn existing_show_without_library_gets_one_with_its_seasons_and_episodes() {
    let db = db!();
    let c = &db.cat;
    source(c, "a").await;
    let ing = Ingester::new(c.clone());
    ing.ingest_events(vec![ev("a", "Shows/Lost/Season 01/Lost.S01E01.mkv", 1)])
        .await
        .unwrap();
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE library_id IS NOT NULL")
            .await,
        0
    );
    let lib = c
        .upsert_library(
            "Shows",
            LibraryKind::Shows,
            &json!({"path_prefixes": ["Shows"]}),
        )
        .await
        .unwrap();
    let ing = Ingester::new(c.clone()); // fresh caches
    ing.ingest_events(vec![ev("a", "Shows/Lost/Season 01/Lost.S01E02.mkv", 2)])
        .await
        .unwrap();
    assert_eq!(
        db.count(&format!(
            "SELECT count(*) FROM titles WHERE library_id = {}",
            lib.0
        ))
        .await,
        4,
        "show, season, two episodes"
    );
    db.finish().await;
}

// ---- sources, sync, NATS ---------------------------------------------------------------------

#[tokio::test]
async fn unknown_source_events_are_counted_not_fatal() {
    let db = db!();
    source(&db.cat, "a").await;
    let st = Ingester::new(db.cat.clone())
        .ingest_events(vec![
            ev("ghost", "Movies/X (2000)/X.2000.mkv", 1),
            ev("a", "Movies/Y (2000)/Y.2000.mkv", 1),
        ])
        .await
        .unwrap();
    assert_eq!((st.failed, st.added), (1, 1));
    db.finish().await;
}

#[tokio::test]
async fn sync_local_source_marks_vanished_files_missing() {
    let db = db!();
    let c = &db.cat;
    let dir = tempfile::tempdir().unwrap();
    let write = |rel: &str, n: usize| {
        let p = dir.path().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, vec![1u8; n]).unwrap();
    };
    write("Movies/Alien (1979)/Alien.1979.1080p.mkv", 10);
    write("Movies/Aliens (1986)/Aliens.1986.1080p.mkv", 20);
    write("Shows/Dark/Season 1/Dark.S01E01.mkv", 30);
    let cfg: tachyon_source::SourceConfig =
        serde_json::from_value(json!({"name": "nas", "kind": "local", "root": dir.path()}))
            .unwrap();
    let src = c
        .upsert_source("nas", SourceKind::Local, &json!({"root": dir.path()}))
        .await
        .unwrap();
    let ing = Ingester::new(c.clone());

    let st = ing.sync_source(&cfg).await.unwrap();
    assert_eq!((st.added, st.removed), (3, 0));
    let again = ing.sync_source(&cfg).await.unwrap();
    assert_eq!(
        (again.unchanged, again.added, again.changed, again.removed),
        (3, 0, 0, 0)
    );

    std::fs::remove_file(
        dir.path()
            .join("Movies/Aliens (1986)/Aliens.1986.1080p.mkv"),
    )
    .unwrap();
    write("Shows/Dark/Season 1/Dark.S01E01.mkv", 31); // grew
    let st = ing.sync_source(&cfg).await.unwrap();
    assert_eq!((st.removed, st.changed, st.unchanged), (1, 1, 1));
    assert_eq!(c.available_paths(src).await.unwrap().len(), 2);

    // an unknown source cannot be synced
    let ghost: tachyon_source::SourceConfig =
        serde_json::from_value(json!({"name": "ghost", "kind": "local", "root": dir.path()}))
            .unwrap();
    assert!(matches!(
        ing.sync_source(&ghost).await,
        Err(IngestError::UnknownSource(_))
    ));
    db.finish().await;
}

#[tokio::test]
async fn nats_message_is_decoded_and_ingested() {
    let db = db!();
    let c = &db.cat;
    source(c, "schrodrive").await;
    let ing = Ingester::new(c.clone());
    let st = ing
        .ingest_nats_message(
            &subject_for_source("schrodrive"),
            br#"{"event":"added","path":"Movies/Dune (2021)/Dune.2021.2160p.mkv","size":123456,"etag":"abc","mtime":1772532000}"#,
        )
        .await
        .unwrap();
    assert_eq!(st.added, 1);
    let f = c
        .files_for_title(c.search("Dune", 1).await.unwrap()[0].title.id)
        .await
        .unwrap()
        .pop()
        .unwrap();
    assert_eq!((f.size, f.etag.as_deref()), (123456, Some("abc")));
    assert!(ing
        .ingest_nats_message("tachyon.files.schrodrive", b"garbage")
        .await
        .is_err());
    db.finish().await;
}

#[tokio::test]
async fn two_ingesters_racing_on_the_same_tree_agree() {
    let db = db!();
    let c = &db.cat;
    source(c, "dav").await;
    let s = synth("dav", 150, 8, 2);
    let (a, b) = (Ingester::new(c.clone()), Ingester::new(c.clone()));
    let (ea, eb) = (s.events.clone(), s.events.clone());
    let (ra, rb) = tokio::join!(a.ingest_events(ea), b.ingest_events(eb));
    let (ra, rb) = (ra.unwrap(), rb.unwrap());
    assert_eq!(
        (ra.added + rb.added) as usize,
        s.files,
        "each file is added exactly once"
    );
    assert_eq!(
        db.count("SELECT count(*) FROM files").await as usize,
        s.files
    );
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'movie'")
            .await as usize,
        s.movies
    );
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'show'")
            .await as usize,
        s.shows
    );
    assert_eq!(
        db.count("SELECT count(*) FROM titles WHERE kind = 'episode'")
            .await as usize,
        s.episodes
    );
    db.finish().await;
}

#[tokio::test]
async fn catalog_batch_apis_are_idempotent() {
    let db = db!();
    let c = &db.cat;
    let src = source(c, "a").await;
    let keys = vec![
        TopLevelKey {
            name: "Heat".into(),
            match_key: "heat".into(),
            year: Some(1995),
            library_id: None,
        },
        TopLevelKey {
            name: "Heat".into(),
            match_key: "heat".into(),
            year: Some(1995),
            library_id: None,
        },
        TopLevelKey {
            name: "Heat".into(),
            match_key: "heat".into(),
            year: None,
            library_id: None,
        },
    ];
    let ids = c
        .resolve_top_level_batch(TitleKind::Movie, &keys)
        .await
        .unwrap();
    assert_eq!(ids[0], ids[1]);
    assert_ne!(ids[0], ids[2]);
    assert_eq!(
        ids,
        c.resolve_top_level_batch(TitleKind::Movie, &keys)
            .await
            .unwrap()
    );

    let show = c
        .resolve_top_level_batch(
            TitleKind::Show,
            &[TopLevelKey {
                name: "X".into(),
                match_key: "x".into(),
                year: None,
                library_id: None,
            }],
        )
        .await
        .unwrap()[0];
    let seasons = c
        .upsert_seasons_batch(&[
            SeasonKey { show, number: 1 },
            SeasonKey { show, number: 0 },
            SeasonKey { show, number: 1 },
        ])
        .await
        .unwrap();
    assert_eq!(seasons[0], seasons[2]);
    assert_eq!(c.title(seasons[1]).await.unwrap().unwrap().name, "Specials");
    assert!(
        c.upsert_seasons_batch(&[SeasonKey {
            show: ids[0],
            number: 1
        }])
        .await
        .is_err(),
        "a movie has no seasons"
    );
    let eps = c
        .upsert_episodes_batch(&[EpisodeKey {
            season: seasons[0],
            number: 4,
            absolute_number: Some(4),
            name: None,
            air_date: None,
        }])
        .await
        .unwrap();
    assert_eq!(c.title(eps[0]).await.unwrap().unwrap().name, "Episode 4");

    let f = |p: &str, size, title| FileUpsert {
        path: p.into(),
        size,
        etag: None,
        mtime: None,
        release: json!({}),
        title_id: title,
    };
    let r = c
        .upsert_files_batch(
            src,
            &[
                f("a.mkv", Some(1), Some(eps[0])),
                f("b.mkv", None, None),
                f("a.mkv", Some(2), Some(eps[0])),
            ],
        )
        .await
        .unwrap();
    assert_eq!(r.len(), 3);
    assert_eq!(r[0].id, r[2].id, "the last occurrence of a path wins");
    assert_eq!(c.file(r[0].id).await.unwrap().unwrap().size, 2);
    assert_eq!(c.file(r[1].id).await.unwrap().unwrap().size, 0);
    let r = c
        .upsert_files_batch(src, &[f("a.mkv", Some(2), Some(eps[0]))])
        .await
        .unwrap();
    assert_eq!(r[0].change, FileChange::Unchanged);
    assert_eq!(
        c.mark_files_missing_batch(src, &["a.mkv".into(), "zzz".into()])
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        c.available_paths(src).await.unwrap(),
        vec!["b.mkv".to_string()]
    );
    db.finish().await;
}

/// A tiny WebDAV server: folders `A` and `B` with one file each; `B` can be broken (500s) and
/// `A` emptied.
#[derive(Clone, Default)]
struct MiniDav {
    break_b: std::sync::Arc<std::sync::atomic::AtomicBool>,
    empty_a: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

async fn mini_dav(
    axum::extract::State(s): axum::extract::State<MiniDav>,
    uri: axum::http::Uri,
) -> (axum::http::StatusCode, String) {
    let resp = |href: &str, dir: bool| {
        let rt = if dir {
            "<D:resourcetype><D:collection/></D:resourcetype>"
        } else {
            "<D:resourcetype/><D:getcontentlength>10</D:getcontentlength>"
        };
        format!("<D:response><D:href>{href}</D:href><D:propstat><D:prop>{rt}</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>")
    };
    let rel = uri
        .path()
        .trim_start_matches("/dav")
        .trim_matches('/')
        .to_string();
    let mut body = String::from("<?xml version=\"1.0\"?><D:multistatus xmlns:D=\"DAV:\">");
    match rel.as_str() {
        "" => body += &(resp("/dav/", true) + &resp("/dav/A/", true) + &resp("/dav/B/", true)),
        "A" => {
            body += &resp("/dav/A/", true);
            if !s.empty_a.load(Ordering::SeqCst) {
                body += &resp("/dav/A/Alien.1979.1080p.mkv", false);
            }
        }
        "B" if s.break_b.load(Ordering::SeqCst) => {
            return (axum::http::StatusCode::INTERNAL_SERVER_ERROR, String::new())
        }
        "B" => body += &(resp("/dav/B/", true) + &resp("/dav/B/Aliens.1986.1080p.mkv", false)),
        _ => return (axum::http::StatusCode::NOT_FOUND, String::new()),
    }
    body += "</D:multistatus>";
    (axum::http::StatusCode::MULTI_STATUS, body)
}

#[tokio::test]
async fn webdav_sync_keeps_files_under_unlisted_folders_and_paces() {
    let db = db!();
    let c = &db.cat;
    let dav = MiniDav::default();
    let app = axum::Router::new()
        .fallback(mini_dav)
        .with_state(dav.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/dav", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let cfg: tachyon_source::SourceConfig =
        serde_json::from_value(json!({"name": "dav", "kind": "http", "base_url": url})).unwrap();
    let src = c
        .upsert_source("dav", SourceKind::Http, &json!({}))
        .await
        .unwrap();
    let ing = Ingester::new(c.clone());

    let paced = std::sync::Arc::new(AtomicU32::new(0));
    let p2 = paced.clone();
    let pace = Pace(
        std::sync::Arc::new(move || {
            p2.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {})
        }),
        None,
    );
    let st = ing.sync_source_paced(&cfg, Some(pace)).await.unwrap();
    assert_eq!(st.added, 2);
    assert_eq!(
        paced.load(Ordering::SeqCst),
        3,
        "one wait per folder listing"
    );

    // B can't be listed and A's file is gone: A's file goes missing, B's stays.
    dav.break_b.store(true, Ordering::SeqCst);
    dav.empty_a.store(true, Ordering::SeqCst);
    let st = ing.sync_source(&cfg).await.unwrap();
    assert_eq!(st.removed, 1);
    assert_eq!(
        c.available_paths(src).await.unwrap(),
        ["B/Aliens.1986.1080p.mkv"]
    );
    db.finish().await;
}
