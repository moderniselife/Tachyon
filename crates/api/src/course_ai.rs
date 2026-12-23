//! The AI's help with courses (optional: it needs the AI settings, the same ones as the match
//! assistant). For each course the scan made it suggests a clean title, the instructor, a short
//! description and a category; for a course whose folders are flat it suggests sections; for
//! small courses and sibling folders it suggests what belongs together. Suggestions it is sure
//! of (at or above [`APPLY_AT`], the match assistant's threshold) are applied at once; the rest
//! wait in the Courses tab of Review.

use std::collections::{BTreeMap, HashMap};

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::Row;
use tachyon_ai::{AiError, AiService, Feature};
use tachyon_catalog::{Catalog, Decided, Decision, SourceId, CATEGORIES};

use crate::admin::{AdminAuthed, AdminHooks};
use crate::{ApiError, ApiState};

/// Applied at or above this confidence: the same as the match assistant (`ai_match`).
pub const APPLY_AT: f64 = 0.85;
/// A course with at least this many lessons in one section is offered to the AI to split.
const FLAT_AT: usize = 12;
/// Lessons shown to the model for a description.
const SAMPLE: usize = 40;

const DETAILS_SYSTEM: &str = "You tidy the details of an online course in a personal media library. \
You get the folder name, the names the scan made (title, sections, lessons) and the downloads. \
Answer with JSON only: {\"title\": string, \"instructor\": string|null, \"description\": string, \"category\": string, \"confidence\": number, \"explanation\": string}. \
title is the course's proper name without site tags (no 'Udemy', '[FreeCourseSite]', years in brackets, quality or file tags). \
instructor only if the names say it (a folder like 'Name - Course' or a known course); never guess. \
description is one or two plain sentences on what the course teaches, based on the lesson names. \
category is exactly one of the categories given. confidence is 0 to 1; use 0.9+ only when the names make the title and category clear.";

const SECTIONS_SYSTEM: &str = "You split the lessons of an online course that sits in one flat folder into sections. \
You get the lessons in order, each with a number. Answer with JSON only: \
{\"sections\": [{\"title\": string, \"start\": number}], \"confidence\": number, \"explanation\": string}. \
start is the number of the section's first lesson; the first section starts at 1 and starts only go up. \
Make sections only where the lesson names show topics (about 3 to 30 lessons each); titles are short and plain. \
If the names show no structure at all, answer with one section and confidence 0.";

const STRUCTURE_SYSTEM: &str = "You check which course folders in one place belong together. \
You get courses (id, folder name, lesson count, section titles) that sit in the same parent folder. \
Answer with JSON only: {\"merge\": [{\"courses\": [id], \"confidence\": number, \"explanation\": string}], \
\"strays\": [{\"course\": id, \"into\": id, \"confidence\": number, \"explanation\": string}]}. \
merge: several folders that are the sections or parts of ONE course (for example 'Python - Part 1', 'Python - Part 2'); \
list every id of that course. strays: a small course (a few lessons) that is clearly loose lessons of another course in the list; \
'into' is that course's id. Leave both empty unless you are sure: two separate courses on the same subject are not a merge.";

/// What the AI says about one course.
#[derive(Debug, Clone, PartialEq)]
pub struct Details {
    pub title: String,
    pub instructor: Option<String>,
    pub description: String,
    pub category: String,
    pub confidence: f64,
    pub explanation: String,
}

fn text(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("null"))
        .map(str::to_owned)
}

fn confidence(v: &Value) -> Result<f64, String> {
    v.get("confidence")
        .and_then(Value::as_f64)
        .map(|c| c.clamp(0.0, 1.0))
        .ok_or_else(|| "confidence is missing".to_owned())
}

pub fn parse_details(v: &Value) -> Result<Details, String> {
    let title = text(v, "title").ok_or("title is missing")?;
    if title.chars().count() > 160 {
        return Err("title is too long".into());
    }
    Ok(Details {
        title,
        instructor: text(v, "instructor").filter(|s| s.chars().count() <= 80),
        description: text(v, "description")
            .map(|d| d.chars().take(500).collect())
            .unwrap_or_default(),
        category: tachyon_catalog::category_of(&text(v, "category").unwrap_or_default()).to_owned(),
        confidence: confidence(v)?,
        explanation: text(v, "explanation")
            .map(|d| d.chars().take(300).collect())
            .unwrap_or_default(),
    })
}

