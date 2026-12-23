//! Courses: a library kind for video courses. A course is stored as a show, its sections as
//! seasons and its lessons as episodes (see migration 1740), so a lesson plays through
//! `POST /titles/:id/play` and remembers where you were like any episode. These routes add what
//! a show page does not have: percent complete per course and section, "Continue course", the
//! files that go with a lesson, and the playback speed chosen for a course.

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::Response;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use tachyon_catalog::TitleId;

use crate::dto::Art;
use crate::error::ApiError;
use crate::queries::{art_for, pick_next, EpRow, Q};
use crate::{ApiState, Authed};

pub fn router() -> Router<ApiState> {
    Router::new()
        .route("/courses", get(list))
        .route("/courses/categories", get(categories))
        .route("/courses/:id", get(detail))
        .route("/courses/:id/speed", put(set_speed).delete(reset_speed))
        .route("/courses/:id/done", post(done_course).delete(undone_course))
        .route(
            "/courses/:id/sections/:section/done",
            post(done_section).delete(undone_section),
        )
        .route(
            "/courses/:id/lessons/:lesson/done",
            post(done_lesson).delete(undone_lesson),
        )
        .route("/courses/:id/resources/:resource/file", get(resource_file))
}

// ---- wire types -----------------------------------------------------------------------------

/// A course as listed: its numbers are this profile's.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseCard {
    pub id: String,
    pub library_id: Option<String>,
    pub title: String,
    pub instructor: Option<String>,
    pub category: Option<String>,
    pub art: Art,
    pub section_count: i64,
    pub lesson_count: i64,
    pub completed_lessons: i64,
    /// Whole percent of the lessons finished (100 only when all are).
    pub percent: i64,
    pub duration_ms: i64,
    /// The lesson "Continue course" opens (play it with `POST /titles/:id/play`); `None` for a
    /// course without playable lessons. When every lesson is finished it is the first lesson.
    pub continue_lesson_id: Option<String>,
    /// Every lesson is finished.
    pub completed: bool,
    /// The last time this profile played a lesson.
    pub last_played_at: Option<DateTime<Utc>>,
    pub added_at: DateTime<Utc>,
    /// Playback speed chosen for this course (1.0 when none).
    pub speed: f32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceDto {
    pub id: String,
    pub name: String,
    /// `pdf`, `archive`, `code`, `document`, `image`, `subtitle` or `other`.
    pub kind: String,
    pub mime: String,
    pub size: i64,
    /// Where to download it (needs the usual sign-in header).
    pub url: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonDto {
    /// The lesson's title id: play it with `POST /titles/:id/play`, mark it with
    /// `POST|DELETE /titles/:id/watched` or the `/courses/:id/lessons/:lesson/done` routes.
    pub id: String,
    /// Position inside its section, from 1.
    pub number: i32,
    /// Position in the whole course, from 1.
    pub index: i32,
    pub title: String,
    pub duration_ms: Option<i64>,
    pub position_ms: Option<i64>,
    pub watched: bool,
    /// 0..1 of an unfinished lesson, for a progress bar.
    pub progress: Option<f64>,
    pub resources: Vec<ResourceDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionDto {
    pub id: String,
    /// Position in the course, from 1.
    pub number: i32,
    pub title: String,
    pub lesson_count: i64,
    pub completed_lessons: i64,
    pub percent: i64,
    pub completed: bool,
    pub duration_ms: i64,
    pub resources: Vec<ResourceDto>,
    pub lessons: Vec<LessonDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseDetail {
    #[serde(flatten)]
    pub card: CourseCard,
    pub description: Option<String>,
    /// The lesson "Continue course" opens, with its section.
    #[serde(rename = "continue")]
    pub continue_lesson: Option<ContinueDto>,
    pub sections: Vec<SectionDto>,
    /// Files for the whole course (a syllabus, the source code).
    pub resources: Vec<ResourceDto>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContinueDto {
    pub lesson_id: String,
    pub section_id: String,
    pub section_title: String,
    pub title: String,
    pub index: i32,
    pub position_ms: Option<i64>,
    /// Started but not finished: the button says "Continue"; otherwise "Start" or "Watch again".
    pub resuming: bool,
}

// ---- lookups --------------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct LessonRow {
    course: i64,
    section: i64,
    section_number: i32,
    section_name: String,
    lesson: i64,
    lesson_number: i32,
    lesson_name: String,
    duration_ms: Option<i64>,
    position_ms: Option<i64>,
    played: Option<bool>,
    last_played: Option<DateTime<Utc>>,
}

/// The playable lessons (those with a file that is there) of some courses, in course order, with
/// this profile's progress.
async fn lessons_of(
    pool: &PgPool,
    courses: &[i64],
    profile: i64,
) -> Result<Vec<LessonRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT s.parent_id AS course, s.id AS section, s.season_number AS section_number, s.name AS section_name,
                e.id AS lesson, e.episode_number AS lesson_number, e.name AS lesson_name,
                f.duration_ms, ws.position_ms, ws.played, ws.last_played
         FROM titles s
         JOIN titles e ON e.parent_id = s.id AND e.kind = 'episode'
         JOIN LATERAL (SELECT max(duration_ms) AS duration_ms FROM files
                       WHERE title_id = e.id AND state = 'available' HAVING count(*) > 0) f ON true
         LEFT JOIN watch_state ws ON ws.title_id = e.id AND ws.profile_id = $2
         WHERE s.parent_id = ANY($1) AND s.kind = 'season' AND s.season_number > 0
         ORDER BY s.parent_id, s.season_number, e.episode_number",
    )
    .bind(courses)
    .bind(profile)
    .fetch_all(pool)
    .await?)
}

