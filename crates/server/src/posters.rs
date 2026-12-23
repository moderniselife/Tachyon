//! Posters for titles TMDB has no art for (tachyon-poster): a dozen frames of the film (or of a
//! show's first episode) read through this server's own `/stream`, scored, and laid out as a
//! poster. Stored like any artwork, with `posterGenerated` set so a real poster replaces it the
//! moment enrichment finds one.
//!
//! Budgeted (posters per hour), only while nobody is watching, only for files whose open index
//! is cached (each frame is then one seek), newest titles first.

use std::sync::Arc;
use std::time::Duration;

use image::RgbImage;
use serde_json::json;
use tachyon_catalog::Catalog;
use tachyon_metadata::ArtStore;

use tachyon_playback::Backend;

use crate::admin_hooks::Tasks;
use crate::playback::LoopbackBackend;
use crate::App;

/// Frames read per title.
const FRAMES: usize = 12;

pub struct Settings {
    pub ffmpeg: String,
    pub per_hour: u32,
}

/// (title id, title, year, kind, source, path, duration ms, overview, tagline)
type Candidate = (
    i64,
    String,
    Option<i32>,
    String,
    String,
    String,
    i64,
    Option<String>,
    Option<String>,
);

pub fn spawn(
    app: Arc<App>,
    catalog: Catalog,
    art: ArtStore,
    port: u16,
    s: Settings,
    tasks: Arc<Tasks>,
    ai: Option<Arc<tachyon_ai::service::AiService>>,
) {
    tasks.register(
        "posters",
        "Generated posters",
        "Makes posters from the video for titles without one: the best frames, cropped, graded and set with a title. A real poster replaces them when one is found.",
        "continuous",
        None,
        false,
    );
    if s.per_hour == 0 {
        return;
    }
    let backend = LoopbackBackend {
        app: app.clone(),
        port,
        tokens: None,
    };
    tokio::spawn(async move {
        if !tachyon_analysis::ffmpeg::available(&s.ffmpeg).await {
            tracing::warn!("cannot run {}: generated posters are off", s.ffmpeg);
            return;
        }
        let pause = Duration::from_secs_f64(3600.0 / s.per_hour as f64);
        tracing::info!(per_hour = s.per_hour, "generated posters enabled");
        tokio::time::sleep(Duration::from_secs(90)).await;
        loop {
            while busy(&app) {
                tokio::time::sleep(Duration::from_secs(30)).await;
            }
            let redo = ai.as_ref().is_some_and(|a| a.posters_on());
            let cand = match next(&catalog, redo).await {
                Ok(Some(c)) => c,
                Ok(None) => {
                    tokio::time::sleep(Duration::from_secs(600)).await;
                    continue;
                }
                Err(e) => {
                    tracing::warn!("posters: {e}");
                    tokio::time::sleep(Duration::from_secs(300)).await;
                    continue;
                }
            };
            tasks.start("posters");
            let name = cand.1.clone();
            let r = make_one(&catalog, &art, &backend, &s.ffmpeg, cand, ai.as_deref()).await;
            match &r {
                Ok(style) => tracing::info!(title = %name, style, "generated a poster"),
                Err(e) => tracing::debug!(title = %name, "no poster: {e}"),
            }
            tasks.finish(
                "posters",
                match r {
                    Ok(style) => format!("{name}: {style}"),
                    Err(e) => format!("{name}: {e}"),
                },
            );
            tokio::time::sleep(pause).await;
        }
    });
}

pub(crate) fn busy(app: &App) -> bool {
    app.open
        .lock()
        .unwrap()
        .values()
        .any(|f| f.last_used.lock().unwrap().elapsed() < Duration::from_secs(120))
}

