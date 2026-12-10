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

/// (title id, title, year, kind, source, path, duration ms)
type Candidate = (i64, String, Option<i32>, String, String, String, i64);

pub fn spawn(app: Arc<App>, catalog: Catalog, art: ArtStore, port: u16, s: Settings, tasks: Arc<Tasks>) {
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
    let backend = LoopbackBackend { app: app.clone(), port, tokens: None };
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
            let cand = match next(&catalog).await {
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
            let r = make_one(&catalog, &art, &backend, &s.ffmpeg, cand).await;
            match &r {
                Ok(style) => tracing::info!(title = %name, style, "generated a poster"),
                Err(e) => tracing::debug!(title = %name, "no poster: {e}"),
            }
            tasks.finish("posters", match r {
                Ok(style) => format!("{name}: {style}"),
                Err(e) => format!("{name}: {e}"),
            });
            tokio::time::sleep(pause).await;
        }
    });
}

fn busy(app: &App) -> bool {
    app.open.lock().unwrap().values().any(|f| f.last_used.lock().unwrap().elapsed() < Duration::from_secs(120))
}

/// The next title without a poster: films and shows (a show by its first episode), whose file
/// is indexed, not tried in the last two weeks, newest first.
async fn next(catalog: &Catalog) -> Result<Option<Candidate>, sqlx::Error> {
    sqlx::query_as(
        "WITH wanted AS (
             SELECT t.id, t.name, t.year, t.kind, t.added_at FROM titles t
             WHERE t.kind IN ('movie', 'show') AND t.playable AND NOT t.lang_hidden
               AND coalesce(t.metadata->>'poster', '') = ''
               AND coalesce((t.metadata->>'posterTriedAt')::timestamptz, 'epoch') < now() - interval '14 days'
             ORDER BY t.added_at DESC LIMIT 200
         )
         SELECT w.id, w.name, w.year, w.kind, s.name, f.path, f.duration_ms
         FROM wanted w
         JOIN LATERAL (
             SELECT f.* FROM files f
             LEFT JOIN titles e ON e.id = f.title_id AND e.kind = 'episode'
             LEFT JOIN titles se ON se.id = e.parent_id
             WHERE f.state = 'available' AND NOT f.suppressed AND f.duration_ms > 60000
               AND (f.title_id = w.id OR (w.kind = 'show' AND se.parent_id = w.id))
               AND EXISTS (SELECT 1 FROM index_entries ie WHERE ie.file_id = f.id AND ie.kind = 'open_index')
             ORDER BY (se.season_number = 0), se.season_number, e.episode_number, f.size DESC
             LIMIT 1
         ) f ON true
         JOIN sources s ON s.id = f.source_id
         ORDER BY w.added_at DESC
         LIMIT 1",
    )
    .fetch_optional(catalog.pool())
    .await
}

async fn make_one(catalog: &Catalog, art: &ArtStore, backend: &LoopbackBackend, ffmpeg: &str, c: Candidate) -> anyhow::Result<&'static str> {
    let (id, name, year, kind, source, path, duration_ms) = c;
    // Tried, whatever happens, so a file that can't be read isn't picked again straight away.
    sqlx::query("UPDATE titles SET metadata = metadata || jsonb_build_object('posterTriedAt', now()) WHERE id = $1").bind(id).execute(catalog.pool()).await?;
    let url = backend.loopback_url(&source, &path);
    let frames = grab_frames(ffmpeg, &url, duration_ms as u64).await;
    if frames.len() < 3 {
        anyhow::bail!("only {} frames could be read", frames.len());
    }
    let info = tachyon_poster::Info {
        title: name,
        year,
        kind: if kind == "show" { tachyon_poster::Kind::Show } else { tachyon_poster::Kind::Movie },
        label: None,
        tagline: None,
    };
    let made = tokio::task::spawn_blocking(move || {
        let trimmed: Vec<RgbImage> = frames.iter().map(tachyon_poster::trim_bars).collect();
        let ranked = tachyon_poster::rank(&trimmed);
        let style = tachyon_poster::choose_style(&ranked, tachyon_poster::seed_of(&info.title, info.year));
        tachyon_poster::make(&frames, &info, Some(style)).map(|img| (img, style))
    })
    .await?;
    let Some((img, style)) = made else { anyhow::bail!("no usable frame") };
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 88).encode_image(&img)?;
    let key = art.put(&jpeg).await?;
    let mut set = json!({ "poster": tachyon_metadata::art::url_for(&key), "posterGenerated": true, "posterStyle": style.name() });
    if let Ok((bg, ink)) = art.palette(&key).await {
        set["bg"] = json!(bg);
        set["ink"] = json!(ink);
    }
    // Only if the slot is still empty: enrichment may have found a real poster meanwhile.
    sqlx::query("UPDATE titles SET metadata = metadata || $2::jsonb, updated_at = now() WHERE id = $1 AND coalesce(metadata->>'poster', '') = ''")
        .bind(id)
        .bind(set)
        .execute(catalog.pool())
        .await?;
    Ok(style.name())
}

/// Frames from 8 % to 88 % of the running time, each one seek. Frames that fail are skipped.
async fn grab_frames(ffmpeg: &str, url: &str, duration_ms: u64) -> Vec<RgbImage> {
    let mut out = Vec::new();
    for i in 0..FRAMES {
        let at = duration_ms as f64 / 1000.0 * (0.08 + 0.8 * i as f64 / (FRAMES - 1) as f64);
        let args: Vec<String> = [
            "-v", "error", "-ss", &format!("{at:.2}"), "-i", url, "-frames:v", "1", "-vf", "scale=960:-2", "-f", "image2pipe", "-vcodec", "mjpeg", "-q:v", "3", "-",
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
