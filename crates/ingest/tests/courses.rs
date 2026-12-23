//! Courses libraries against a real Postgres (`TACHYON_TEST_DATABASE_URL`, skipped with a note
//! otherwise): files become courses, sections and lessons; downloads attach; a rescan keeps
//! progress; what an older scan made of the same files is converted and cleaned up.

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::json;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_catalog::*;
use tachyon_ingest::FileEvent;
use tachyon_ingest::*;

static N: AtomicU32 = AtomicU32::new(0);

struct Db {
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
}

impl Db {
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
            "tachyon_c_{}_{}",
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

    async fn rows<T: for<'r> sqlx::FromRow<'r, sqlx::postgres::PgRow> + Send + Unpin>(
        &self,
        sql: &str,
    ) -> Vec<T> {
        sqlx::query_as(sql)
            .fetch_all(self.cat.pool())
            .await
            .unwrap()
    }

    async fn names(&self, sql: &str) -> Vec<String> {
        sqlx::query_scalar(sql)
            .fetch_all(self.cat.pool())
            .await
            .unwrap()
    }

    async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(self.cat.pool())
            .await
            .unwrap()
    }
}

macro_rules! db {
    () => {
        match Db::new().await {
            Some(d) => d,
            None => return,
        }
    };
}

fn ev(path: &str) -> FileEvent {
    FileEvent::added("disk", path, Some(1000))
}