/// The next title without a poster: films and shows (a show by its first episode), whose file
/// is indexed, not tried in the last two weeks, newest first.
/// With `redo`, generated posters made without a model's direction are candidates too, after
/// every title with none.
async fn next(catalog: &Catalog, redo: bool) -> Result<Option<Candidate>, sqlx::Error> {
    sqlx::query_as(
        "WITH wanted AS (
             SELECT t.id, t.name, t.year, t.kind, t.added_at, t.overview, t.metadata->>'tagline' AS tagline, coalesce(t.metadata->>'poster', '') <> '' AS has_poster FROM titles t
             WHERE t.kind IN ('movie', 'show') AND t.playable AND NOT t.lang_hidden
               -- a course's picture is made by course_covers (from its first proper lesson)
               AND coalesce(t.metadata->>'course', 'false') <> 'true'
               AND (coalesce(t.metadata->>'poster', '') = ''
                    OR ($1 AND t.metadata->>'posterGenerated' = 'true' AND coalesce(t.metadata->>'posterDirected', 'false') <> 'true'))
               AND coalesce((t.metadata->>'posterTriedAt')::timestamptz, 'epoch') < now() - interval '14 days'
             ORDER BY coalesce(t.metadata->>'poster', '') <> '', t.added_at DESC LIMIT 200
         )
         SELECT w.id, w.name, w.year, w.kind, s.name, f.path, f.duration_ms, w.overview, w.tagline
         FROM wanted w
         JOIN LATERAL (
             -- the title's own files, and a show's episodes' files, looked up separately: one
             -- query with an OR between the two read every episode for each of 200 candidates
             SELECT * FROM (
               (SELECT f.source_id, f.path, f.duration_ms, NULL::bool AS special,
                       NULL::int AS season, NULL::int AS episode, f.size
                  FROM files f
                 WHERE f.title_id = w.id
                   AND f.state = 'available' AND NOT f.suppressed AND f.duration_ms > 60000
                   AND EXISTS (SELECT 1 FROM index_entries ie WHERE ie.file_id = f.id AND ie.kind = 'open_index'))
               UNION ALL
               (SELECT f.source_id, f.path, f.duration_ms, se.season_number = 0, se.season_number,
                       e.episode_number, f.size
                  FROM titles se
                  JOIN titles e ON e.parent_id = se.id AND e.kind = 'episode'
                  JOIN files f ON f.title_id = e.id
                 WHERE w.kind = 'show' AND se.parent_id = w.id
                   AND f.state = 'available' AND NOT f.suppressed AND f.duration_ms > 60000
                   AND EXISTS (SELECT 1 FROM index_entries ie WHERE ie.file_id = f.id AND ie.kind = 'open_index'))
             ) c
             ORDER BY special, season, episode, size DESC
             LIMIT 1
         ) f ON true
         JOIN sources s ON s.id = f.source_id
         ORDER BY w.has_poster, w.added_at DESC
         LIMIT 1",
    )
    .bind(redo)
    .fetch_optional(catalog.pool())
    .await
}

