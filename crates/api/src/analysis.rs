//! Trickplay sheets and intro/credits markers: what the background analysis stored.
//! The workers live in the server (they need ffmpeg and the stream URLs); this serves the results.

use std::path::PathBuf;

use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use tachyon_analysis::trickplay::Layout;
use tachyon_catalog::{ProfileId, TitleId};

use crate::dto::{Card, Markers, TrickplayManifest};
use crate::queries::Q;
use crate::{ApiError, ApiState, Authed};

/// file_id, interval_ms, tile_width, tile_height, tile_columns, tile_rows, thumb_count, sheet_count
type TrickplayRow = (i64, i32, i32, i32, i32, i32, i32, i32);

/// intro start, intro end, credits start, length of the file they were found in
type MarkerRow = (Option<i64>, Option<i64>, Option<i64>, Option<i64>);

/// How far two files of the same title may differ in length and still share marker positions.
const MARKER_LENGTH_SLACK_MS: i64 = 2_000;

/// Whether markers found in a file `found_in` long suit a file `played` long. Unknown on either
/// side fits.
pub(crate) fn markers_fit_file(found_in: Option<i64>, played: Option<i64>) -> bool {
    match (found_in, played) {
        (Some(a), Some(b)) => (a - b).abs() <= MARKER_LENGTH_SLACK_MS,
        _ => true,
    }
}

impl Q<'_> {
    /// Intro and credits positions of an episode or film, when any were found. `file_ms` is the
    /// length of the file being played: positions found in a file of a different length (another
    /// release, cut differently) would land in the wrong place, so none are given for it.
    pub async fn markers_of(
        &self,
        title: TitleId,
        file_ms: Option<i64>,
    ) -> Result<Option<Markers>, ApiError> {
        let row: Option<MarkerRow> = sqlx::query_as(
            "SELECT intro_start_ms, intro_end_ms, credits_start_ms, file_duration_ms FROM media_markers WHERE title_id = $1",
        )
        .bind(title.0)
        .fetch_optional(self.pool)
        .await?;
        let Some(row) = row.filter(|r| markers_fit_file(r.3, file_ms)) else {
            return Ok(None);
        };
        let (intro_start_ms, intro_end_ms, credits_start_ms, found_in) = row;
        // The length to check the credits against: the file being played, else the one the
        // markers were found in, else (the markers route names no file) the shortest known file
        // of the title, which only drops a position no release could have credits at.
        let mut length = file_ms.or(found_in);
        if length.is_none() && credits_start_ms.is_some() {
            length = sqlx::query_scalar::<_, Option<i64>>(
                "SELECT MIN(duration_ms) FROM files WHERE title_id = $1 AND duration_ms > 0",
            )
            .bind(title.0)
            .fetch_one(self.pool)
            .await?;
        }
        Ok(Markers {
            intro_start_ms,
            intro_end_ms,
            credits_start_ms,
        }
        .sane_for(length))
    }

    /// The manifest of a title's trickplay sheets, when generated.
    pub async fn trickplay_of(
        &self,
        title: TitleId,
    ) -> Result<Option<TrickplayManifest>, ApiError> {
        Ok(self.trickplay_row(title).await?.map(|(_, m)| m))
    }

    async fn trickplay_row(
        &self,
        title: TitleId,
    ) -> Result<Option<(i64, TrickplayManifest)>, ApiError> {
        let row: Option<TrickplayRow> = sqlx::query_as(
            "SELECT file_id, interval_ms, tile_width, tile_height, tile_columns, tile_rows, thumb_count, sheet_count
             FROM trickplay WHERE title_id = $1 AND status = 'ready' ORDER BY created_at DESC LIMIT 1",
        )
        .bind(title.0)
        .fetch_optional(self.pool)
        .await?;
        Ok(row.map(
            |(
                file,
                interval_ms,
                tile_width,
                tile_height,
                columns,
                rows,
                thumb_count,
                sheet_count,
            )| {
                (
                    file,
                    TrickplayManifest {
                        interval_ms,
                        tile_width,
                        tile_height,
                        columns,
                        rows,
                        thumb_count,
                        sheet_count,
                        sheet_url: format!("/api/v1/titles/{}/trickplay/{{n}}.jpg", title.0),
                    },
                )
            },
        ))
    }
}