fn percent(done: i64, total: i64) -> i64 {
    if total <= 0 {
        0
    } else {
        done * 100 / total
    }
}

/// What "Continue course" opens among a course's lessons (in watch order): the lesson you were
/// part-way through, else the one after the last you finished, else the first not finished, and
/// the first lesson of a finished course.
fn continue_of(lessons: &[&LessonRow]) -> Option<i64> {
    let eps: Vec<EpRow> = lessons
        .iter()
        .map(|l| (l.lesson, l.position_ms, l.played, l.last_played))
        .collect();
    pick_next(&eps)
}

struct CourseMeta {
    id: i64,
    name: String,
    overview: Option<String>,
    metadata: serde_json::Value,
    library_id: Option<i64>,
    added_at: DateTime<Utc>,
    instructor: Option<String>,
    category: Option<String>,
    speed: Option<f32>,
}

type MetaRow = (
    i64,
    String,
    Option<String>,
    serde_json::Value,
    Option<i64>,
    DateTime<Utc>,
    Option<String>,
    Option<String>,
    Option<f32>,
);

const META_SQL: &str = "SELECT t.id, t.name, t.overview, t.metadata, t.library_id, t.added_at, ci.instructor, ci.category, cp.speed
    FROM course_info ci JOIN titles t ON t.id = ci.title_id
    LEFT JOIN course_prefs cp ON cp.course_id = t.id AND cp.profile_id = $2";

fn meta_of(r: MetaRow) -> CourseMeta {
    CourseMeta {
        id: r.0,
        name: r.1,
        overview: r.2,
        metadata: r.3,
        library_id: r.4,
        added_at: r.5,
        instructor: r.6,
        category: r.7,
        speed: r.8,
    }
}

fn card_of(m: &CourseMeta, lessons: &[&LessonRow]) -> CourseCard {
    let total = lessons.len() as i64;
    let done = lessons.iter().filter(|l| l.played == Some(true)).count() as i64;
    let mut sections: Vec<i64> = lessons.iter().map(|l| l.section).collect();
    sections.dedup();
    CourseCard {
        id: m.id.to_string(),
        library_id: m.library_id.map(|l| l.to_string()),
        title: m.name.clone(),
        instructor: m.instructor.clone(),
        category: m.category.clone(),
        art: art_for(&m.name, &m.metadata),
        section_count: sections.len() as i64,
        lesson_count: total,
        completed_lessons: done,
        percent: percent(done, total),
        duration_ms: lessons.iter().filter_map(|l| l.duration_ms).sum(),
        continue_lesson_id: continue_of(lessons).map(|i| i.to_string()),
        completed: total > 0 && done == total,
        last_played_at: lessons.iter().filter_map(|l| l.last_played).max(),
        added_at: m.added_at,
        speed: m.speed.unwrap_or(1.0),
    }
}

