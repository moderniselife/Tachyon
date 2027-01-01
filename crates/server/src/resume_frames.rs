//! Pictures for Continue watching cards that have none. A film or episode with no still, backdrop
//! or poster, and no scrub previews yet, would show a plain colour card; the previews can take
//! days on remote files. So when somebody stops watching, one frame is cut out of the file where
//! they stopped: a seek (`-ss` before `-i`), which is a few reads, not the whole file. It is kept
//! as artwork (`resume_frames`) and the API uses it as the card's thumbnail until the title has
//! previews, whose frame then takes over (and these rows are deleted).
//!
//! The same pass looks for what the stops missed (a stop while someone watched from the same
//! source, cards that were bare before this existed, a restart) every ten minutes: nobody has to
//! do anything for the cards already on Home.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tachyon_catalog::Catalog;
use tachyon_metadata::ArtStore;
use tachyon_playback::Backend;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::admin_hooks::Tasks;
use crate::playback::LoopbackBackend;
use crate::App;

/// Frames are cut at a whole number of these (ten seconds, like previews), so stopping again near
/// the same place reuses the frame.
pub const BUCKET_MS: i64 = 10_000;
/// Frames kept for one title (people stop in different places).
const KEPT_PER_TITLE: i64 = 10;
/// How often the pass looks for cards still without a frame.
const EVERY: Duration = Duration::from_secs(600);
/// Cards handled in one pass.
const PER_PASS: i64 = 5;
/// A frame that could not be cut is not tried again for this long.
const RETRY_AFTER: Duration = Duration::from_secs(6 * 3600);
/// Width of the stored frame: enough for the largest Continue watching card.
const WIDTH: u32 = 640;

/// The place a frame is cut at for a stop at `position_ms`.
pub fn bucket(position_ms: i64) -> i64 {
    position_ms.max(0) / BUCKET_MS * BUCKET_MS
}

/// Where to seek in a file `duration_ms` long: the bucket, but not in its last seconds (a seek
/// past the end gives no frame).
pub fn seek_ms(bucket_ms: i64, duration_ms: i64) -> i64 {
    if duration_ms > 10_000 {
        bucket_ms.min(duration_ms - 5_000)
    } else {
        0
    }
}

/// Titles whose Continue watching card shows no picture of its own: no string at `thumb`,
/// `backdrop` or `poster`, the same test the API makes (`art_for`).
const NO_PICTURE: &str = "jsonb_typeof(t.metadata->'thumb') IS DISTINCT FROM 'string'
    AND jsonb_typeof(t.metadata->'backdrop') IS DISTINCT FROM 'string'
    AND jsonb_typeof(t.metadata->'poster') IS DISTINCT FROM 'string'";

pub fn spawn(
    app: Arc<App>,
    catalog: Catalog,
    art: ArtStore,
    port: u16,
    ffmpeg: String,
    mut stopped: UnboundedReceiver<(i64, i64)>,
    tasks: Arc<Tasks>,
) {
    let backend = LoopbackBackend {
        app: app.clone(),
        port,
        tokens: None,
    };
    tokio::spawn(async move {
        // let the server settle after a start
        tokio::time::sleep(Duration::from_secs(120)).await;
        if !tachyon_analysis::ffmpeg::available(&ffmpeg).await {
            tracing::warn!("cannot run {ffmpeg}: resume frames are off");
            return;
        }
        let w = Worker {
            app,
            catalog,
            art,
            backend,
            ffmpeg,
            tasks,
        };
        let mut failed: HashMap<(i64, i64), Instant> = HashMap::new();
        let mut tick = tokio::time::interval(EVERY);
        loop {
            tokio::select! {
                Some((title, position)) = stopped.recv() => {
                    let key = (title, bucket(position));
                    match w.one(key.0, key.1).await {
                        Ok(Some(true)) => {}
                        // nothing to do (it has a picture already)
                        Ok(None) => {}
                        Ok(Some(false)) => { failed.insert(key, Instant::now()); }
                        Err(e) => tracing::warn!("resume frame: {e}"),
                    }
                }
                _ = tick.tick() => {
                    failed.retain(|_, t| t.elapsed() < RETRY_AFTER);
                    match w.pass(&mut failed).await {
                        Ok((made, tried)) if tried > 0 => {
                            tracing::info!(made, tried, "continue watching pictures from a frame");
                            w.tasks.report(
                                "resume_frames",
                                "Continue watching pictures",
                                "Cuts one frame from where someone stopped, for Continue watching cards that have no picture and no scrub previews yet.",
                                EVERY,
                                format!("{made} of {tried} frames cut"),
                            );
                        }
                        Ok(_) => {}
                        Err(e) => tracing::warn!("resume frames: {e}"),
                    }
                }
            }
        }
    });
}