impl Q<'_> {
    /// "Continue watching" cards that have no picture at all (no thumbnail, backdrop or poster:
    /// an episode the metadata has no still for) get a frame from where the person stopped as
    /// their thumbnail: cut from the title's trickplay sheet when it has previews, else the frame
    /// the server grabbed from the file when they stopped (`resume_frames`, the nearest to where
    /// they are). Titles with neither keep the plain colour card.
    pub(crate) async fn add_resume_frames(
        &self,
        items: &mut [Card],
        profile: ProfileId,
    ) -> Result<(), ApiError> {
        let bare = |c: &crate::dto::TitleCard| {
            c.art.thumb.is_none() && c.art.backdrop.is_none() && c.art.poster.is_none()
        };
        let ids: Vec<i64> = items
            .iter()
            .filter_map(|c| {
                let card = match c {
                    Card::Episode(e) => &e.card,
                    Card::Title(t) => t,
                };
                bare(card).then(|| card.id.parse().ok()).flatten()
            })
            .collect();
        if ids.is_empty() {
            return Ok(());
        }
        let mut urls: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        if let Some(dir) = self.hooks.trickplay_dir() {
            self.sheet_frames(&dir, &ids, profile, &mut urls).await?;
        }
        // no previews: the frame grabbed when they stopped (the closest to where they are now)
        let rest: Vec<i64> = ids
            .iter()
            .copied()
            .filter(|id| !urls.contains_key(&id.to_string()))
            .collect();
        if !rest.is_empty() {
            let rows: Vec<(i64, String)> = sqlx::query_as(
                "SELECT DISTINCT ON (r.title_id) r.title_id, r.art_key
                 FROM resume_frames r
                 JOIN watch_state w ON w.title_id = r.title_id AND w.profile_id = $1
                 WHERE r.title_id = ANY($2) AND NOT w.played AND w.position_ms > 0
                 ORDER BY r.title_id, abs(r.position_ms - w.position_ms), r.created_at DESC",
            )
            .bind(profile.0)
            .bind(&rest)
            .fetch_all(self.pool)
            .await?;
            for (title, key) in rows {
                urls.insert(title.to_string(), tachyon_metadata::art::url_for(&key));
            }
        }
        for c in items.iter_mut() {
            let card = match c {
                Card::Episode(e) => &mut e.card,
                Card::Title(t) => t,
            };
            if bare(card) {
                if let Some(u) = urls.remove(&card.id) {
                    card.art.thumb = Some(u);
                }
            }
        }
        Ok(())
    }

    /// The frames of `ids` (titles with previews) at the profile's position, into `urls`.
    async fn sheet_frames(
        &self,
        dir: &std::path::Path,
        ids: &[i64],
        profile: ProfileId,
        urls: &mut std::collections::HashMap<String, String>,
    ) -> Result<(), ApiError> {
        // (title, file, position, interval, columns, rows, sheet count, thumb count)
        type Row = (i64, i64, i64, i32, i32, i32, i32, i32);
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT w.title_id, tp.file_id, w.position_ms, tp.interval_ms, tp.tile_columns, tp.tile_rows, tp.sheet_count, tp.thumb_count
             FROM watch_state w
             JOIN LATERAL (SELECT * FROM trickplay x WHERE x.title_id = w.title_id AND x.status = 'ready'
                           ORDER BY x.created_at DESC LIMIT 1) tp ON true
             WHERE w.profile_id = $1 AND w.title_id = ANY($2) AND NOT w.played AND w.position_ms > 0",
        )
        .bind(profile.0)
        .bind(ids)
        .fetch_all(self.pool)
        .await?;
        for (title, file, pos, interval, columns, rows_, sheets, thumbs) in rows {
            let per_sheet = i64::from(columns) * i64::from(rows_);
            let idx = frame_index(pos, interval, thumbs);
            if per_sheet <= 0 || idx / per_sheet >= i64::from(sheets) {
                continue;
            }
            let sheet = dir
                .join(file.to_string())
                .join(format!("sheet-{}.jpg", idx / per_sheet));
            if tokio::fs::metadata(&sheet).await.is_ok() {
                urls.insert(
                    title.to_string(),
                    frame_url(title, idx * i64::from(interval)),
                );
            }
        }
        Ok(())
    }
}