/// 404 unless the caller may see the title and it is a course.
async fn course_meta(
    state: &ApiState,
    q: &Q<'_>,
    a: &Authed,
    id: &str,
) -> Result<CourseMeta, ApiError> {
    let id = crate::parse_id(id).map_err(|_| ApiError::not_found("no such course"))?;
    q.check_title(id)
        .await
        .map_err(|_| ApiError::not_found("no such course"))?;
    let row: Option<MetaRow> = sqlx::query_as(&format!("{META_SQL} WHERE ci.title_id = $1"))
        .bind(id.0)
        .bind(a.profile.0)
        .fetch_optional(state.catalog.pool())
        .await?;
    row.map(meta_of)
        .ok_or_else(|| ApiError::not_found("no such course"))
}

// ---- list -----------------------------------------------------------------------------------

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ListQuery {
    library: Option<String>,
    q: Option<String>,
    category: Option<String>,
    /// `inprogress` (started, not finished), `notstarted` or `completed`.
    status: Option<String>,
    /// `recent` (added, default), `name`, `lastPlayed` (most recently played first) or `progress`.
    sort: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CoursePage {
    items: Vec<CourseCard>,
    next_cursor: Option<String>,
}

async fn list(
    State(state): State<ApiState>,
    a: Authed,
    Query(lq): Query<ListQuery>,
) -> Result<Json<CoursePage>, ApiError> {
    let q = state.qa(&a).await?;
    let pool = state.catalog.pool();
    let library: Option<i64> = match lq.library.as_deref() {
        Some(l) => Some(
            l.parse()
                .map_err(|_| ApiError::not_found("no such library"))?,
        ),
        None => None,
    };
    if let Some(l) = library {
        if q.allowed.as_ref().is_some_and(|al| !al.contains(&l)) {
            return Err(ApiError::not_found("no such library"));
        }
    }
    let status = match lq.status.as_deref() {
        None | Some("") | Some("all") => None,
        Some(s @ ("inprogress" | "notstarted" | "completed")) => Some(s),
        Some(_) => {
            return Err(ApiError::bad_request(
                "status must be inprogress, notstarted or completed",
            ))
        }
    };
    let sort = match lq.sort.as_deref() {
        None | Some("") | Some("recent") => "recent",
        Some(s @ ("name" | "lastPlayed" | "progress")) => s,
        Some(_) => {
            return Err(ApiError::bad_request(
                "sort must be recent, name, lastPlayed or progress",
            ))
        }
    };
    let limit = lq.limit.unwrap_or(40).clamp(1, 200);
    let offset: i64 = lq
        .cursor
        .as_deref()
        .map(|c| c.parse().unwrap_or(0))
        .unwrap_or(0);
    let like =
        lq.q.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| {
                format!(
                    "%{}%",
                    s.replace('\\', "\\\\")
                        .replace('%', "\\%")
                        .replace('_', "\\_")
                )
            });
    let category = lq
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    // Every course of the library with this profile's numbers, then filtered and paged here:
    // a library of courses is hundreds, not millions.
    let rows: Vec<MetaRow> = sqlx::query_as(&format!(
        "{META_SQL}
         WHERE ($1::bigint IS NULL OR t.library_id = $1)
           AND ($3::bigint[] IS NULL OR t.library_id = ANY($3))
           AND ($4::text IS NULL OR t.name ILIKE $4 OR ci.instructor ILIKE $4 OR ci.category ILIKE $4)
           AND ($5::text IS NULL OR lower(ci.category) = lower($5))
         ORDER BY t.id"
    ))
    .bind(library)
    .bind(a.profile.0)
    .bind(q.allowed.as_deref())
    .bind(like)
    .bind(category)
    .fetch_all(pool)
    .await?;
    let ids: Vec<i64> = rows.iter().map(|r| r.0).collect();
    let ids = q.visible(ids).await?;
    let lessons = lessons_of(pool, &ids, a.profile.0).await?;
    let mut cards: Vec<CourseCard> = Vec::new();
    for r in rows.into_iter().filter(|r| ids.contains(&r.0)) {
        let m = meta_of(r);
        let own: Vec<&LessonRow> = lessons.iter().filter(|l| l.course == m.id).collect();
        if own.is_empty() {
            continue;
        }
        let card = card_of(&m, &own);
        let keep = match status {
            None => true,
            Some("completed") => card.completed,
            Some("notstarted") => card.last_played_at.is_none() && card.completed_lessons == 0,
            Some(_) => {
                !card.completed && (card.last_played_at.is_some() || card.completed_lessons > 0)
            }
        };
        if keep {
            cards.push(card);
        }
    }
    match sort {
        "name" => cards.sort_by_key(|c| c.title.to_lowercase()),
        "lastPlayed" => cards.sort_by_key(|x| std::cmp::Reverse(x.last_played_at)),
        "progress" => cards.sort_by(|x, y| {
            y.percent
                .cmp(&x.percent)
                .then(y.last_played_at.cmp(&x.last_played_at))
        }),
        _ => cards.sort_by_key(|x| std::cmp::Reverse(x.added_at)),
    }
    let more = cards.len() as i64 > offset + limit;
    let items: Vec<CourseCard> = cards
        .into_iter()
        .skip(offset as usize)
        .take(limit as usize)
        .collect();
    Ok(Json(CoursePage {
        items,
        next_cursor: more.then(|| (offset + limit).to_string()),
    }))
}