/// The sections the model chose, as (title, number of the first lesson, 1-based), checked
/// against how many lessons there are.
pub fn parse_sections(v: &Value, lessons: usize) -> Result<(Vec<(String, usize)>, f64), String> {
    let list = v
        .get("sections")
        .and_then(Value::as_array)
        .ok_or("sections is missing")?;
    let mut out: Vec<(String, usize)> = Vec::new();
    for s in list {
        let title = text(s, "title").ok_or("a section has no title")?;
        let start = s
            .get("start")
            .and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f as u64)))
            .ok_or("a section has no start")? as usize;
        if start == 0 || start > lessons {
            return Err(format!(
                "start {start} is not a lesson number (1 to {lessons})"
            ));
        }
        if out.last().is_some_and(|(_, p)| *p >= start) {
            return Err("starts must go up".into());
        }
        out.push((title.chars().take(120).collect(), start));
    }
    if out.is_empty() {
        return Err("no sections".into());
    }
    if out[0].1 != 1 {
        return Err("the first section must start at lesson 1".into());
    }
    Ok((out, confidence(v)?))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Structure {
    pub merges: Vec<(Vec<i64>, f64, String)>,
    pub strays: Vec<(i64, i64, f64, String)>,
}

/// What the model grouped, leaving out anything that names a course it was not given.
pub fn parse_structure(v: &Value, known: &[i64]) -> Result<Structure, String> {
    let ids = |x: &Value| x.as_i64().filter(|i| known.contains(i));
    let mut s = Structure {
        merges: Vec::new(),
        strays: Vec::new(),
    };
    for m in v
        .get("merge")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let list: Vec<i64> = m
            .get("courses")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(ids).collect())
            .unwrap_or_default();
        let given = m
            .get("courses")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        // a merge that names a course that was not given is left out, never guessed at
        if list.len() == given && list.len() >= 2 {
            s.merges.push((
                list,
                confidence(m)?,
                text(m, "explanation").unwrap_or_default(),
            ));
        }
    }
    for m in v
        .get("strays")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let (Some(a), Some(b)) = (m.get("course").and_then(ids), m.get("into").and_then(ids))
        else {
            // left out, never guessed at
            continue;
        };
        if a != b {
            s.strays.push((
                a,
                b,
                confidence(m)?,
                text(m, "explanation").unwrap_or_default(),
            ));
        }
    }
    Ok(s)
}

#[derive(Debug, Clone)]
struct Outline {
    id: i64,
    name: String,
    source_id: SourceId,
    folder: String,
    /// (section title, [(lesson title, path)])
    sections: Vec<(String, Vec<(String, String)>)>,
    resources: Vec<String>,
}

impl Outline {
    fn lessons(&self) -> usize {
        self.sections.iter().map(|s| s.1.len()).sum()
    }
}

async fn outline(catalog: &Catalog, id: i64) -> Result<Option<Outline>, ApiError> {
    let Some(head) = sqlx::query(
        "SELECT t.name, ci.source_id, ci.folder FROM titles t JOIN course_info ci ON ci.title_id = t.id WHERE t.id = $1",
    )
    .bind(id)
    .fetch_optional(catalog.pool())
    .await?
    else {
        return Ok(None);
    };
    let rows = sqlx::query(
        "SELECT s.season_number, s.name AS section, e.name AS lesson, f.path
         FROM titles s JOIN titles e ON e.parent_id = s.id AND e.kind = 'episode'
         JOIN LATERAL (SELECT path FROM files f WHERE f.title_id = e.id AND f.state = 'available' ORDER BY id LIMIT 1) f ON true
         WHERE s.parent_id = $1 AND s.kind = 'season' AND s.season_number > 0
         ORDER BY s.season_number, e.episode_number",
    )
    .bind(id)
    .fetch_all(catalog.pool())
    .await?;
    let mut by: BTreeMap<i32, (String, Vec<(String, String)>)> = BTreeMap::new();
    for r in rows {
        let e = by
            .entry(r.get("season_number"))
            .or_insert_with(|| (r.get("section"), Vec::new()));
        e.1.push((r.get("lesson"), r.get("path")));
    }
    let resources: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM course_resources WHERE course_id = $1 ORDER BY id LIMIT 12",
    )
    .bind(id)
    .fetch_all(catalog.pool())
    .await?;
    Ok(Some(Outline {
        id,
        name: head.get("name"),
        source_id: head.get("source_id"),
        folder: head.get("folder"),
        sections: by.into_values().collect(),
        resources,
    }))
}

