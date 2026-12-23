//! Covers for courses: the picture in a course's folder (`cover.jpg`, or the only image there)
//! becomes the course's poster. Courses without one get a poster made from a still of the first
//! proper lesson: frames are read at several points of the lesson, black frames, flat ones and
//! title cards are dropped by the same scoring films and shows use, and the best is laid out as
//! a poster. A lesson that gives nothing usable is skipped for the next. Courses that already
//! exist without a picture are picked up by the same pass: nobody has to do anything.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use image::RgbImage;
use serde_json::json;
use tachyon_catalog::Catalog;
use tachyon_metadata::ArtStore;
use tachyon_playback::Backend;
use tachyon_source::Source;

use crate::playback::LoopbackBackend;
use crate::App;

/// Pictures bigger than this are not read.
const MAX_BYTES: i64 = 8 << 20;

/// Frames read from each lesson, between these shares of its running time (past the opening
/// titles, before the closing ones).
const LESSON_FRAMES: usize = 10;
const LESSON_FROM: f64 = 0.10;
const LESSON_TO: f64 = 0.85;
/// Lessons tried for one course before giving up until the next retry.
const LESSONS_TRIED: usize = 3;
/// A "proper" lesson runs at least this long; shorter ones (a welcome, a trailer) come after.
const PROPER_MS: i64 = 120_000;

pub fn spawn(app: Arc<App>, catalog: Catalog, art: ArtStore, port: u16, ffmpeg: String) {
    let sources = app.sources.clone();
    let backend = LoopbackBackend {
        app: app.clone(),
        port,
        tokens: None,
    };
    tokio::spawn(async move {
        // let the server settle after a start
        tokio::time::sleep(Duration::from_secs(90)).await;
        let can_grab = tachyon_analysis::ffmpeg::available(&ffmpeg).await;
        if !can_grab {
            tracing::warn!("cannot run {ffmpeg}: course covers from lessons are off");
        }
        loop {
            match pass(&catalog, &sources, &art).await {
                Ok(n) if n > 0 => tracing::info!(covers = n, "course covers set"),
                Ok(_) => {}
                Err(e) => tracing::warn!("course covers: {e}"),
            }
            // one course after another from a lesson's frames, only while nobody is watching
            loop {
                if !can_grab {
                    break;
                }
                if crate::posters::busy(&app) {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    continue;
                }
                match lesson_pass(&catalog, &art, &backend, &ffmpeg).await {
                    Ok(Some(true)) => {}
                    Ok(Some(false)) => tokio::time::sleep(Duration::from_secs(20)).await,
                    Ok(None) => break,
                    Err(e) => {
                        tracing::warn!("course covers from lessons: {e}");
                        break;
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(300)).await;
        }
    });
}

/// One lesson's video: (source name, path, duration ms).
type Lesson = (String, String, i64);

/// Courses with no picture whose folder gave none (or whose folder picture could not be read),
/// not tried in the last two weeks: (title id, name, instructor), newest first.
async fn courses_without_picture(
    catalog: &Catalog,
) -> Result<Vec<(i64, String, Option<String>)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT t.id, t.name, ci.instructor
         FROM course_info ci
         JOIN titles t ON t.id = ci.title_id
         WHERE t.kind = 'show'
           AND coalesce(t.metadata->>'poster', '') = ''
           AND (ci.detected->>'cover' IS NULL OR ci.detected->>'cover' = ci.detected->>'coverTried')
           AND coalesce((ci.detected->>'frameTriedAt')::timestamptz, 'epoch') < now() - interval '14 days'
         ORDER BY t.added_at DESC
         LIMIT 5",
    )
    .fetch_all(catalog.pool())
    .await
}