#[derive(Serialize)]
struct CategoryCount {
    name: String,
    count: i64,
}

/// The categories in use with how many courses each has, most first.
async fn categories(
    State(state): State<ApiState>,
    a: Authed,
    Query(lq): Query<ListQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let q = state.qa(&a).await?;
    let library: Option<i64> = lq.library.as_deref().and_then(|l| l.parse().ok());
    let rows: Vec<(i64, String)> = sqlx::query_as(
        "SELECT t.id, ci.category FROM course_info ci JOIN titles t ON t.id = ci.title_id
         WHERE ci.category IS NOT NULL AND ($1::bigint IS NULL OR t.library_id = $1)
           AND ($2::bigint[] IS NULL OR t.library_id = ANY($2))
           AND EXISTS (SELECT 1 FROM titles s JOIN titles e ON e.parent_id = s.id AND e.kind = 'episode'
                       WHERE s.parent_id = t.id AND s.kind = 'season'
                         AND EXISTS (SELECT 1 FROM files f WHERE f.title_id = e.id AND f.state = 'available'))",
    )
    .bind(library)
    .bind(q.allowed.as_deref())
    .fetch_all(state.catalog.pool())
    .await?;
    let visible = q.visible(rows.iter().map(|r| r.0).collect()).await?;
    let mut counts: Vec<CategoryCount> = Vec::new();
    for (_, name) in rows.into_iter().filter(|r| visible.contains(&r.0)) {
        match counts
            .iter_mut()
            .find(|c| c.name.eq_ignore_ascii_case(&name))
        {
            Some(c) => c.count += 1,
            None => counts.push(CategoryCount { name, count: 1 }),
        }
    }
    counts.sort_by(|x, y| y.count.cmp(&x.count).then(x.name.cmp(&y.name)));
    Ok(Json(serde_json::json!({ "categories": counts })))
}

// ---- detail ---------------------------------------------------------------------------------

fn mime_of(name: &str) -> &'static str {
    match tachyon_media::kinds::extension(name).as_deref() {
        Some("pdf") => "application/pdf",
        Some("zip") => "application/zip",
        Some("7z") => "application/x-7z-compressed",
        Some("rar") => "application/vnd.rar",
        Some("gz" | "tgz") => "application/gzip",
        Some("srt") => "application/x-subrip",
        Some("vtt") => "text/vtt",
        Some(
            "txt" | "md" | "py" | "js" | "ts" | "java" | "c" | "cpp" | "cs" | "go" | "rs" | "rb"
            | "php" | "sh" | "css" | "html" | "json" | "xml" | "yml" | "yaml" | "sql" | "swift"
            | "kt",
        ) => "text/plain; charset=utf-8",
        Some("doc") => "application/msword",
        Some("docx") => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        Some("ppt") => "application/vnd.ms-powerpoint",
        Some("pptx") => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        Some("xls") => "application/vnd.ms-excel",
        Some("xlsx") => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        _ => "application/octet-stream",
    }
}

#[derive(sqlx::FromRow)]
struct ResourceRow {
    id: i64,
    section_id: Option<i64>,
    lesson_id: Option<i64>,
    name: String,
    kind: String,
    size: i64,
}