fn names(o: &Outline) -> Value {
    let lessons: Vec<&str> = o
        .sections
        .iter()
        .flat_map(|s| s.1.iter().map(|l| l.0.as_str()))
        .collect();
    // an even sample when there are many
    let step = lessons.len().div_ceil(SAMPLE).max(1);
    json!({
        "folder": o.folder.rsplit('/').next().unwrap_or(""),
        "parentFolders": o.folder.rsplit('/').skip(1).take(2).collect::<Vec<_>>(),
        "scanTitle": o.name,
        "sections": o.sections.iter().map(|s| &s.0).take(40).collect::<Vec<_>>(),
        "lessonCount": lessons.len(),
        "lessons": lessons.iter().step_by(step).collect::<Vec<_>>(),
        "downloads": o.resources,
        "categories": CATEGORIES,
    })
}

/// A decided suggestion made real: rebuild the folders it changed, and delete the courses that
/// ended up with no lessons.
pub async fn settle(
    catalog: &Catalog,
    hooks: &dyn AdminHooks,
    d: &Decided,
) -> Result<(), ApiError> {
    if !d.rebuild.is_empty() {
        hooks.rebuild_courses(&d.rebuild).await;
        sqlx::query(
            "DELETE FROM titles WHERE kind = 'show' AND id IN (SELECT title_id FROM course_info) AND NOT EXISTS (
                 SELECT 1 FROM titles s JOIN titles e ON e.parent_id = s.id AND e.kind = 'episode'
                 WHERE s.parent_id = titles.id AND s.kind = 'season')",
        )
        .execute(catalog.pool())
        .await?;
    }
    Ok(())
}

fn stop(e: &AiError) -> bool {
    matches!(
        e,
        AiError::Budget(_) | AiError::Off | AiError::FeatureOff(_) | AiError::NotConfigured(_)
    )
}

