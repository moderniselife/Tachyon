//! Duplicate report: titles whose extra copies are the same edition and no better than another
//! copy in any dimension. Read-only; nothing is deleted. See "Versions" in `docs/api.md`.

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::admin::AdminAuthed;
use crate::dto::VersionDto;
use crate::error::ApiError;
use crate::ApiState;

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new().route("/duplicates", get(duplicates))
}

#[derive(Debug, Deserialize)]
struct DupQuery {
    limit: Option<usize>,
    offset: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateCopy {
    #[serde(flatten)]
    pub version: VersionDto,
    pub path: String,
    /// Same edition and the same or worse in every dimension than `keptBy`.
    pub redundant: bool,
    /// The copy that makes this one redundant (a `fileId`).
    pub kept_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateItem {
    pub title_id: String,
    /// `movie` or `episode`.
    pub kind: String,
    pub title: String,
    pub show_title: Option<String>,
    pub code: Option<String>,
    pub year: Option<i32>,
    /// Bytes used by the redundant copies.
    pub reclaimable_bytes: i64,
    /// Every copy of the title, best first.
    pub copies: Vec<DuplicateCopy>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateReport {
    /// Titles with at least one redundant copy.
    pub titles: usize,
    pub redundant_files: usize,
    pub reclaimable_bytes: i64,
    pub offset: usize,
    pub limit: usize,
    pub items: Vec<DuplicateItem>,
}

type TitleRow = (
    i64,
    String,
    String,
    Option<i32>,
    Option<i32>,
    Option<i32>,
    Option<String>,
    Option<i32>,
);

/// One title with redundant copies: (title, versions, redundant (file, kept by), reclaimable bytes).
type Found = (i64, Vec<tachyon_catalog::Version>, Vec<(i64, i64)>, i64);

/// The scan reads every multi-version title (hundreds of thousands of files on a big library, a few
/// seconds), and the report only reads: keep it for a few minutes so paging and revisits are quick.
const DUP_CACHE_FOR: std::time::Duration = std::time::Duration::from_secs(300);
static DUP_CACHE: tokio::sync::Mutex<Option<(std::time::Instant, std::sync::Arc<Vec<Found>>)>> =
    tokio::sync::Mutex::const_new(None);

async fn duplicate_scan(pool: &sqlx::PgPool) -> Result<std::sync::Arc<Vec<Found>>, ApiError> {
    let mut cache = DUP_CACHE.lock().await;
    if let Some((at, found)) = cache.as_ref() {
        if at.elapsed() < DUP_CACHE_FOR {
            return Ok(found.clone());
        }
    }
    let all = tachyon_catalog::multi_version(pool).await?;
    let mut by_title: Vec<(i64, Vec<tachyon_catalog::Version>)> = Vec::new();
    for v in all {
        match by_title.last_mut() {
            Some((t, list)) if *t == v.title_id => list.push(v),
            _ => by_title.push((v.title_id, vec![v])),
        }
    }
    let mut found = Vec::new();
    for (t, versions) in by_title {
        let red = tachyon_catalog::redundant(&versions);
        if red.is_empty() {
            continue;
        }
        let bytes: i64 = red
            .iter()
            .filter_map(|(id, _)| versions.iter().find(|v| v.file_id == *id))
            .map(|v| v.size)
            .sum();
        found.push((t, versions, red, bytes));
    }
    found.sort_by_key(|(t, _, _, bytes)| (std::cmp::Reverse(*bytes), *t));
    let found = std::sync::Arc::new(found);
    *cache = Some((std::time::Instant::now(), found.clone()));
    Ok(found)
}

async fn duplicates(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Query(q): Query<DupQuery>,
) -> Result<Json<DuplicateReport>, ApiError> {
    let pool = st.catalog.pool();
    let found = duplicate_scan(pool).await?;
    let titles = found.len();
    let redundant_files = found.iter().map(|f| f.2.len()).sum();
    let reclaimable_bytes = found.iter().map(|f| f.3).sum();
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let offset = q.offset.unwrap_or(0);
    let page: Vec<_> = found.iter().skip(offset).take(limit).cloned().collect();

    let ids: Vec<i64> = page.iter().map(|f| f.0).collect();
    let rows: Vec<TitleRow> = sqlx::query_as(
        "SELECT t.id, t.kind, t.name, t.year, t.episode_number, se.season_number, sh.name, sh.year
         FROM titles t LEFT JOIN titles se ON t.kind = 'episode' AND se.id = t.parent_id
         LEFT JOIN titles sh ON t.kind = 'episode' AND sh.id = se.parent_id
         WHERE t.id = ANY($1)",
    )
    .bind(&ids)
    .fetch_all(pool)
    .await?;
    let names: HashMap<i64, TitleRow> = rows.into_iter().map(|r| (r.0, r)).collect();

    let items = page
        .into_iter()
        .map(|(t, versions, red, bytes)| {
            let info = names.get(&t);
            let dtos = VersionDto::list(&versions);
            let copies = versions
                .iter()
                .zip(dtos)
                .map(|(v, dto)| {
                    let by = red
                        .iter()
                        .find(|(id, _)| *id == v.file_id)
                        .map(|(_, k)| k.to_string());
                    DuplicateCopy {
                        version: dto,
                        path: v.path.clone(),
                        redundant: by.is_some(),
                        kept_by: by,
                    }
                })
                .collect();
            DuplicateItem {
                title_id: t.to_string(),
                kind: info.map(|i| i.1.clone()).unwrap_or_else(|| "movie".into()),
                title: info.map(|i| i.2.clone()).unwrap_or_default(),
                show_title: info.and_then(|i| i.6.clone()),
                code: info.and_then(|i| i.4.map(|e| format!("S{:02}E{:02}", i.5.unwrap_or(0), e))),
                year: info.and_then(|i| i.3),
                reclaimable_bytes: bytes,
                copies,
            }
        })
        .collect();
    Ok(Json(DuplicateReport {
        titles,
        redundant_files,
        reclaimable_bytes,
        offset,
        limit,
        items,
    }))
}