/// A course's lessons, the ones that can be read first: proper lessons (two minutes or more)
/// before short ones, then in section and lesson order.
async fn first_lessons(catalog: &Catalog, course: i64) -> Result<Vec<Lesson>, sqlx::Error> {
    sqlx::query_as(
        "SELECT s.name, f.path, f.duration_ms
         FROM titles se
         JOIN titles e ON e.parent_id = se.id AND e.kind = 'episode'
         JOIN files f ON f.title_id = e.id
         JOIN sources s ON s.id = f.source_id
         WHERE se.parent_id = $1 AND se.kind = 'season'
           AND f.state = 'available' AND NOT f.suppressed AND f.duration_ms > 30000
         ORDER BY f.duration_ms < $2, se.season_number, e.episode_number, f.size DESC
         LIMIT $3",
    )
    .bind(course)
    .bind(PROPER_MS)
    .bind(LESSONS_TRIED as i64)
    .fetch_all(catalog.pool())
    .await
}

/// The course's poster from the first lesson that gives a usable still: `None` when none does.
async fn poster_from_lessons<F, Fut>(
    lessons: &[Lesson],
    title: &str,
    instructor: Option<&str>,
    grab: F,
) -> Option<RgbImage>
where
    F: Fn(String, String, i64) -> Fut,
    Fut: Future<Output = Vec<RgbImage>>,
{
    for (source, path, ms) in lessons {
        let frames = grab(source.clone(), path.clone(), *ms).await;
        if frames.len() < 3 {
            continue;
        }
        let info = tachyon_poster::Info {
            title: title.to_owned(),
            year: None,
            kind: tachyon_poster::Kind::Show,
            label: instructor.map(str::to_owned),
            tagline: None,
        };
        let made = tokio::task::spawn_blocking(move || tachyon_poster::make(&frames, &info, None))
            .await
            .ok()
            .flatten();
        if made.is_some() {
            return made;
        }
    }
    None
}

/// Makes the picture of one course from its first lesson. `Some(true)` when a poster was set,
/// `Some(false)` when that course gave none (tried, and not again for two weeks), `None` when
/// no course is waiting.
async fn lesson_pass(
    catalog: &Catalog,
    art: &ArtStore,
    backend: &LoopbackBackend,
    ffmpeg: &str,
) -> anyhow::Result<Option<bool>> {
    let Some((id, name, instructor)) = courses_without_picture(catalog).await?.into_iter().next()
    else {
        return Ok(None);
    };
    // tried, whatever comes of it
    sqlx::query(
        "UPDATE course_info SET detected = detected || jsonb_build_object('frameTriedAt', now()) WHERE title_id = $1",
    )
    .bind(id)
    .execute(catalog.pool())
    .await?;
    let lessons = first_lessons(catalog, id).await?;
    let img = poster_from_lessons(
        &lessons,
        &name,
        instructor.as_deref(),
        |source, path, ms| {
            let url = crate::playback::background_url(backend.loopback_url(&source, &path));
            let ffmpeg = ffmpeg.to_owned();
            async move {
                crate::posters::grab_frames_between(
                    &ffmpeg,
                    &url,
                    ms as u64,
                    LESSON_FRAMES,
                    LESSON_FROM,
                    LESSON_TO,
                )
                .await
            }
        },
    )
    .await;
    let Some(img) = img else {
        return Ok(Some(false));
    };
    store_poster(catalog, art, id, &img).await?;
    tracing::info!(course = %name, "made a course picture from its first lesson");
    Ok(Some(true))
}

/// Saves `img` as the course's poster, if its slot is still empty.
async fn store_poster(
    catalog: &Catalog,
    art: &ArtStore,
    id: i64,
    img: &RgbImage,
) -> anyhow::Result<()> {
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 88).encode_image(img)?;
    let key = art.put(&jpeg).await?;
    let mut set = json!({ "poster": tachyon_metadata::art::url_for(&key), "posterGenerated": true, "posterDirected": false });
    if let Ok((bg, ink)) = art.palette(&key).await {
        set["bg"] = json!(bg);
        set["ink"] = json!(ink);
    }
    // only if the slot is still empty: a folder picture may have arrived meanwhile
    sqlx::query("UPDATE titles SET metadata = metadata || $2::jsonb, updated_at = now() WHERE id = $1 AND coalesce(metadata->>'poster', '') = ''")
        .bind(id)
        .bind(set)
        .execute(catalog.pool())
        .await?;
    Ok(())
}