struct Worker {
    app: Arc<App>,
    catalog: Catalog,
    art: ArtStore,
    backend: LoopbackBackend,
    ffmpeg: String,
    tasks: Arc<Tasks>,
}

impl Worker {
    /// One pass over the cards that are still bare: (frames made, cards tried).
    async fn pass(
        &self,
        failed: &mut HashMap<(i64, i64), Instant>,
    ) -> anyhow::Result<(usize, usize)> {
        let skip: Vec<(i64, i64)> = failed.keys().copied().collect();
        let wanted = wanted_frames(&self.catalog, PER_PASS, &skip).await?;
        let (mut made, mut tried) = (0, 0);
        for (title, bucket_ms) in wanted {
            match self.one(title, bucket_ms).await? {
                Some(true) => {
                    made += 1;
                    tried += 1;
                }
                Some(false) => {
                    failed.insert((title, bucket_ms), Instant::now());
                    tried += 1;
                }
                None => {}
            }
        }
        Ok((made, tried))
    }

    /// The frame of `title` at `bucket_ms`, if its card needs one: `Some(true)` made, `Some(false)`
    /// it could not be cut (or is for later), `None` it needs none.
    async fn one(&self, title: i64, bucket_ms: i64) -> anyhow::Result<Option<bool>> {
        if !needs_frame(&self.catalog, title, bucket_ms).await? {
            return Ok(None);
        }
        let Some((source, path, duration_ms)) = file_of(&self.catalog, title).await? else {
            return Ok(Some(false));
        };
        // Somebody playing from this remote source is owed its bandwidth, including a viewer who
        // just pressed Play or is minutes ahead (nothing read lately); the next pass comes back.
        if self.app.sources.get(&source).is_some_and(|s| {
            crate::analysis::watched_remote(&self.app, s)
                || crate::analysis::playing_remote(&self.app, s)
        }) {
            return Ok(Some(false));
        }
        let url = crate::playback::sparse_url(self.backend.loopback_url(&source, &path));
        let at = seek_ms(bucket_ms, duration_ms);
        let Some(jpeg) = grab(&self.ffmpeg, &url, at).await else {
            return Ok(Some(false));
        };
        store(&self.catalog, &self.art, title, bucket_ms, &jpeg).await?;
        Ok(Some(true))
    }
}

/// Whether `title`'s card is bare and has neither previews nor a frame at `bucket_ms` yet.
pub(crate) async fn needs_frame(
    catalog: &Catalog,
    title: i64,
    bucket_ms: i64,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar::<_, bool>(&format!(
        "SELECT EXISTS (
            SELECT 1 FROM titles t
            WHERE t.id = $1 AND t.kind IN ('movie', 'episode') AND {NO_PICTURE}
              AND NOT EXISTS (SELECT 1 FROM trickplay tp WHERE tp.title_id = t.id AND tp.status = 'ready')
              AND NOT EXISTS (SELECT 1 FROM resume_frames r WHERE r.title_id = t.id AND r.position_ms = $2))"
    ))
    .bind(title)
    .bind(bucket_ms)
    .fetch_one(catalog.pool())
    .await
}

/// Up to `limit` (title, bucket) that people stopped at in the last 60 days, most recent first,
/// whose cards are bare and have no frame there yet, leaving out `skip`.
pub(crate) async fn wanted_frames(
    catalog: &Catalog,
    limit: i64,
    skip: &[(i64, i64)],
) -> Result<Vec<(i64, i64)>, sqlx::Error> {
    let rows: Vec<(i64, i64)> = sqlx::query_as(&format!(
        "SELECT DISTINCT ON (w.title_id, b.bucket) w.title_id, b.bucket
         FROM watch_state w
         JOIN titles t ON t.id = w.title_id AND t.kind IN ('movie', 'episode')
         CROSS JOIN LATERAL (SELECT (w.position_ms / {BUCKET_MS}) * {BUCKET_MS} AS bucket) b
         WHERE NOT w.played AND w.position_ms > 0 AND w.last_played > now() - interval '60 days'
           AND {NO_PICTURE}
           AND NOT EXISTS (SELECT 1 FROM trickplay tp WHERE tp.title_id = t.id AND tp.status = 'ready')
           AND NOT EXISTS (SELECT 1 FROM resume_frames r WHERE r.title_id = t.id AND r.position_ms = b.bucket)
         ORDER BY w.title_id, b.bucket, w.last_played DESC"
    ))
    .fetch_all(catalog.pool())
    .await?;
    // most recently watched first
    let recent: HashMap<i64, i64> = {
        let ids: Vec<i64> = rows.iter().map(|r| r.0).collect();
        sqlx::query_as::<_, (i64, i64)>(
            "SELECT title_id, extract(epoch FROM max(last_played))::bigint FROM watch_state WHERE title_id = ANY($1) GROUP BY title_id",
        )
        .bind(&ids)
        .fetch_all(catalog.pool())
        .await?
        .into_iter()
        .collect()
    };
    let mut rows: Vec<(i64, i64)> = rows.into_iter().filter(|r| !skip.contains(r)).collect();
    rows.sort_by_key(|(title, _)| std::cmp::Reverse(recent.get(title).copied().unwrap_or(0)));
    rows.truncate(limit.max(0) as usize);
    Ok(rows)
}