/// Which thumbnail of a title's sheets shows position `pos_ms`: the one at or before it, the
/// last one when past the end. (The same pick as `Layout::locate`.)
pub(crate) fn frame_index(pos_ms: i64, interval_ms: i32, thumb_count: i32) -> i64 {
    let interval = i64::from(interval_ms.max(1));
    (pos_ms.max(0) / interval).min(i64::from(thumb_count.max(1)) - 1)
}

/// The address of a resume frame. The position is a whole thumbnail interval, so one frame has
/// one address and the apps' image caches keep it.
pub(crate) fn frame_url(title: i64, ms: i64) -> String {
    format!("/api/v1/titles/{title}/frame/{ms}.jpg")
}

/// `GET /titles/:id/frame/<ms>.jpg`: the trickplay thumbnail nearest `ms` (at or before it) as a
/// picture of its own. A tile is cut from the sheet and re-encoded, so it costs one decode of a
/// sheet; answers are cacheable, and apps ask once per card.
pub(crate) async fn title_frame(
    State(state): State<ApiState>,
    a: Authed,
    Path((id, file)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let id = crate::parse_id(&id)?;
    let ms: u64 = file
        .strip_suffix(".jpg")
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| ApiError::not_found("no such frame"))?;
    let q = state.qa(&a).await?;
    q.check_title(id).await?;
    let (file_id, m) = q
        .trickplay_row(id)
        .await?
        .ok_or_else(|| ApiError::not_found("no preview thumbnails for this title yet"))?;
    let layout = Layout {
        interval_ms: m.interval_ms.max(1) as u32,
        tile_width: m.tile_width.max(1) as u32,
        tile_height: m.tile_height.max(1) as u32,
        columns: m.columns.max(1) as u32,
        rows: m.rows.max(1) as u32,
        thumb_count: m.thumb_count.max(1) as u32,
        sheet_count: m.sheet_count.max(0) as u32,
    };
    let tile = layout.locate(ms);
    if tile.sheet >= layout.sheet_count {
        return Err(ApiError::not_found("no such frame"));
    }
    let dir: PathBuf = state
        .hooks
        .trickplay_dir()
        .ok_or_else(|| ApiError::not_found("trickplay is not enabled"))?;
    let bytes = tokio::fs::read(
        dir.join(file_id.to_string())
            .join(format!("sheet-{}.jpg", tile.sheet)),
    )
    .await
    .map_err(|_| ApiError::not_found("sheet missing"))?;
    let jpeg = tokio::task::spawn_blocking(move || {
        crop_tile(
            &bytes,
            tile.x,
            tile.y,
            layout.tile_width,
            layout.tile_height,
        )
    })
    .await
    .map_err(|e| ApiError::internal(&e.to_string()))?
    .ok_or_else(|| ApiError::not_found("no such frame"))?;
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        jpeg,
    )
        .into_response())
}

/// The `w` x `h` rectangle at (`x`, `y`) of a JPEG sheet, as a JPEG. None when the sheet isn't a
/// picture or the rectangle isn't inside it.
pub(crate) fn crop_tile(sheet: &[u8], x: u32, y: u32, w: u32, h: u32) -> Option<Vec<u8>> {
    let img = image::load_from_memory_with_format(sheet, image::ImageFormat::Jpeg).ok()?;
    if x.checked_add(w)? > img.width() || y.checked_add(h)? > img.height() {
        return None;
    }
    let tile = img.crop_imm(x, y, w, h).to_rgb8();
    let mut out = std::io::Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88)
        .encode_image(&tile)
        .ok()?;
    Some(out.into_inner())
}

/// A film still to look at for credits: `(title, file, source, path, duration_ms)`. Films whose
/// files are indexed (so the reads are quick), longer than 40 minutes, with no `media_markers`
/// row yet (a row with nothing in it means "looked, found nothing"), newest first.
pub async fn next_film_for_markers(
    pool: &sqlx::PgPool,
    skip: &[i64],
) -> Result<Option<(i64, i64, String, String, i64)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT t.id, f.id, s.name, f.path, f.duration_ms
         FROM titles t
         JOIN files f ON f.title_id = t.id AND f.state = 'available' AND f.duration_ms > 2400000
         JOIN sources s ON s.id = f.source_id
         JOIN index_entries ie ON ie.file_id = f.id AND ie.kind = 'open_index'
         WHERE t.kind = 'movie' AND NOT (t.id = ANY($1))
           AND NOT EXISTS (SELECT 1 FROM media_markers m WHERE m.title_id = t.id)
         ORDER BY t.added_at DESC, f.size DESC, f.id
         LIMIT 1",
    )
    .bind(skip)
    .fetch_optional(pool)
    .await
}