/// One pass: at most `limit` courses get details; flat courses and sibling folders are looked at
/// too. Returns what happened, for the task's report.
pub async fn pass(
    ai: &AiService,
    catalog: &Catalog,
    hooks: &dyn AdminHooks,
    limit: i64,
) -> Result<Value, ApiError> {
    let model = ai.settings().llm.model.clone();
    let mut sum = Counts::default();
    let mut stopped: Option<String> = None;

    // 1. details
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT ci.title_id FROM course_info ci
         WHERE ci.detected->>'by' = 'scan'
           AND NOT EXISTS (SELECT 1 FROM course_suggestions q WHERE q.course_id = ci.title_id AND q.kind = 'details')
         ORDER BY ci.title_id LIMIT $1",
    )
    .bind(limit)
    .fetch_all(catalog.pool())
    .await?;
    for id in ids {
        let Some(o) = outline(catalog, id).await? else {
            continue;
        };
        if o.lessons() == 0 {
            continue;
        }
        let user = names(&o).to_string();
        match ai
            .complete_json(
                Feature::Organise,
                DETAILS_SYSTEM,
                &user,
                700,
                2,
                parse_details,
            )
            .await
        {
            Ok(d) => {
                let proposal = json!({ "title": d.title, "instructor": d.instructor, "description": d.description, "category": d.category });
                let q = catalog
                    .add_course_suggestion(
                        "details",
                        Some(id),
                        o.source_id,
                        &o.folder,
                        &proposal,
                        d.confidence,
                        &d.explanation,
                        &model,
                    )
                    .await?;
                sum.queued += 1;
                if d.confidence >= APPLY_AT {
                    sum.apply(catalog, hooks, q).await;
                }
            }
            Err(e) if stop(&e) => {
                stopped = Some(e.to_string());
                break;
            }
            Err(e) => {
                eprintln!("DBG {e}");
                tracing::info!(course = id, "course details not made: {e}");
                sum.failed += 1;
            }
        }
    }

    // 2. sections for flat courses
    if stopped.is_none() {
        let flat: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT t.id, count(*) FROM titles t
             JOIN titles s ON s.parent_id = t.id AND s.kind = 'season' AND s.season_number > 0
             JOIN titles e ON e.parent_id = s.id AND e.kind = 'episode'
             JOIN course_info ci ON ci.title_id = t.id
             WHERE t.kind = 'show'
               AND NOT EXISTS (SELECT 1 FROM course_suggestions q WHERE q.course_id = t.id AND q.kind = 'sections')
               AND NOT EXISTS (SELECT 1 FROM course_hints h WHERE h.source_id = ci.source_id AND h.kind = 'sections' AND h.key = ci.folder)
               AND (SELECT count(*) FROM titles x WHERE x.parent_id = t.id AND x.kind = 'season' AND x.season_number > 0) = 1
             GROUP BY t.id HAVING count(*) >= $1 ORDER BY t.id LIMIT $2",
        )
        .bind(FLAT_AT as i64)
        .bind(limit)
        .fetch_all(catalog.pool())
        .await?;
        for (id, _) in flat {
            let Some(o) = outline(catalog, id).await? else {
                continue;
            };
            let lessons: Vec<(String, String)> =
                o.sections.iter().flat_map(|s| s.1.clone()).collect();
            let numbered: Vec<Value> = lessons
                .iter()
                .enumerate()
                .map(|(i, l)| json!({ "n": i + 1, "title": l.0 }))
                .collect();
            let user = json!({ "course": o.name, "lessons": numbered }).to_string();
            let n = lessons.len();
            match ai
                .complete_json(Feature::Organise, SECTIONS_SYSTEM, &user, 1500, 2, |v| {
                    parse_sections(v, n)
                })
                .await
            {
                Ok((secs, conf)) if secs.len() >= 2 => {
                    let proposal = json!({
                        "sections": secs.iter().map(|(t, i)| json!({ "title": t, "start": lessons[i - 1].1 })).collect::<Vec<_>>(),
                        // for people: the lesson names each section starts at
                        "preview": secs.iter().map(|(t, i)| json!({ "title": t, "firstLesson": lessons[i - 1].0 })).collect::<Vec<_>>(),
                    });
                    let q = catalog
                        .add_course_suggestion(
                            "sections",
                            Some(id),
                            o.source_id,
                            &o.folder,
                            &proposal,
                            conf,
                            "Sections from the lesson names",
                            &model,
                        )
                        .await?;
                    sum.queued += 1;
                    if conf >= APPLY_AT {
                        sum.apply(catalog, hooks, q).await;
                    }
                }
                // nothing to split: remember it was asked, so it is not asked again
                Ok((_, conf)) => {
                    catalog
                        .add_course_suggestion(
                            "sections",
                            Some(id),
                            o.source_id,
                            &o.folder,
                            &json!({"sections": []}),
                            conf,
                            "No sections to make",
                            &model,
                        )
                        .await?;
                    sqlx::query("UPDATE course_suggestions SET status = 'rejected', decided_at = now() WHERE course_id = $1 AND kind = 'sections' AND status = 'pending'")
                        .bind(id)
                        .execute(catalog.pool())
                        .await?;
                }
                Err(e) if stop(&e) => {
                    stopped = Some(e.to_string());
                    break;
                }
                Err(e) => {
                    eprintln!("DBG {e}");
                    tracing::info!(course = id, "course sections not made: {e}");
                    sum.failed += 1;
                }
            }
        }
    }

    // 3. sibling folders and small courses
    if stopped.is_none() {
        let groups: Vec<(SourceId, String, Vec<i64>)> = sqlx::query_as(
            "SELECT g.source_id, g.parent, g.ids FROM (
                 SELECT ci.source_id, regexp_replace(ci.folder, '/[^/]*$', '') AS parent, array_agg(ci.title_id ORDER BY ci.title_id) AS ids
                 FROM course_info ci WHERE position('/' in ci.folder) > 0
                 GROUP BY 1, 2 HAVING count(*) BETWEEN 2 AND 25) g
             WHERE NOT EXISTS (SELECT 1 FROM course_suggestions q WHERE q.source_id = g.source_id AND q.kind IN ('merge', 'stray') AND q.folder = g.parent)
             ORDER BY 1, 2 LIMIT $1",
        )
        .bind(limit)
        .fetch_all(catalog.pool())
        .await?;
        for (source, parent, ids) in groups {
            let mut outs = Vec::new();
            for id in &ids {
                if let Some(o) = outline(catalog, *id).await? {
                    outs.push(o);
                }
            }
            let user = json!({
                "parentFolder": parent.rsplit('/').next().unwrap_or(""),
                "courses": outs.iter().map(|o| json!({
                    "id": o.id,
                    "folder": o.folder.rsplit('/').next().unwrap_or(""),
                    "lessons": o.lessons(),
                    "sections": o.sections.iter().map(|s| &s.0).take(12).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
            })
            .to_string();
            let known: Vec<i64> = ids.clone();
            let got = ai
                .complete_json(Feature::Organise, STRUCTURE_SYSTEM, &user, 1200, 2, |v| {
                    parse_structure(v, &known)
                })
                .await;
            let st = match got {
                Ok(s) => s,
                Err(e) if stop(&e) => {
                    stopped = Some(e.to_string());
                    break;
                }
                Err(e) => {
                    eprintln!("DBG {e}");
                    tracing::info!(folder = %parent, "course structure not made: {e}");
                    sum.failed += 1;
                    continue;
                }
            };
            let by_id: HashMap<i64, &Outline> = outs.iter().map(|o| (o.id, o)).collect();
            let mut asked = false;
            for (members, conf, why) in st.merges {
                // a merge makes the parent folder the course, so it has to be all of the parent's courses
                let mut a = members.clone();
                a.sort_unstable();
                if a != ids {
                    continue;
                }
                asked = true;
                let proposal = json!({
                    "root": parent,
                    "courses": members.iter().filter_map(|i| by_id.get(i)).map(|o| json!({"id": o.id.to_string(), "title": o.name})).collect::<Vec<_>>(),
                });
                let q = catalog
                    .add_course_suggestion(
                        "merge",
                        Some(members[0]),
                        source,
                        &parent,
                        &proposal,
                        conf,
                        &why,
                        &model,
                    )
                    .await?;
                sum.queued += 1;
                if conf >= APPLY_AT {
                    sum.apply(catalog, hooks, q).await;
                }
            }
            for (from, into, conf, why) in st.strays {
                let (Some(a), Some(b)) = (by_id.get(&from), by_id.get(&into)) else {
                    continue;
                };
                // only small courses move
                if a.lessons() > 6 || a.lessons() == 0 {
                    continue;
                }
                asked = true;
                let assignments: Vec<Value> = a
                    .sections
                    .iter()
                    .flat_map(|s| s.1.iter())
                    .map(|l| json!({ "path": l.1, "course": b.folder }))
                    .collect();
                let proposal = json!({
                    "assignments": assignments,
                    "from": { "id": a.id.to_string(), "title": a.name },
                    "into": { "id": b.id.to_string(), "title": b.name },
                    "lessons": a.sections.iter().flat_map(|s| s.1.iter().map(|l| l.0.clone())).collect::<Vec<_>>(),
                });
                // the course the lessons leave is rebuilt too (it is emptied and removed)
                let q = catalog
                    .add_course_suggestion(
                        "stray",
                        Some(a.id),
                        source,
                        &b.folder,
                        &proposal,
                        conf,
                        &why,
                        &model,
                    )
                    .await?;
                sum.queued += 1;
                if conf >= APPLY_AT {
                    sum.apply(catalog, hooks, q).await;
                }
            }
            if !asked {
                // looked at, nothing to say: not asked again until a course is added
                catalog
                    .add_course_suggestion(
                        "stray",
                        None,
                        source,
                        &parent,
                        &json!({"assignments": []}),
                        0.0,
                        "Nothing to group",
                        &model,
                    )
                    .await?;
                sqlx::query("UPDATE course_suggestions SET status = 'rejected', decided_at = now() WHERE source_id = $1 AND folder = $2 AND course_id IS NULL AND status = 'pending'")
                    .bind(source)
                    .bind(&parent)
                    .execute(catalog.pool())
                    .await?;
            }
        }
    }

    Ok(
        json!({ "queued": sum.queued, "autoApplied": sum.applied, "failed": sum.failed, "stopped": stopped }),
    )
}

#[derive(Default)]
struct Counts {
    queued: u32,
    applied: u32,
    failed: u32,
}

impl Counts {
    async fn apply(&mut self, catalog: &Catalog, hooks: &dyn AdminHooks, id: i64) {
        match catalog
            .decide_course_suggestion(id, Decision::Accept, None, true)
            .await
        {
            Ok(d) => {
                if let Err(e) = settle(catalog, hooks, &d).await {
                    tracing::warn!(
                        suggestion = id,
                        "course suggestion applied but not rebuilt: {}",
                        e.message
                    );
                }
                self.applied += 1;
            }
            Err(e) => tracing::info!(suggestion = id, "course suggestion not applied: {e}"),
        }
    }
}

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/courses/review", get(list))
        .route("/courses/review/scan", post(scan))
        .route("/courses/review/:id/accept", post(accept))
        .route("/courses/review/:id/reject", post(reject))
        .route("/courses/review/:id/undo", post(undo))
}