async fn setup(d: &Db, with_courses: bool) -> Ingester {
    d.cat
        .upsert_source("disk", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    d.cat
        .upsert_library(
            "Everything",
            LibraryKind::Mixed,
            &json!({"rules": [{"all": true}]}),
        )
        .await
        .unwrap();
    if with_courses {
        d.cat
            .upsert_library(
                "Courses",
                LibraryKind::Courses,
                &json!({"rules": [{"sources": ["disk"], "path_prefixes": ["misc/edu"]}]}),
            )
            .await
            .unwrap();
    }
    let i = Ingester::new(d.cat.clone());
    i.refresh_libraries().await.unwrap();
    i
}

const COURSE: &str = "misc/edu/Udemy - Python Bootcamp [FreeCourseSite.com]";

fn course_events() -> Vec<FileEvent> {
    [
        "Section 10 - Wrap up/001 Goodbye.mp4",
        "Section 2 - Basics/10. Ten.mp4",
        "Section 2 - Basics/2. Two.mp4",
        "Section 2 - Basics/2. Two.en.srt",
        "Section 2 - Basics/Source Code/basics.zip",
        "Section 1 - Intro/001 Welcome.mp4",
        "Section 1 - Intro/001 Welcome - slides.pdf",
        "Section 1 - Intro/Tutorial downloaded from FreeCourseSite.txt",
        "cover.jpg",
        "Syllabus.pdf",
    ]
    .iter()
    .map(|p| ev(&format!("{COURSE}/{p}")))
    .collect()
}

#[tokio::test]
async fn files_in_a_courses_library_become_a_course() {
    let d = db!();
    let i = setup(&d, true).await;
    // an ordinary film beside the courses is untouched
    let mut evs = course_events();
    evs.push(ev("movies/Heat (1995)/Heat.1995.1080p.mkv"));
    let stats = i.ingest_events(evs).await.unwrap();
    assert_eq!(stats.courses, 9, "the download notice is junk");

    // one show (the course), no movies from the lessons
    let shows: Vec<(String, String, bool)> = d
        .rows("SELECT name, metadata->>'matchSource', playable FROM titles WHERE kind = 'show'")
        .await;
    assert_eq!(
        shows,
        [("Python Bootcamp".to_owned(), "course".to_owned(), true)]
    );
    assert_eq!(
        d.count("SELECT count(*) FROM titles WHERE kind = 'movie'")
            .await,
        1,
        "only Heat"
    );
    // never sent to TMDB, never in Review
    let (matched, reviewed): (Option<String>, Option<String>) = sqlx::query_as(
        "SELECT metadata->>'tmdbMatched', metadata->>'matchReviewed' FROM titles WHERE kind = 'show'",
    )
    .fetch_one(d.cat.pool())
    .await
    .unwrap();
    assert_eq!(
        (matched.as_deref(), reviewed.as_deref()),
        (Some("false"), Some("true"))
    );

    // sections in natural order, lessons in natural order, tidied
    let secs: Vec<(i32, String)> = d
        .rows("SELECT season_number, name FROM titles WHERE kind = 'season' ORDER BY season_number")
        .await;
    assert_eq!(
        secs,
        [
            (1, "Intro".to_owned()),
            (2, "Basics".to_owned()),
            (3, "Wrap up".to_owned())
        ]
    );
    let lessons: Vec<(i32, i32, String)> = d
        .rows(
            "SELECT s.season_number, e.episode_number, e.name FROM titles e JOIN titles s ON s.id = e.parent_id
             WHERE e.kind = 'episode' ORDER BY 1, 2",
        )
        .await;
    assert_eq!(
        lessons,
        [
            (1, 1, "Welcome".to_owned()),
            (2, 1, "Two".to_owned()),
            (2, 2, "Ten".to_owned()),
            (3, 1, "Goodbye".to_owned()),
        ]
    );
    // every lesson has its file, and the files are course files (out of the probe's "media" skip, for videos)
    assert_eq!(d.count("SELECT count(*) FROM files f JOIN titles e ON e.id = f.title_id WHERE e.kind = 'episode'").await, 4);
    assert_eq!(
        d.count("SELECT count(*) FROM files WHERE release ? 'course' AND NOT release ? 'media'")
            .await,
        4
    );
    assert_eq!(
        d.count("SELECT count(*) FROM files WHERE release->>'media' = 'resource'")
            .await,
        5
    );

    // downloads: on the lesson, the section, the course; junk and the cover are not listed
    let mut res: Vec<(String, String, Option<String>, Option<String>)> = d
        .rows(
            "SELECT r.name, r.kind, l.name, s.name FROM course_resources r
             LEFT JOIN titles l ON l.id = r.lesson_id LEFT JOIN titles s ON s.id = r.section_id",
        )
        .await;
    res.sort();
    let want = |n: &str, k: &str, l: Option<&str>, s: Option<&str>| {
        (
            n.to_owned(),
            k.to_owned(),
            l.map(str::to_owned),
            s.map(str::to_owned),
        )
    };
    let mut expected = vec![
        want("2. Two.en.srt", "subtitle", Some("Two"), None),
        want("001 Welcome - slides.pdf", "pdf", Some("Welcome"), None),
        want("Syllabus.pdf", "pdf", None, None),
        want("basics.zip", "archive", None, Some("Basics")),
    ];
    expected.sort();
    assert_eq!(res, expected);
    let (cover, folder): (Option<String>, String) =
        sqlx::query_as("SELECT detected->>'cover', folder FROM course_info")
            .fetch_one(d.cat.pool())
            .await
            .unwrap();
    assert_eq!(folder, COURSE);
    assert_eq!(
        cover.as_deref(),
        Some(format!("{COURSE}/cover.jpg").as_str())
    );
    d.finish().await;
}

#[tokio::test]
async fn a_rescan_keeps_progress_when_sections_move() {
    let d = db!();
    let i = setup(&d, true).await;
    i.ingest_events(course_events()).await.unwrap();
    let ids = |name: &'static str| {
        let cat = d.cat.clone();
        async move {
            sqlx::query_scalar::<_, i64>(
                "SELECT id FROM titles WHERE kind = 'episode' AND name = $1",
            )
            .bind(name)
            .fetch_one(cat.pool())
            .await
            .unwrap()
        }
    };
    let (welcome, two, ten) = (ids("Welcome").await, ids("Two").await, ids("Ten").await);
    let user = d.cat.create_user("sam", "x", &json!({})).await.unwrap();
    let profile = d.cat.upsert_profile(user, "sam").await.unwrap();
    d.cat
        .set_watch_state(profile, TitleId(welcome), 0, true)
        .await
        .unwrap();
    d.cat
        .set_watch_state(profile, TitleId(two), 120_000, false)
        .await
        .unwrap();

    // a new section turns up before the others, a lesson is added in the middle of a section, and
    // the same files are scanned again
    let mut evs = course_events();
    evs.push(ev(&format!("{COURSE}/Section 0 - Welcome/001 Hello.mp4")));
    evs.push(ev(&format!("{COURSE}/Section 2 - Basics/5. Five.mp4")));
    let stats = i.ingest_events(evs).await.unwrap();
    assert_eq!(stats.added, 2);

    assert_eq!(ids("Welcome").await, welcome);
    assert_eq!(ids("Two").await, two);
    assert_eq!(ids("Ten").await, ten);
    let lessons: Vec<(i32, i32, String)> = d
        .rows(
            "SELECT s.season_number, e.episode_number, e.name FROM titles e JOIN titles s ON s.id = e.parent_id
             WHERE e.kind = 'episode' AND e.episode_number > 0 AND s.season_number > 0 ORDER BY 1, 2",
        )
        .await;
    assert_eq!(
        lessons,
        [
            (1, 1, "Hello".to_owned()),
            (2, 1, "Welcome".to_owned()),
            (3, 1, "Two".to_owned()),
            (3, 2, "Five".to_owned()),
            (3, 3, "Ten".to_owned()),
            (4, 1, "Goodbye".to_owned()),
        ]
    );
    let (played, pos): (bool, i64) = sqlx::query_as(
        "SELECT played, position_ms FROM watch_state WHERE profile_id = $1 AND title_id = $2",
    )
    .bind(profile.0)
    .bind(welcome)
    .fetch_one(d.cat.pool())
    .await
    .unwrap();
    assert!(played && pos == 0);
    let pos: i64 = sqlx::query_scalar(
        "SELECT position_ms FROM watch_state WHERE profile_id = $1 AND title_id = $2",
    )
    .bind(profile.0)
    .bind(two)
    .fetch_one(d.cat.pool())
    .await
    .unwrap();
    assert_eq!(pos, 120_000);
    // still one course, scanning again changes nothing
    assert_eq!(
        d.count("SELECT count(*) FROM titles WHERE kind = 'show'")
            .await,
        1
    );
    let again = i.ingest_events(course_events()).await.unwrap();
    assert_eq!((again.added, again.changed), (0, 0));
    d.finish().await;
}