/// How much background analysis is waiting, counted the way each job picks its next item (only
/// files whose open index is cached, available, long enough, nothing stored yet).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AnalysisBacklog {
    /// Files waiting for scrub-preview thumbnails.
    pub trickplay: i64,
    /// Episodes of seasons with at least two readable episodes, without intro/credits markers.
    pub markers_episodes: i64,
    /// Films longer than 40 minutes without a markers row.
    pub markers_films: i64,
    /// Files waiting for a loudness measurement.
    pub loudness: i64,
}

/// Counts the backlog. One pass over the library per call (a few indexed anti-joins), so callers
/// cache it: the server refreshes it at most every fifteen minutes and only while someone is
/// looking at the admin panel.
pub async fn analysis_backlog(pool: &sqlx::PgPool) -> Result<AnalysisBacklog, sqlx::Error> {
    let trickplay = sqlx::query_scalar(
        "SELECT count(DISTINCT f.id)
         FROM files f
         JOIN titles t ON t.id = f.title_id AND t.kind IN ('movie', 'episode')
         JOIN index_entries ie ON ie.file_id = f.id AND ie.kind = 'open_index'
         WHERE f.state = 'available' AND f.duration_ms > 60000
           AND NOT EXISTS (SELECT 1 FROM trickplay tp WHERE tp.file_id = f.id AND (tp.status = 'ready' OR tp.created_at > now() - interval '7 days'))
           AND NOT EXISTS (SELECT 1 FROM trickplay tp WHERE tp.title_id = t.id AND tp.status = 'ready')",
    )
    .fetch_one(pool)
    .await?;
    let markers_episodes = sqlx::query_scalar(
        "WITH ep AS (
             SELECT DISTINCT e.id, e.parent_id AS season, (m.title_id IS NULL) AS lacking
             FROM titles se
             JOIN titles e ON e.parent_id = se.id AND e.kind = 'episode'
             JOIN files f ON f.title_id = e.id AND f.state = 'available' AND f.duration_ms > 300000
             JOIN index_entries ie ON ie.file_id = f.id AND ie.kind = 'open_index'
             LEFT JOIN media_markers m ON m.title_id = e.id
             WHERE se.kind = 'season' AND se.season_number > 0)
         SELECT count(*) FROM (SELECT lacking, count(*) OVER (PARTITION BY season) AS n FROM ep) x
         WHERE lacking AND n >= 2",
    )
    .fetch_one(pool)
    .await?;
    let markers_films = sqlx::query_scalar(
        "SELECT count(DISTINCT t.id)
         FROM titles t
         JOIN files f ON f.title_id = t.id AND f.state = 'available' AND f.duration_ms > 2400000
         JOIN index_entries ie ON ie.file_id = f.id AND ie.kind = 'open_index'
         WHERE t.kind = 'movie'
           AND NOT EXISTS (SELECT 1 FROM media_markers m WHERE m.title_id = t.id)",
    )
    .fetch_one(pool)
    .await?;
    let loudness = sqlx::query_scalar(
        "SELECT count(DISTINCT f.id)
         FROM files f
         JOIN titles t ON t.id = f.title_id AND t.kind IN ('movie', 'episode')
         JOIN index_entries ie ON ie.file_id = f.id AND ie.kind = 'open_index'
         WHERE f.state = 'available' AND f.duration_ms > 120000
           AND NOT EXISTS (SELECT 1 FROM file_loudness l WHERE l.file_id = f.id AND (l.error IS NULL OR l.measured_at > now() - interval '7 days'))",
    )
    .fetch_one(pool)
    .await?;
    Ok(AnalysisBacklog {
        trickplay,
        markers_episodes,
        markers_films,
        loudness,
    })
}

/// The chapters recorded for a file, in order.
pub async fn chapters_of_file(
    pool: &sqlx::PgPool,
    file: i64,
) -> Result<Vec<crate::dto::ChapterDto>, sqlx::Error> {
    Ok(sqlx::query_as::<_, (i64, i64, Option<String>)>(
        "SELECT start_ms, end_ms, title FROM file_chapters WHERE file_id = $1 ORDER BY idx",
    )
    .bind(file)
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(start_ms, end_ms, title)| crate::dto::ChapterDto {
        start_ms,
        end_ms,
        title,
    })
    .collect())
}