fn resource_dto(course: i64, r: &ResourceRow) -> ResourceDto {
    ResourceDto {
        id: r.id.to_string(),
        name: r.name.clone(),
        kind: r.kind.clone(),
        mime: mime_of(&r.name).to_owned(),
        size: r.size,
        url: format!("/api/v1/courses/{course}/resources/{}/file", r.id),
    }
}

async fn detail(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<CourseDetail>, ApiError> {
    let q = state.qa(&a).await?;
    let m = course_meta(&state, &q, &a, &id).await?;
    let pool = state.catalog.pool();
    let lessons = lessons_of(pool, &[m.id], a.profile.0).await?;
    let all: Vec<&LessonRow> = lessons.iter().collect();
    let card = card_of(&m, &all);
    let resources: Vec<ResourceRow> = sqlx::query_as(
        "SELECT id, section_id, lesson_id, name, kind, size FROM course_resources
         WHERE course_id = $1 ORDER BY lower(name), id",
    )
    .bind(m.id)
    .fetch_all(pool)
    .await?;
    let for_lesson = |l: i64| -> Vec<ResourceDto> {
        resources
            .iter()
            .filter(|r| r.lesson_id == Some(l))
            .map(|r| resource_dto(m.id, r))
            .collect()
    };
    let mut sections: Vec<SectionDto> = Vec::new();
    for (i, l) in lessons.iter().enumerate() {
        if sections
            .last()
            .is_none_or(|s| s.id != l.section.to_string())
        {
            sections.push(SectionDto {
                id: l.section.to_string(),
                number: l.section_number,
                title: l.section_name.clone(),
                lesson_count: 0,
                completed_lessons: 0,
                percent: 0,
                completed: false,
                duration_ms: 0,
                resources: resources
                    .iter()
                    .filter(|r| r.section_id == Some(l.section))
                    .map(|r| resource_dto(m.id, r))
                    .collect(),
                lessons: Vec::new(),
            });
        }
        let s = sections.last_mut().expect("just pushed");
        let watched = l.played == Some(true);
        s.lesson_count += 1;
        s.completed_lessons += i64::from(watched);
        s.duration_ms += l.duration_ms.unwrap_or(0);
        s.lessons.push(LessonDto {
            id: l.lesson.to_string(),
            number: l.lesson_number,
            index: i as i32 + 1,
            title: l.lesson_name.clone(),
            duration_ms: l.duration_ms,
            position_ms: l.position_ms.filter(|p| *p > 0),
            watched,
            progress: match (l.position_ms, l.duration_ms, watched) {
                (Some(p), Some(d), false) if p > 0 && d > 0 => Some((p as f64 / d as f64).min(1.0)),
                _ => None,
            },
            resources: for_lesson(l.lesson),
        });
    }
    for s in &mut sections {
        s.percent = percent(s.completed_lessons, s.lesson_count);
        s.completed = s.lesson_count > 0 && s.completed_lessons == s.lesson_count;
    }
    let continue_lesson = continue_of(&all).and_then(|cid| {
        let idx = lessons.iter().position(|l| l.lesson == cid)?;
        let l = &lessons[idx];
        Some(ContinueDto {
            lesson_id: cid.to_string(),
            section_id: l.section.to_string(),
            section_title: l.section_name.clone(),
            title: l.lesson_name.clone(),
            index: idx as i32 + 1,
            position_ms: l.position_ms.filter(|p| *p > 0 && l.played != Some(true)),
            resuming: l.played != Some(true) && l.position_ms.unwrap_or(0) > 0,
        })
    });
    Ok(Json(CourseDetail {
        card,
        description: m.overview.clone(),
        continue_lesson,
        sections,
        resources: resources
            .iter()
            .filter(|r| r.section_id.is_none() && r.lesson_id.is_none())
            .map(|r| resource_dto(m.id, r))
            .collect(),
    }))
}

// ---- speed ----------------------------------------------------------------------------------

#[derive(Deserialize)]
struct SpeedBody {
    speed: f32,
}

/// Playback speeds the apps offer run from 0.5x to 3x; the server takes anything from 0.25x to 4x.
async fn set_speed(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<SpeedBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !(0.25..=4.0).contains(&b.speed) || !b.speed.is_finite() {
        return Err(ApiError::bad_request("speed must be between 0.25 and 4"));
    }
    let q = state.qa(&a).await?;
    let m = course_meta(&state, &q, &a, &id).await?;
    // two decimals is all a speed picker needs, and keeps 1.25 from coming back as 1.2500001
    let speed = (b.speed * 100.0).round() / 100.0;
    sqlx::query(
        "INSERT INTO course_prefs (profile_id, course_id, speed) VALUES ($1, $2, $3)
         ON CONFLICT (profile_id, course_id) DO UPDATE SET speed = $3, updated_at = now()",
    )
    .bind(a.profile.0)
    .bind(m.id)
    .bind(speed)
    .execute(state.catalog.pool())
    .await?;
    Ok(Json(serde_json::json!({ "speed": speed })))
}

async fn reset_speed(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let q = state.qa(&a).await?;
    let m = course_meta(&state, &q, &a, &id).await?;
    sqlx::query("DELETE FROM course_prefs WHERE profile_id = $1 AND course_id = $2")
        .bind(a.profile.0)
        .bind(m.id)
        .execute(state.catalog.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- done / not done --------------------------------------------------------------------------

/// Marks a lesson, a section or the whole course done (or not), after checking that `target` is
/// part of the course.
async fn set_done(
    state: &ApiState,
    a: &Authed,
    course: &str,
    target: Option<(&str, &'static str)>,
    done: bool,
) -> Result<StatusCode, ApiError> {
    let q = state.qa(a).await?;
    let m = course_meta(state, &q, a, course).await?;
    let id = match target {
        None => m.id,
        Some((t, kind)) => {
            let t: i64 = t
                .parse()
                .map_err(|_| ApiError::not_found("no such lesson or section"))?;
            let ok: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM titles x LEFT JOIN titles p ON p.id = x.parent_id
                                WHERE x.id = $1 AND x.kind = $2
                                  AND (CASE WHEN $2 = 'season' THEN x.parent_id = $3 ELSE p.parent_id = $3 END))",
            )
            .bind(t)
            .bind(kind)
            .bind(m.id)
            .fetch_one(state.catalog.pool())
            .await?;
            if !ok {
                return Err(ApiError::not_found("no such lesson or section"));
            }
            t
        }
    };
    q.set_watched_tree(TitleId(id), a.profile, done).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn done_course(
    State(s): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    set_done(&s, &a, &id, None, true).await
}
async fn undone_course(
    State(s): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    set_done(&s, &a, &id, None, false).await
}
async fn done_section(
    State(s): State<ApiState>,
    a: Authed,
    Path((id, sec)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    set_done(&s, &a, &id, Some((&sec, "season")), true).await
}
async fn undone_section(
    State(s): State<ApiState>,
    a: Authed,
    Path((id, sec)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    set_done(&s, &a, &id, Some((&sec, "season")), false).await
}
async fn done_lesson(
    State(s): State<ApiState>,
    a: Authed,
    Path((id, l)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    set_done(&s, &a, &id, Some((&l, "episode")), true).await
}
async fn undone_lesson(
    State(s): State<ApiState>,
    a: Authed,
    Path((id, l)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    set_done(&s, &a, &id, Some((&l, "episode")), false).await
}

// ---- resource download ---------------------------------------------------------------------------

async fn resource_file(
    State(state): State<ApiState>,
    a: Authed,
    Path((id, rid)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let q = state.qa(&a).await?;
    let m = course_meta(&state, &q, &a, &id).await?;
    let rid: i64 = rid
        .parse()
        .map_err(|_| ApiError::not_found("no such resource"))?;
    let r: Option<(String, String, i64, String)> = sqlx::query_as(
        "SELECT r.name, r.path, r.size, s.name FROM course_resources r JOIN sources s ON s.id = r.source_id
         WHERE r.id = $1 AND r.course_id = $2",
    )
    .bind(rid)
    .bind(m.id)
    .fetch_optional(state.catalog.pool())
    .await?;
    let (name, path, size, source) = r.ok_or_else(|| ApiError::not_found("no such resource"))?;
    let mut res =
        crate::media::serve_source(&state, &source, &path, size, &headers, mime_of(&name)).await?;
    // a download keeps its name; the name may have anything in it, so only plain characters stay
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .filter(|c| *c != '"' && *c != '\\')
        .collect();
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{safe}\"")) {
        res.headers_mut().insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(res)
}