async fn make_one(
    catalog: &Catalog,
    art: &ArtStore,
    backend: &LoopbackBackend,
    ffmpeg: &str,
    c: Candidate,
    ai: Option<&tachyon_ai::service::AiService>,
) -> anyhow::Result<&'static str> {
    let (id, name, year, kind, source, path, duration_ms, overview, tagline) = c;
    // Tried, whatever happens, so a file that can't be read isn't picked again straight away.
    sqlx::query("UPDATE titles SET metadata = metadata || jsonb_build_object('posterTriedAt', now()) WHERE id = $1").bind(id).execute(catalog.pool()).await?;
    let url = crate::playback::background_url(backend.loopback_url(&source, &path));
    let frames = grab_frames(ffmpeg, &url, duration_ms as u64).await;
    if frames.len() < 3 {
        anyhow::bail!("only {} frames could be read", frames.len());
    }
    let tagline = tagline
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty() && t.chars().count() <= 70);
    let show = kind == "show";
    // With a model that can see switched on for posters: let it art-direct (best frames, what to
    // leave out, layout, title colour, a tagline). Without one, or if it fails, the poster is
    // made the same way from this crate's own scores.
    let mut dir = tachyon_poster::Direction::default();
    let mut ai_tagline = None;
    let mut directed = false;
    if let Some(ai) = ai.filter(|a| a.posters_on()) {
        let sheet = {
            let frames = frames.clone();
            tokio::task::spawn_blocking(move || {
                let mut jpeg = Vec::new();
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80)
                    .encode_image(&tachyon_poster::contact_sheet(&frames))
                    .map(|_| jpeg)
            })
            .await??
        };
        let brief = tachyon_ai::posters::PosterBrief {
            title: &name,
            year,
            show,
            overview: overview.as_deref(),
            tagline: tagline.as_deref(),
        };
        match ai.direct_poster(sheet, frames.len(), &brief).await {
            Ok(d) => {
                dir = tachyon_poster::Direction {
                    order: d.order,
                    reject: d.reject,
                    style: d
                        .style
                        .as_deref()
                        .and_then(tachyon_poster::Style::from_name),
                    title_colour: d.title_colour,
                };
                ai_tagline = d.tagline;
                directed = true;
            }
            Err(e) => tracing::debug!(title = %name, "poster direction failed, using scores: {e}"),
        }
    }
    let info = tachyon_poster::Info {
        title: name,
        year,
        kind: if show {
            tachyon_poster::Kind::Show
        } else {
            tachyon_poster::Kind::Movie
        },
        label: None,
        tagline: tagline.or(ai_tagline),
    };
    let made = tokio::task::spawn_blocking(move || {
        if dir.style.is_none() {
            let trimmed: Vec<RgbImage> = frames.iter().map(tachyon_poster::trim_bars).collect();
            let ranked = tachyon_poster::rank(&trimmed);
            dir.style = Some(tachyon_poster::choose_style(
                &ranked,
                tachyon_poster::seed_of(&info.title, info.year),
            ));
        }
        let style = dir.style.expect("set above");
        tachyon_poster::make_directed(&frames, &info, &dir).map(|img| (img, style))
    })
    .await?;
    let Some((img, style)) = made else {
        anyhow::bail!("no usable frame")
    };
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 88).encode_image(&img)?;
    let key = art.put(&jpeg).await?;
    let mut set = json!({ "poster": tachyon_metadata::art::url_for(&key), "posterGenerated": true, "posterStyle": style.name(), "posterDirected": directed });
    if let Ok((bg, ink)) = art.palette(&key).await {
        set["bg"] = json!(bg);
        set["ink"] = json!(ink);
    }
    // Only if the slot is still empty or generated: enrichment may have found a real poster meanwhile.
    sqlx::query("UPDATE titles SET metadata = metadata || $2::jsonb, updated_at = now() WHERE id = $1 AND (coalesce(metadata->>'poster', '') = '' OR metadata->>'posterGenerated' = 'true')")
        .bind(id)
        .bind(set)
        .execute(catalog.pool())
        .await?;
    Ok(style.name())
}

/// Frames from 8 % to 88 % of the running time, each one seek. Frames that fail are skipped.
async fn grab_frames(ffmpeg: &str, url: &str, duration_ms: u64) -> Vec<RgbImage> {
    grab_frames_between(ffmpeg, url, duration_ms, FRAMES, 0.08, 0.88).await
}

/// `count` frames spread from `from` to `to` (shares of the running time), each one seek.
/// Frames that fail are skipped.
pub(crate) async fn grab_frames_between(
    ffmpeg: &str,
    url: &str,
    duration_ms: u64,
    count: usize,
    from: f64,
    to: f64,
) -> Vec<RgbImage> {
    let mut out = Vec::new();
    for i in 0..count {
        let share = if count > 1 {
            from + (to - from) * i as f64 / (count - 1) as f64
        } else {
            from
        };
        let at = duration_ms as f64 / 1000.0 * share;
        let args: Vec<String> = [
            "-v",
            "error",
            "-ss",
            &format!("{at:.2}"),
            "-i",
            url,
            "-frames:v",
            "1",
            "-vf",
            "scale=960:-2",
            "-f",
            "image2pipe",
            "-vcodec",
            "mjpeg",
            "-q:v",
            "3",
            "-",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        match tachyon_analysis::ffmpeg::run(ffmpeg, &args, Duration::from_secs(90), 8 << 20).await {
            Ok(o) => {
                if let Ok(img) = image::load_from_memory(&o.stdout) {
                    out.push(img.to_rgb8());
                }
            }
            Err(e) => tracing::debug!("poster frame at {at:.0}s: {e}"),
        }
    }
    out
}