#[tokio::test]
async fn removed_files_leave_the_lesson_list_and_the_downloads() {
    let d = db!();
    let i = setup(&d, true).await;
    i.ingest_events(course_events()).await.unwrap();
    i.ingest_events(vec![
        FileEvent::removed("disk", format!("{COURSE}/Section 2 - Basics/10. Ten.mp4")),
        FileEvent::removed("disk", format!("{COURSE}/Syllabus.pdf")),
    ])
    .await
    .unwrap();
    // the lesson's title stays (it holds people's progress) but has no available file, and its section list shrinks
    assert_eq!(
        d.count("SELECT count(*) FROM titles e WHERE e.kind = 'episode' AND EXISTS (SELECT 1 FROM files f WHERE f.title_id = e.id AND f.state = 'available')").await,
        3
    );
    assert_eq!(
        d.count("SELECT count(*) FROM course_resources WHERE name = 'Syllabus.pdf'")
            .await,
        0
    );
    assert_eq!(d.count("SELECT count(*) FROM course_resources").await, 3);
    // it comes back: same lesson, same title
    i.ingest_events(vec![ev(&format!(
        "{COURSE}/Section 2 - Basics/10. Ten.mp4"
    ))])
    .await
    .unwrap();
    assert_eq!(
        d.count("SELECT count(*) FROM titles WHERE kind = 'episode'")
            .await,
        4
    );
    assert_eq!(
        d.count("SELECT count(*) FROM titles e WHERE e.kind = 'episode' AND e.episode_number > 0 AND EXISTS (SELECT 1 FROM files f WHERE f.title_id = e.id AND f.state = 'available')").await,
        4
    );
    d.finish().await;
}

