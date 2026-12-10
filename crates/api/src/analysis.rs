//! Trickplay sheets and intro/credits markers: what the background analysis stored.
//! The workers live in the server (they need ffmpeg and the stream URLs); this serves the results.

use std::path::PathBuf;

use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use tachyon_catalog::TitleId;

use crate::dto::{Markers, TrickplayManifest};
use crate::queries::Q;
use crate::{ApiError, ApiState, Authed};

/// file_id, interval_ms, tile_width, tile_height, tile_columns, tile_rows, thumb_count, sheet_count
type TrickplayRow = (i64, i32, i32, i32, i32, i32, i32, i32);

impl Q<'_> {
    /// Intro and credits positions of an episode, when any were found.
    pub async fn markers_of(&self, title: TitleId) -> Result<Option<Markers>, ApiError> {
        let row: Option<(Option<i64>, Option<i64>, Option<i64>)> =
            sqlx::query_as("SELECT intro_start_ms, intro_end_ms, credits_start_ms FROM media_markers WHERE title_id = $1")
                .bind(title.0)
                .fetch_optional(self.pool)
                .await?;
        Ok(row
            .filter(|r| (r.0.is_some() && r.1.is_some()) || r.2.is_some())
            .map(|(intro_start_ms, intro_end_ms, credits_start_ms)| Markers {
                intro_start_ms,
                intro_end_ms,
                credits_start_ms,
            }))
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

pub(crate) async fn markers(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Option<Markers>>, ApiError> {
    let id = crate::parse_id(&id)?;
    let q = state.qa(&a).await?;
    q.check_title(id).await?;
    Ok(Json(q.markers_of(id).await?))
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