pub(crate) async fn markers(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Option<Markers>>, ApiError> {
    let id = crate::parse_id(&id)?;
    let q = state.qa(&a).await?;
    q.check_title(id).await?;
    Ok(Json(q.markers_of(id, None).await?))
}

pub(crate) async fn trickplay_manifest(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<TrickplayManifest>, ApiError> {
    let id = crate::parse_id(&id)?;
    let q = state.qa(&a).await?;
    q.check_title(id).await?;
    q.trickplay_of(id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("no preview thumbnails for this title yet"))
}

pub(crate) async fn trickplay_sheet(
    State(state): State<ApiState>,
    a: Authed,
    Path((id, file)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let id = crate::parse_id(&id)?;
    let n: i32 = file
        .strip_suffix(".jpg")
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| ApiError::not_found("no such sheet"))?;
    let q = state.qa(&a).await?;
    q.check_title(id).await?;
    let (file_id, m) = q
        .trickplay_row(id)
        .await?
        .ok_or_else(|| ApiError::not_found("no preview thumbnails for this title yet"))?;
    if n < 0 || n >= m.sheet_count {
        return Err(ApiError::not_found("no such sheet"));
    }
    let dir: PathBuf = state
        .hooks
        .trickplay_dir()
        .ok_or_else(|| ApiError::not_found("trickplay is not enabled"))?;
    let bytes = tokio::fs::read(dir.join(file_id.to_string()).join(format!("sheet-{n}.jpg")))
        .await
        .map_err(|_| ApiError::not_found("sheet missing"))?;
    Ok((
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        bytes,
    )
        .into_response())
}

#[cfg(test)]
mod frame_tests {
    use super::*;

    /// A sheet of 3 x 2 tiles of 4 x 2 pixels, every tile its own grey.
    fn sheet() -> Vec<u8> {
        let img = image::RgbImage::from_fn(12, 4, |x, y| {
            let n = (y / 2) * 3 + x / 4;
            image::Rgb([(n * 40 + 20) as u8; 3])
        });
        let mut out = std::io::Cursor::new(Vec::new());
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95)
            .encode_image(&img)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn the_frame_is_the_thumbnail_at_or_before_the_position() {
        // one every 10 s, 150 of them
        assert_eq!(frame_index(0, 10_000, 150), 0);
        assert_eq!(frame_index(9_999, 10_000, 150), 0);
        assert_eq!(frame_index(1_234_567, 10_000, 150), 123);
        assert_eq!(frame_index(99_999_999, 10_000, 150), 149);
        assert_eq!(
            frame_url(7, 123 * 10_000),
            "/api/v1/titles/7/frame/1230000.jpg"
        );
    }

    #[test]
    fn a_tile_is_cut_from_its_place_in_the_sheet() {
        let layout = Layout {
            interval_ms: 10_000,
            tile_width: 4,
            tile_height: 2,
            columns: 3,
            rows: 2,
            thumb_count: 6,
            sheet_count: 1,
        };
        // 40 s in is thumbnail 4: second row, second column
        let t = layout.locate(40_000);
        assert_eq!((t.sheet, t.x, t.y), (0, 4, 2));
        let jpeg = crop_tile(&sheet(), t.x, t.y, 4, 2).unwrap();
        let out = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        assert_eq!((out.width(), out.height()), (4, 2));
        let grey = i32::from(out.get_pixel(2, 1)[0]);
        assert!((grey - (4 * 40 + 20)).abs() <= 6, "grey {grey}");
        // outside the sheet, or not a picture: nothing
        assert!(crop_tile(&sheet(), 10, 2, 4, 2).is_none());
        assert!(crop_tile(b"not a jpeg", 0, 0, 4, 2).is_none());
    }
}

#[cfg(test)]
mod marker_fit_tests {
    use super::markers_fit_file;

    #[test]
    fn markers_only_fit_a_file_of_the_same_length() {
        assert!(markers_fit_file(Some(2_955_072), Some(2_955_072)));
        assert!(markers_fit_file(Some(2_955_072), Some(2_956_000)));
        assert!(!markers_fit_file(Some(2_955_072), Some(2_866_848)));
        assert!(markers_fit_file(None, Some(2_866_848)));
        assert!(markers_fit_file(Some(2_955_072), None));
    }
}