#[tokio::test]
async fn an_existing_library_is_converted_and_what_is_left_behind_is_removed() {
    let d = db!();
    // before there was a Courses library, the lessons were read as films, and the folder as a show
    let i = setup(&d, false).await;
    i.ingest_events(vec![
        ev("misc/edu/C One/001 Intro.mp4"),
        ev("misc/edu/C One/002 Setup.mp4"),
        ev("misc/edu/Some.Show.S01E01.1080p.mkv"),
        ev("misc/edu/Shows/Heat 1995 Special/Heat.1995.1080p.mkv"),
        ev("movies/Heat (1995)/Heat.1995.1080p.mkv"),
    ])
    .await
    .unwrap();
    let before = d.count("SELECT count(*) FROM titles WHERE kind IN ('movie', 'show') AND library_id IS NOT NULL").await;
    assert!(before >= 3);
    let some = d
        .count("SELECT count(*) FROM titles WHERE kind = 'movie'")
        .await;
    assert!(some >= 2);

    // the library is added
    d.cat
        .upsert_library(
            "Courses",
            LibraryKind::Courses,
            &json!({"rules": [{"sources": ["disk"], "path_prefixes": ["misc/edu"]}]}),
        )
        .await
        .unwrap();
    i.refresh_libraries().await.unwrap();
    let r = i.convert_course_libraries().await.unwrap();
    assert!(r.files >= 3, "{r:?}");
    assert_eq!(r.sources, ["disk"]);
    assert!(r.courses >= 2, "{r:?}");

    // the course exists; nothing of misc/edu is a film or show of its own any more
    let names = d
        .names("SELECT name FROM titles WHERE kind = 'show' ORDER BY name")
        .await;
    assert!(names.contains(&"C One".to_owned()), "{names:?}");
    assert_eq!(
        d.count("SELECT count(*) FROM titles t WHERE t.kind IN ('movie', 'show') AND NOT EXISTS (SELECT 1 FROM course_info c WHERE c.title_id = t.id) AND EXISTS (SELECT 1 FROM files f JOIN titles e ON e.id = f.title_id WHERE f.path LIKE 'misc/edu/%' AND (e.id = t.id OR e.parent_id = t.id))").await,
        0
    );
    // films outside the folder stay
    assert_eq!(
        d.count("SELECT count(*) FROM titles WHERE kind = 'movie' AND name = 'Heat'")
            .await,
        1
    );
    // no empty shells: every show, season and movie has something under it
    assert_eq!(
        d.count("SELECT count(*) FROM titles t WHERE t.kind = 'movie' AND NOT EXISTS (SELECT 1 FROM files f WHERE f.title_id = t.id)").await,
        0
    );
    assert_eq!(
        d.count("SELECT count(*) FROM titles t WHERE t.kind IN ('show', 'season') AND NOT EXISTS (SELECT 1 FROM titles c WHERE c.parent_id = t.id)").await,
        0
    );
    // converting again finds nothing to do
    let again = i.convert_course_libraries().await.unwrap();
    assert_eq!(again.files, 0);
    d.finish().await;
}

#[tokio::test]
async fn two_courses_with_one_name_stay_apart() {
    let d = db!();
    let i = setup(&d, true).await;
    i.ingest_events(vec![
        ev("misc/edu/Programming/Python Bootcamp/01 - Intro/01 a.mp4"),
        ev("misc/edu/Design/Python Bootcamp/01 - Intro/01 a.mp4"),
    ])
    .await
    .unwrap();
    let names = d
        .names("SELECT name FROM titles WHERE kind = 'show' ORDER BY name")
        .await;
    assert_eq!(names.len(), 2, "{names:?}");
    assert_ne!(names[0], names[1]);
    assert!(names.iter().any(|n| n == "Python Bootcamp"));
    // scanning again keeps both
    i.ingest_events(vec![ev(
        "misc/edu/Design/Python Bootcamp/01 - Intro/01 a.mp4",
    )])
    .await
    .unwrap();
    assert_eq!(
        d.count("SELECT count(*) FROM titles WHERE kind = 'show'")
            .await,
        2
    );
    d.finish().await;
}