#[derive(Deserialize)]
struct ListQuery {
    status: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

fn cat_err(e: tachyon_catalog::Error) -> ApiError {
    match e {
        tachyon_catalog::Error::NotFound(_) => ApiError::not_found("no such suggestion"),
        tachyon_catalog::Error::Conflict(m) => ApiError::conflict(m),
        e => ApiError::internal(&e.to_string()),
    }
}

/// `GET /admin/courses/review?status=pending|accepted|rejected|undone|all`
async fn list(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Query(q): Query<ListQuery>,
) -> Result<Json<Value>, ApiError> {
    let status = q.status.filter(|s| !s.is_empty() && s != "all");
    if status
        .as_deref()
        .is_some_and(|s| !["pending", "accepted", "rejected", "undone"].contains(&s))
    {
        return Err(ApiError::bad_request(
            "status must be pending, accepted, rejected, undone or all",
        ));
    }
    let items = st
        .catalog
        .course_suggestions(
            status.as_deref(),
            q.limit.unwrap_or(50).clamp(1, 200),
            q.offset.unwrap_or(0).max(0),
        )
        .await
        .map_err(cat_err)?;
    let counts = st
        .catalog
        .course_suggestion_counts()
        .await
        .map_err(cat_err)?;
    Ok(Json(json!({ "items": items, "counts": counts })))
}

async fn decide(st: &ApiState, id: i64, d: Decision, actor: i64) -> Result<Json<Value>, ApiError> {
    let done = st
        .catalog
        .decide_course_suggestion(id, d, Some(actor), false)
        .await
        .map_err(cat_err)?;
    settle(&st.catalog, &*st.admin.hooks, &done).await?;
    Ok(Json(
        json!({ "id": id, "status": done.status, "note": done.note }),
    ))
}

async fn accept(
    State(st): State<ApiState>,
    AdminAuthed(a): AdminAuthed,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    decide(&st, id, Decision::Accept, a.user).await
}

async fn reject(
    State(st): State<ApiState>,
    AdminAuthed(a): AdminAuthed,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    let _ = decide(&st, id, Decision::Reject, a.user).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn undo(
    State(st): State<ApiState>,
    AdminAuthed(a): AdminAuthed,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    decide(&st, id, Decision::Undo, a.user).await
}

#[derive(Deserialize, Default)]
struct ScanQuery {
    limit: Option<i64>,
}

/// `POST /admin/courses/review/scan`: runs a pass now (waits for it) and says what it did.
async fn scan(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Query(q): Query<ScanQuery>,
) -> Result<Json<Value>, ApiError> {
    let ai = st
        .ai
        .as_ref()
        .ok_or_else(|| ApiError::not_found("AI features are not available on this server"))?;
    ai.gate(Feature::Organise)
        .map_err(|e| ApiError::unavailable(&e.to_string()))?;
    Ok(Json(
        pass(
            ai,
            &st.catalog,
            &*st.admin.hooks,
            q.limit.unwrap_or(10).clamp(1, 50),
        )
        .await?,
    ))
}