/// Sets the poster of every course whose folder picture is new. Each picture is tried once.
async fn pass(
    catalog: &Catalog,
    sources: &HashMap<String, Arc<Source>>,
    art: &ArtStore,
) -> anyhow::Result<usize> {
    let rows: Vec<(i64, String, String, i64)> = sqlx::query_as(
        "SELECT ci.title_id, s.name, ci.detected->>'cover', coalesce(f.size, 0)
         FROM course_info ci
         JOIN titles t ON t.id = ci.title_id
         JOIN sources s ON s.id = ci.source_id
         LEFT JOIN files f ON f.source_id = ci.source_id AND f.path = ci.detected->>'cover'
         WHERE ci.detected->>'cover' IS NOT NULL
           AND ci.detected->>'cover' IS DISTINCT FROM ci.detected->>'coverTried'
           AND (coalesce(t.metadata->>'poster', '') = '' OR t.metadata->>'posterGenerated' = 'true')
         LIMIT 50",
    )
    .fetch_all(catalog.pool())
    .await?;
    let mut set = 0;
    for (title, source, path, size) in rows {
        let done = async {
            let src = sources.get(&source)?;
            if size > MAX_BYTES {
                return None;
            }
            let len = if size > 0 { size as usize } else { 1 << 20 };
            let bytes = src.read(&path, 0, len).await.ok()?;
            let key = art.put(&bytes).await.ok()?;
            Some(key)
        }
        .await;
        if let Some(key) = &done {
            sqlx::query(
                "UPDATE titles SET metadata = metadata || jsonb_build_object('poster', $2::text, 'posterGenerated', false), updated_at = now()
                 WHERE id = $1",
            )
            .bind(title)
            .bind(tachyon_metadata::art::url_for(key))
            .execute(catalog.pool())
            .await?;
            set += 1;
        }
        // tried, whatever came of it: a broken picture is not read again until the folder's changes
        sqlx::query(
            "UPDATE course_info SET detected = detected || jsonb_build_object('coverTried', detected->>'cover') WHERE title_id = $1",
        )
        .bind(title)
        .execute(catalog.pool())
        .await?;
    }
    Ok(set)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
    use std::str::FromStr;
    use tachyon_catalog::{LibraryKind, SourceKind};
    use tachyon_ingest::{FileEvent, Ingester};
    use tachyon_source::{SourceConfig, SourceKind as CfgKind};

    /// A course folder with a picture becomes a course with that picture as its poster; asking
    /// again does nothing. Needs `TACHYON_TEST_DATABASE_URL` (skipped with a note otherwise).
    #[tokio::test]
    async fn the_picture_in_the_folder_becomes_the_poster() {
        let Ok(url) = std::env::var("TACHYON_TEST_DATABASE_URL") else {
            eprintln!("SKIP: TACHYON_TEST_DATABASE_URL not set");
            return;
        };
        let opts = PgConnectOptions::from_str(&url).unwrap();
        let admin = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(opts.clone())
            .await
            .unwrap();
        let name = format!("tachyon_covers_{}", std::process::id());
        sqlx::query(&format!("CREATE DATABASE {name}"))
            .execute(&admin)
            .await
            .unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(opts.database(&name))
            .await
            .unwrap();
        let cat = Catalog::from_pool(pool);
        cat.migrate().await.unwrap();

        let dir = std::env::temp_dir().join(format!("tachyon-covers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("edu/Rust Course")).unwrap();
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 8, image::Rgb([200, 30, 30]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        std::fs::write(dir.join("edu/Rust Course/cover.png"), png.get_ref()).unwrap();
        let src = Source::new(SourceConfig {
            name: "disk".into(),
            kind: CfgKind::Local,
            base_url: String::new(),
            root: Some(dir.clone()),
            user: None,
            password: None,
            max_connections: 2,
            start_chunk_seconds: None,
            slow_ms: None,
            link_cache_secs: None,
            requests_per_minute: None,
        })
        .unwrap();
        cat.upsert_source("disk", SourceKind::Local, &json!({}))
            .await
            .unwrap();
        cat.upsert_library(
            "Courses",
            LibraryKind::Courses,
            &json!({"rules": [{"sources": ["disk"], "path_prefixes": ["edu"]}]}),
        )
        .await
        .unwrap();
        let ingest = Ingester::new(cat.clone());
        ingest.refresh_libraries().await.unwrap();
        let size = png.get_ref().len() as u64;
        ingest
            .ingest_events(vec![
                FileEvent::added("disk", "edu/Rust Course/01 Intro.mp4", Some(10)),
                FileEvent::added("disk", "edu/Rust Course/cover.png", Some(size)),
            ])
            .await
            .unwrap();
        let art_dir = dir.join("art");
        let art = ArtStore::new(&art_dir).unwrap();
        let sources = HashMap::from([("disk".to_string(), Arc::new(src))]);

        assert_eq!(pass(&cat, &sources, &art).await.unwrap(), 1);
        let poster: String =
            sqlx::query_scalar("SELECT metadata->>'poster' FROM titles WHERE kind = 'show'")
                .fetch_one(cat.pool())
                .await
                .unwrap();
        let key = tachyon_metadata::art::key_from_url(&poster)
            .expect("an art url")
            .to_owned();
        assert!(
            art.variant(&key, None).await.is_ok(),
            "the picture is in the art store"
        );
        // tried once
        assert_eq!(pass(&cat, &sources, &art).await.unwrap(), 0);

        cat.pool().close().await;
        let _ = sqlx::query(&format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"))
            .execute(&admin)
            .await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn flat(r: u8, g: u8, b: u8) -> RgbImage {
        RgbImage::from_pixel(640, 360, image::Rgb([r, g, b]))
    }

    /// A lively frame, different for each `n`.
    fn scene(n: u32) -> RgbImage {
        RgbImage::from_fn(640, 360, |x, y| {
            let v = ((x * (7 + n) + y * (3 + n)) % 256) as u8;
            image::Rgb([v, (v / 2).wrapping_add((n * 40) as u8), 255 - v / 3])
        })
    }

    /// A lesson that opens on black and a title card gives nothing: the next lesson is read, and
    /// the first one is not tried again.
    #[tokio::test]
    async fn a_lesson_of_black_and_title_cards_is_skipped() {
        let lessons: Vec<Lesson> = vec![
            ("disk".into(), "a/01.mp4".into(), 600_000),
            ("disk".into(), "a/02.mp4".into(), 600_000),
        ];
        let seen = std::sync::Mutex::new(Vec::new());
        let img = poster_from_lessons(&lessons, "Rust Course", Some("Ann"), |_s, path, _ms| {
            seen.lock().unwrap().push(path.clone());
            async move {
                if path.ends_with("01.mp4") {
                    vec![
                        flat(0, 0, 0),
                        flat(2, 2, 2),
                        flat(20, 30, 90),
                        flat(20, 30, 90),
                    ]
                } else {
                    vec![
                        flat(0, 0, 0),
                        scene(1),
                        scene(2),
                        scene(3),
                        flat(20, 30, 90),
                    ]
                }
            }
        })
        .await;
        let img = img.expect("the second lesson has usable frames");
        assert_eq!(
            (img.width(), img.height()),
            (tachyon_poster::W, tachyon_poster::H)
        );
        assert_eq!(*seen.lock().unwrap(), vec!["a/01.mp4", "a/02.mp4"]);

        // the first good lesson wins: the second is not read
        let seen = std::sync::Mutex::new(Vec::new());
        let img = poster_from_lessons(&lessons, "Rust Course", None, |_s, path, _ms| {
            seen.lock().unwrap().push(path);
            async move { vec![scene(1), scene(2), scene(3)] }
        })
        .await;
        assert!(img.is_some());
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn nothing_usable_gives_no_poster() {
        let lessons: Vec<Lesson> = vec![("disk".into(), "a/01.mp4".into(), 600_000)];
        let img = poster_from_lessons(&lessons, "Rust Course", None, |_s, _p, _m| async {
            vec![
                flat(0, 0, 0),
                flat(0, 0, 0),
                flat(15, 15, 15),
                flat(255, 255, 255),
            ]
        })
        .await;
        assert!(img.is_none());
        // too few frames read (ffmpeg failed on most seeks)
        let img = poster_from_lessons(&lessons, "Rust Course", None, |_s, _p, _m| async {
            vec![scene(1)]
        })
        .await;
        assert!(img.is_none());
    }

    /// Courses without a picture are found (newest first), their lessons come proper-first in
    /// order, a stored poster takes them off the list, and so does a recent try. Runs the SQL
    /// with rows. Needs `TACHYON_TEST_DATABASE_URL` (skipped with a note otherwise).
    #[tokio::test]
    async fn courses_without_a_picture_are_found_and_their_lessons_ordered() {
        let Ok(url) = std::env::var("TACHYON_TEST_DATABASE_URL") else {
            eprintln!("SKIP: TACHYON_TEST_DATABASE_URL not set");
            return;
        };
        let opts = PgConnectOptions::from_str(&url).unwrap();
        let admin = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(opts.clone())
            .await
            .unwrap();
        let name = format!("tachyon_covers_frames_{}", std::process::id());
        sqlx::query(&format!("CREATE DATABASE {name}"))
            .execute(&admin)
            .await
            .unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(opts.database(&name))
            .await
            .unwrap();
        let cat = Catalog::from_pool(pool);
        cat.migrate().await.unwrap();
        cat.upsert_source("disk", SourceKind::Local, &json!({}))
            .await
            .unwrap();
        cat.upsert_library(
            "Courses",
            LibraryKind::Courses,
            &json!({"rules": [{"sources": ["disk"], "path_prefixes": ["edu"]}]}),
        )
        .await
        .unwrap();
        let ingest = Ingester::new(cat.clone());
        ingest.refresh_libraries().await.unwrap();
        ingest
            .ingest_events(vec![
                FileEvent::added(
                    "disk",
                    "edu/Rust Course/Section 01 Basics/01 Welcome.mp4",
                    Some(10),
                ),
                FileEvent::added(
                    "disk",
                    "edu/Rust Course/Section 01 Basics/02 Variables.mp4",
                    Some(10),
                ),
                FileEvent::added(
                    "disk",
                    "edu/Rust Course/Section 02 More/01 Traits.mp4",
                    Some(10),
                ),
                FileEvent::added(
                    "disk",
                    "edu/Go Course/Section 01 Start/01 Hello.mp4",
                    Some(10),
                ),
            ])
            .await
            .unwrap();
        // durations: the welcome is a minute, the rest are proper lessons; the Go course's file
        // is too short to read at all
        for (path, ms) in [
            ("edu/Rust Course/Section 01 Basics/01 Welcome.mp4", 60_000),
            (
                "edu/Rust Course/Section 01 Basics/02 Variables.mp4",
                600_000,
            ),
            ("edu/Rust Course/Section 02 More/01 Traits.mp4", 900_000),
            ("edu/Go Course/Section 01 Start/01 Hello.mp4", 10_000),
        ] {
            sqlx::query("UPDATE files SET duration_ms = $2 WHERE path = $1")
                .bind(path)
                .bind(ms)
                .execute(cat.pool())
                .await
                .unwrap();
        }

        let wanted = courses_without_picture(&cat).await.unwrap();
        assert_eq!(wanted.len(), 2, "both courses lack a picture: {wanted:?}");
        let rust = wanted
            .iter()
            .find(|c| c.1.contains("Rust"))
            .expect("the Rust course")
            .0;
        let go = wanted.iter().find(|c| c.1.contains("Go")).unwrap().0;

        let lessons = first_lessons(&cat, rust).await.unwrap();
        let paths: Vec<&str> = lessons.iter().map(|l| l.1.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "edu/Rust Course/Section 01 Basics/02 Variables.mp4",
                "edu/Rust Course/Section 02 More/01 Traits.mp4",
                "edu/Rust Course/Section 01 Basics/01 Welcome.mp4",
            ],
            "proper lessons first, in section and lesson order, the short welcome last"
        );
        assert!(lessons.iter().all(|l| l.0 == "disk"));
        assert!(first_lessons(&cat, go).await.unwrap().is_empty());

        // a poster takes a course off the list
        let dir =
            std::env::temp_dir().join(format!("tachyon-covers-frames-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let art = ArtStore::new(&dir).unwrap();
        store_poster(&cat, &art, rust, &scene(1)).await.unwrap();
        let (poster, generated): (String, String) = sqlx::query_as(
            "SELECT metadata->>'poster', metadata->>'posterGenerated' FROM titles WHERE id = $1",
        )
        .bind(rust)
        .fetch_one(cat.pool())
        .await
        .unwrap();
        assert!(tachyon_metadata::art::key_from_url(&poster).is_some());
        assert_eq!(generated, "true");
        let wanted = courses_without_picture(&cat).await.unwrap();
        assert_eq!(wanted.iter().map(|c| c.0).collect::<Vec<_>>(), vec![go]);
        // a later picture does not overwrite the one there
        sqlx::query(
            "UPDATE titles SET metadata = metadata || '{\"poster\": \"keep\"}' WHERE id = $1",
        )
        .bind(rust)
        .execute(cat.pool())
        .await
        .unwrap();
        store_poster(&cat, &art, rust, &scene(2)).await.unwrap();
        let kept: String =
            sqlx::query_scalar("SELECT metadata->>'poster' FROM titles WHERE id = $1")
                .bind(rust)
                .fetch_one(cat.pool())
                .await
                .unwrap();
        assert_eq!(kept, "keep");

        // a recent try keeps a course off the list for two weeks; an old one does not
        sqlx::query("UPDATE course_info SET detected = detected || jsonb_build_object('frameTriedAt', now()) WHERE title_id = $1")
            .bind(go)
            .execute(cat.pool())
            .await
            .unwrap();
        assert!(courses_without_picture(&cat).await.unwrap().is_empty());
        sqlx::query("UPDATE course_info SET detected = detected || jsonb_build_object('frameTriedAt', now() - interval '15 days') WHERE title_id = $1")
            .bind(go)
            .execute(cat.pool())
            .await
            .unwrap();
        assert_eq!(courses_without_picture(&cat).await.unwrap().len(), 1);
        // a course whose folder picture has not been tried yet is left to the folder pass
        sqlx::query("UPDATE course_info SET detected = detected || jsonb_build_object('cover', 'edu/Go Course/cover.png') WHERE title_id = $1")
            .bind(go)
            .execute(cat.pool())
            .await
            .unwrap();
        assert!(courses_without_picture(&cat).await.unwrap().is_empty());
        sqlx::query("UPDATE course_info SET detected = detected || jsonb_build_object('coverTried', 'edu/Go Course/cover.png') WHERE title_id = $1")
            .bind(go)
            .execute(cat.pool())
            .await
            .unwrap();
        assert_eq!(courses_without_picture(&cat).await.unwrap().len(), 1);

        cat.pool().close().await;
        let _ = sqlx::query(&format!("DROP DATABASE IF EXISTS {name} WITH (FORCE)"))
            .execute(&admin)
            .await;
        let _ = std::fs::remove_dir_all(&dir);
    }
}