/// A file of the title to read the frame from: (source, path, duration ms). Files whose open index
/// is cached first (they open in one round trip), then the biggest.
pub(crate) async fn file_of(
    catalog: &Catalog,
    title: i64,
) -> Result<Option<(String, String, i64)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT s.name, f.path, f.duration_ms
         FROM files f JOIN sources s ON s.id = f.source_id
         LEFT JOIN index_entries ie ON ie.file_id = f.id AND ie.kind = 'open_index'
         WHERE f.title_id = $1 AND f.state = 'available' AND NOT f.suppressed AND f.duration_ms > 0
         ORDER BY (ie.file_id IS NOT NULL) DESC, f.size DESC, f.id
         LIMIT 1",
    )
    .bind(title)
    .fetch_optional(catalog.pool())
    .await
}

/// One frame of `url` at `at_ms` as a JPEG, [`WIDTH`] wide. The seek comes before the input, so the
/// container's index finds the place and only a little around it is read. `None` when ffmpeg gives
/// no picture.
pub(crate) async fn grab(ffmpeg: &str, url: &str, at_ms: i64) -> Option<Vec<u8>> {
    let args: Vec<String> = [
        "-v",
        "error",
        "-ss",
        &format!("{:.3}", at_ms.max(0) as f64 / 1000.0),
        "-i",
        url,
        "-frames:v",
        "1",
        "-an",
        "-sn",
        "-vf",
        &format!("scale={WIDTH}:-2"),
        "-f",
        "image2pipe",
        "-vcodec",
        "mjpeg",
        "-q:v",
        "4",
        "-",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    match tachyon_analysis::ffmpeg::run(ffmpeg, &args, Duration::from_secs(90), 4 << 20).await {
        Ok(o) if o.stdout.starts_with(&[0xFF, 0xD8]) => Some(o.stdout),
        Ok(_) => None,
        Err(e) => {
            tracing::debug!("resume frame at {}s: {e}", at_ms / 1000);
            None
        }
    }
}

/// Keeps the frame as artwork and remembers it for `title` at `bucket_ms` (the newest
/// [`KEPT_PER_TITLE`] stay).
pub(crate) async fn store(
    catalog: &Catalog,
    art: &ArtStore,
    title: i64,
    bucket_ms: i64,
    jpeg: &[u8],
) -> anyhow::Result<()> {
    let key = art.put(jpeg).await?;
    sqlx::query(
        "INSERT INTO resume_frames (title_id, position_ms, art_key) VALUES ($1, $2, $3)
         ON CONFLICT (title_id, position_ms) DO UPDATE SET art_key = EXCLUDED.art_key, created_at = now()",
    )
    .bind(title)
    .bind(bucket_ms)
    .bind(&key)
    .execute(catalog.pool())
    .await?;
    sqlx::query(
        "DELETE FROM resume_frames WHERE title_id = $1 AND position_ms NOT IN
         (SELECT position_ms FROM resume_frames WHERE title_id = $1 ORDER BY created_at DESC, position_ms LIMIT $2)",
    )
    .bind(title)
    .bind(KEPT_PER_TITLE)
    .execute(catalog.pool())
    .await?;
    Ok(())
}

/// The title has previews now: their frame takes over, so the grabbed ones go.
pub(crate) async fn superseded(catalog: &Catalog, title: i64) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM resume_frames WHERE title_id = $1")
        .bind(title)
        .execute(catalog.pool())
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_is_cut_at_a_whole_ten_seconds() {
        assert_eq!(bucket(0), 0);
        assert_eq!(bucket(9_999), 0);
        assert_eq!(bucket(1_234_567), 1_230_000);
        assert_eq!(bucket(-5), 0);
    }

    #[test]
    fn the_seek_stays_inside_the_file() {
        assert_eq!(seek_ms(1_230_000, 3_000_000), 1_230_000);
        // stopped in the last seconds: five seconds before the end
        assert_eq!(seek_ms(2_995_000, 3_000_000), 2_995_000);
        assert_eq!(seek_ms(2_999_000, 3_000_000), 2_995_000);
        assert_eq!(seek_ms(5_000, 8_000), 0, "a clip of a few seconds");
    }

    /// A real ffmpeg reads a frame out of the middle of a file with one seek, and the answer is a
    /// picture of the size the cards want. Skipped (and so not checked) without ffmpeg.
    #[tokio::test]
    async fn a_frame_is_cut_from_the_middle_of_a_file() {
        if !tachyon_analysis::ffmpeg::available("ffmpeg").await {
            eprintln!("SKIP: no ffmpeg");
            return;
        }
        let dir = std::env::temp_dir().join(format!("tachyon-resume-frame-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let video = dir.join("in.mp4");
        // 100 s: a counter in the picture, a keyframe every 2 s
        let make: Vec<String> = [
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1280x720:rate=5:duration=100",
            "-c:v",
            "libx264",
            "-g",
            "10",
            "-pix_fmt",
            "yuv420p",
            "-y",
        ]
        .iter()
        .map(|s| s.to_string())
        .chain([video.to_string_lossy().into_owned()])
        .collect();
        tachyon_analysis::ffmpeg::run("ffmpeg", &make, Duration::from_secs(60), 0)
            .await
            .unwrap();
        let url = video.to_string_lossy().into_owned();
        let early = grab("ffmpeg", &url, 10_000).await.unwrap();
        let late = grab("ffmpeg", &url, 65_000).await.unwrap();
        let img = image::load_from_memory(&late).unwrap();
        assert_eq!((img.width(), img.height()), (WIDTH, 360));
        assert_ne!(early, late, "two places, two pictures");
        assert!(
            grab("ffmpeg", &url, 400_000).await.is_none(),
            "past the end: none"
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}

#[cfg(test)]
mod db_tests {
    use super::*;
    use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
    use std::str::FromStr;

    /// Five episodes people stopped in, and what happens to each one's card. Needs
    /// `TACHYON_TEST_DATABASE_URL` (skipped otherwise).
    #[tokio::test]
    async fn the_cards_that_need_a_frame_are_found_and_the_frames_kept() {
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
        let name = format!("tachyon_resume_{}", std::process::id());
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
        // e1 bare, stopped at 1234.5 s, newest stop; e2 bare, older stop; e3 has its own still;
        // e4 has previews; e5 was watched to the end; e6 has a poster that is not a string (null)
        sqlx::raw_sql(
            "INSERT INTO sources (name, kind) VALUES ('dav', 'local');
             INSERT INTO users (name, password_hash) VALUES ('u', 'x');
             INSERT INTO profiles (user_id, name) SELECT id, 'p' FROM users;
             INSERT INTO titles (kind, name, sort_name) VALUES ('show', 'Show', 'Show');
             INSERT INTO titles (kind, parent_id, name, sort_name, season_number)
               SELECT 'season', id, 'S1', 'S1', 1 FROM titles WHERE kind = 'show';
             INSERT INTO titles (kind, parent_id, name, sort_name, season_number, episode_number, metadata)
               SELECT 'episode', s.id, 'E' || n, 'E' || n, 1, n,
                      CASE n WHEN 3 THEN '{\"thumb\": \"/api/v1/art/own\"}'::jsonb
                             WHEN 6 THEN '{\"poster\": null}'::jsonb ELSE '{}'::jsonb END
               FROM titles s, generate_series(1, 6) n WHERE s.kind = 'season';
             INSERT INTO files (source_id, title_id, path, size, duration_ms)
               SELECT src.id, e.id, 'e' || e.episode_number || '.mkv', 1000 * e.episode_number, 2700000
               FROM titles e, sources src WHERE e.kind = 'episode';
             -- a second, bigger file of episode 1 that is not indexed: the indexed one is read
             INSERT INTO files (source_id, title_id, path, size, duration_ms)
               SELECT src.id, e.id, 'e1-big.mkv', 999999, 2700000
               FROM titles e, sources src WHERE e.kind = 'episode' AND e.episode_number = 1;
             INSERT INTO index_entries (file_id, kind, bytes, location)
               SELECT f.id, 'open_index', 0, 'x' FROM files f WHERE f.path = 'e1.mkv';
             INSERT INTO watch_state (profile_id, title_id, position_ms, played, last_played)
               SELECT p.id, e.id, 1234567 + e.episode_number, e.episode_number = 5,
                      now() - e.episode_number * interval '1 hour'
               FROM profiles p, titles e WHERE e.kind = 'episode';
             INSERT INTO trickplay (file_id, title_id, interval_ms, tile_width, tile_height, tile_columns, tile_rows, thumb_count, sheet_count)
               SELECT f.id, f.title_id, 10000, 160, 90, 10, 10, 100, 1 FROM files f
               JOIN titles e ON e.id = f.title_id WHERE e.episode_number = 4 AND f.path = 'e4.mkv';",
        )
        .execute(cat.pool())
        .await
        .unwrap();
        let id = |n: i32| {
            let cat = cat.clone();
            async move {
                sqlx::query_scalar::<_, i64>(
                    "SELECT id FROM titles WHERE kind = 'episode' AND episode_number = $1",
                )
                .bind(n)
                .fetch_one(cat.pool())
                .await
                .unwrap()
            }
        };
        let (e1, e2, e3, e4, e5, e6) = (
            id(1).await,
            id(2).await,
            id(3).await,
            id(4).await,
            id(5).await,
            id(6).await,
        );

        // bare, unfinished, no previews, no frame: 1, 2 and 6 (a null poster is no picture);
        // the one with its own still, the one with previews and the finished one are not
        let wanted = wanted_frames(&cat, 10, &[]).await.unwrap();
        assert_eq!(
            wanted,
            vec![(e1, 1_230_000), (e2, 1_230_000), (e6, 1_230_000)],
            "most recently stopped first"
        );
        assert_eq!(
            wanted_frames(&cat, 2, &[]).await.unwrap().len(),
            2,
            "a limit"
        );
        assert_eq!(
            wanted_frames(&cat, 10, &[(e1, 1_230_000)]).await.unwrap(),
            vec![(e2, 1_230_000), (e6, 1_230_000)],
            "one that could not be cut is left out for now"
        );
        for (title, yes) in [(e1, true), (e3, false), (e4, false), (e6, true)] {
            assert_eq!(
                needs_frame(&cat, title, 1_230_000).await.unwrap(),
                yes,
                "title {title}"
            );
        }

        // the file read is the one with its open index cached, not the biggest
        let (_, path, ms) = file_of(&cat, e1).await.unwrap().unwrap();
        assert_eq!((path.as_str(), ms), ("e1.mkv", 2_700_000));

        // a frame is stored once and the card stops being wanted
        let dir = std::env::temp_dir().join(format!("tachyon-resume-art-{}", std::process::id()));
        let art = ArtStore::new(&dir).unwrap();
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .encode_image(&image::RgbImage::from_pixel(
                64,
                36,
                image::Rgb([9, 90, 200]),
            ))
            .unwrap();
        store(&cat, &art, e1, 1_230_000, &jpeg).await.unwrap();
        let key: String = sqlx::query_scalar(
            "SELECT art_key FROM resume_frames WHERE title_id = $1 AND position_ms = 1230000",
        )
        .bind(e1)
        .fetch_one(cat.pool())
        .await
        .unwrap();
        assert!(art.has(&key), "kept as artwork");
        assert!(!needs_frame(&cat, e1, 1_230_000).await.unwrap());
        assert_eq!(
            wanted_frames(&cat, 10, &[]).await.unwrap(),
            vec![(e2, 1_230_000), (e6, 1_230_000)]
        );
        // storing again at the same place replaces; only the newest ten places are kept
        store(&cat, &art, e1, 1_230_000, &jpeg).await.unwrap();
        for n in 0..12 {
            store(&cat, &art, e1, n * 10_000, &jpeg).await.unwrap();
        }
        let kept: i64 =
            sqlx::query_scalar("SELECT count(*) FROM resume_frames WHERE title_id = $1")
                .bind(e1)
                .fetch_one(cat.pool())
                .await
                .unwrap();
        assert_eq!(kept, KEPT_PER_TITLE);
        // previews arrive: the grabbed frames go, the other titles' stay
        store(&cat, &art, e2, 1_230_000, &jpeg).await.unwrap();
        superseded(&cat, e1).await.unwrap();
        let left: Vec<i64> = sqlx::query_scalar("SELECT title_id FROM resume_frames")
            .fetch_all(cat.pool())
            .await
            .unwrap();
        assert_eq!(left, vec![e2]);
        let _ = e5;
        std::fs::remove_dir_all(&dir).ok();
    }
}
