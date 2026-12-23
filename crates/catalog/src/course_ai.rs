//! The AI's suggestions for courses and the hints they leave (see `1742_course_ai.sql`): queue,
//! accept, reject, undo. Changes to the folder structure are only recorded here as hints; the
//! caller rebuilds the course afterwards (`Decided::rebuild`), which reads them.

use serde_json::{json, Value};
use sqlx::Row;

use crate::catalog::{sort_name_of, Catalog};
use crate::error::{Error, Result};
use crate::model::SourceId;

/// The categories the AI files a course under.
pub const CATEGORIES: &[&str] = &[
    "Programming",
    "Web Development",
    "Data Science",
    "IT & Software",
    "Design",
    "Photography & Video",
    "Business",
    "Marketing",
    "Finance",
    "Music",
    "Personal Development",
    "Health & Fitness",
    "Language",
    "Science & Maths",
    "Other",
];

/// The category in [`CATEGORIES`] a free-text one means (case-insensitive), else `Other`.
pub fn category_of(s: &str) -> &'static str {
    let l = s.trim().to_lowercase();
    CATEGORIES
        .iter()
        .find(|c| c.to_lowercase() == l)
        .copied()
        .unwrap_or("Other")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Accept,
    Reject,
    Undo,
}

/// What deciding a suggestion did.
#[derive(Debug, Clone, PartialEq)]
pub struct Decided {
    pub id: i64,
    pub kind: String,
    pub status: String,
    /// Folders (on a source) whose courses have to be rebuilt to show the change.
    pub rebuild: Vec<(SourceId, String)>,
    /// Said to the person: what was done, or why part of it was not.
    pub note: String,
}

/// The hints of one source, for reading its folders.
#[derive(Debug, Clone, Default)]
pub struct Hints {
    pub roots: Vec<String>,
    /// (file path, folder of the course it belongs to)
    pub strays: Vec<(String, String)>,
    /// (course folder, [(section title, path of its first lesson)])
    pub sections: Vec<(String, Vec<(String, String)>)>,
}

impl Catalog {
    pub async fn course_hints(&self, source: SourceId) -> Result<Hints> {
        let rows: Vec<(String, String, Value)> =
            sqlx::query_as("SELECT kind, key, value FROM course_hints WHERE source_id = $1")
                .bind(source)
                .fetch_all(self.pool())
                .await?;
        let mut h = Hints::default();
        for (kind, key, value) in rows {
            match kind.as_str() {
                "root" => h.roots.push(key),
                "stray" => {
                    if let Some(c) = value.get("course").and_then(Value::as_str) {
                        h.strays.push((key, c.to_owned()));
                    }
                }
                "sections" => {
                    let list = value
                        .get("sections")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(|s| {
                                    Some((
                                        s.get("title")?.as_str()?.to_owned(),
                                        s.get("start")?.as_str()?.to_owned(),
                                    ))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    h.sections.push((key, list));
                }
                _ => {}
            }
        }
        Ok(h)
    }

    /// Queues a suggestion (pending). Returns its id.
    #[allow(clippy::too_many_arguments)]
    pub async fn add_course_suggestion(
        &self,
        kind: &str,
        course: Option<i64>,
        source: SourceId,
        folder: &str,
        proposal: &Value,
        confidence: f64,
        explanation: &str,
        model: &str,
    ) -> Result<i64> {
        Ok(sqlx::query_scalar(
            "INSERT INTO course_suggestions (kind, course_id, source_id, folder, proposal, confidence, explanation, model)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
        )
        .bind(kind)
        .bind(course)
        .bind(source)
        .bind(folder)
        .bind(proposal)
        .bind(confidence as f32)
        .bind(explanation)
        .bind(model)
        .fetch_one(self.pool())
        .await?)
    }

    pub async fn course_suggestion_counts(&self) -> Result<Value> {
        let rows: Vec<(String, i64)> =
            sqlx::query_as("SELECT status, count(*) FROM course_suggestions GROUP BY status")
                .fetch_all(self.pool())
                .await?;
        let mut m = json!({ "pending": 0, "accepted": 0, "rejected": 0, "undone": 0 });
        for (s, n) in rows {
            m[s] = json!(n);
        }
        Ok(m)
    }

    /// The queue as the Review page shows it: pending first, the least sure last (the sure ones
    /// are a click to accept), then what was decided.
    pub async fn course_suggestions(
        &self,
        status: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Value>> {
        let rows = sqlx::query(
            "SELECT q.id, q.kind, q.course_id, t.name AS course, ci.instructor, ci.category, t.overview,
                    s.name AS source, q.folder, q.proposal, q.confidence, q.explanation, q.model, q.status, q.auto,
                    q.created_at, q.decided_at,
                    (SELECT count(*) FROM titles se JOIN titles e ON e.parent_id = se.id AND e.kind = 'episode'
                     WHERE se.parent_id = q.course_id AND se.kind = 'season' AND se.season_number > 0) AS lessons
             FROM course_suggestions q
             LEFT JOIN titles t ON t.id = q.course_id
             LEFT JOIN course_info ci ON ci.title_id = q.course_id
             JOIN sources s ON s.id = q.source_id
             WHERE ($1::text IS NULL OR q.status = $1)
             ORDER BY (q.status = 'pending') DESC, CASE WHEN q.status = 'pending' THEN q.confidence END DESC NULLS LAST, q.id DESC
             LIMIT $2 OFFSET $3",
        )
        .bind(status)
        .bind(limit)
        .bind(offset)
        .fetch_all(self.pool())
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                json!({
                    "id": r.get::<i64, _>("id"),
                    "kind": r.get::<String, _>("kind"),
                    "status": r.get::<String, _>("status"),
                    "auto": r.get::<bool, _>("auto"),
                    "courseId": r.get::<Option<i64>, _>("course_id").map(|i| i.to_string()),
                    "course": {
                        "title": r.get::<Option<String>, _>("course"),
                        "instructor": r.get::<Option<String>, _>("instructor"),
                        "category": r.get::<Option<String>, _>("category"),
                        "description": r.get::<Option<String>, _>("overview"),
                        "lessons": r.get::<Option<i64>, _>("lessons"),
                    },
                    "source": r.get::<String, _>("source"),
                    "folder": r.get::<String, _>("folder"),
                    "proposal": r.get::<Value, _>("proposal"),
                    "confidence": r.get::<f32, _>("confidence"),
                    "explanation": r.get::<String, _>("explanation"),
                    "model": r.get::<Option<String>, _>("model"),
                    "createdAt": r.get::<chrono::DateTime<chrono::Utc>, _>("created_at"),
                    "decidedAt": r.get::<Option<chrono::DateTime<chrono::Utc>>, _>("decided_at"),
                })
            })
            .collect())
    }

    /// Accepts, rejects or undoes a suggestion. Accepting writes what it says (details at once;
    /// folder changes as hints, for the caller to rebuild); undoing puts back what was there.
    pub async fn decide_course_suggestion(
        &self,
        id: i64,
        decision: Decision,
        actor: Option<i64>,
        auto: bool,
    ) -> Result<Decided> {
        let mut tx = self.pool().begin().await?;
        let row = sqlx::query(
            "SELECT kind, course_id, source_id, folder, proposal, status, before FROM course_suggestions WHERE id = $1 FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::NotFound("suggestion"))?;
        let kind: String = row.get("kind");
        let course: Option<i64> = row.get("course_id");
        let source: SourceId = row.get("source_id");
        let folder: String = row.get("folder");
        let proposal: Value = row.get("proposal");
        let status: String = row.get("status");
        let mut before: Value = row.get("before");
        let mut note = String::new();
        let mut rebuild: Vec<(SourceId, String)> = Vec::new();
        let new_status = match decision {
            Decision::Reject => {
                if status != "pending" {
                    return Err(Error::Conflict("it was decided already"));
                }
                "rejected"
            }
            Decision::Accept => {
                if status != "pending" {
                    return Err(Error::Conflict("it was decided already"));
                }
                match kind.as_str() {
                    "details" => {
                        let course = course.ok_or(Error::NotFound("course"))?;
                        let (b, n) = write_details(&mut tx, course, &proposal).await?;
                        before = b;
                        note = n;
                    }
                    "sections" => {
                        sqlx::query(
                            "INSERT INTO course_hints (source_id, kind, key, value) VALUES ($1, 'sections', $2, $3)
                             ON CONFLICT (source_id, kind, key) DO UPDATE SET value = EXCLUDED.value, created_by = 'ai'",
                        )
                        .bind(source)
                        .bind(&folder)
                        .bind(&proposal)
                        .execute(&mut *tx)
                        .await?;
                        rebuild.push((source, folder.clone()));
                    }
                    "merge" => {
                        let root = proposal
                            .get("root")
                            .and_then(Value::as_str)
                            .unwrap_or(&folder);
                        sqlx::query(
                            "INSERT INTO course_hints (source_id, kind, key) VALUES ($1, 'root', $2)
                             ON CONFLICT (source_id, kind, key) DO NOTHING",
                        )
                        .bind(source)
                        .bind(root)
                        .execute(&mut *tx)
                        .await?;
                        rebuild.push((source, root.to_owned()));
                    }
                    "stray" => {
                        let list = proposal
                            .get("assignments")
                            .and_then(Value::as_array)
                            .cloned()
                            .unwrap_or_default();
                        for a in &list {
                            let (Some(p), Some(c)) = (
                                a.get("path").and_then(Value::as_str),
                                a.get("course").and_then(Value::as_str),
                            ) else {
                                continue;
                            };
                            sqlx::query(
                                "INSERT INTO course_hints (source_id, kind, key, value) VALUES ($1, 'stray', $2, $3)
                                 ON CONFLICT (source_id, kind, key) DO UPDATE SET value = EXCLUDED.value, created_by = 'ai'",
                            )
                            .bind(source)
                            .bind(p)
                            .bind(json!({ "course": c }))
                            .execute(&mut *tx)
                            .await?;
                        }
                        rebuild.push((source, folder.clone()));
                        rebuild.extend(stray_folders(source, &proposal));
                    }
                    _ => return Err(Error::Conflict("unknown kind")),
                }
                "accepted"
            }
            Decision::Undo => {
                if status != "accepted" {
                    return Err(Error::Conflict("only an accepted suggestion can be undone"));
                }
                match kind.as_str() {
                    "details" => {
                        if let Some(course) = course {
                            restore_details(&mut tx, course, &before).await?;
                        }
                    }
                    "sections" => {
                        sqlx::query("DELETE FROM course_hints WHERE source_id = $1 AND kind = 'sections' AND key = $2")
                            .bind(source)
                            .bind(&folder)
                            .execute(&mut *tx)
                            .await?;
                        rebuild.push((source, folder.clone()));
                    }
                    "merge" => {
                        let root = proposal
                            .get("root")
                            .and_then(Value::as_str)
                            .unwrap_or(&folder);
                        sqlx::query("DELETE FROM course_hints WHERE source_id = $1 AND kind = 'root' AND key = $2")
                            .bind(source)
                            .bind(root)
                            .execute(&mut *tx)
                            .await?;
                        rebuild.push((source, root.to_owned()));
                    }
                    "stray" => {
                        let paths: Vec<String> = proposal
                            .get("assignments")
                            .and_then(Value::as_array)
                            .map(|a| {
                                a.iter()
                                    .filter_map(|x| {
                                        x.get("path").and_then(Value::as_str).map(str::to_owned)
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        sqlx::query("DELETE FROM course_hints WHERE source_id = $1 AND kind = 'stray' AND key = ANY($2)")
                            .bind(source)
                            .bind(&paths)
                            .execute(&mut *tx)
                            .await?;
                        rebuild.push((source, folder.clone()));
                        rebuild.extend(stray_folders(source, &proposal));
                    }
                    _ => {}
                }
                "undone"
            }
        };
        sqlx::query(
            "UPDATE course_suggestions SET status = $2, decided_at = now(), decided_by = $3, auto = auto OR $4, before = $5 WHERE id = $1",
        )
        .bind(id)
        .bind(new_status)
        .bind(actor)
        .bind(auto)
        .bind(&before)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Decided {
            id,
            kind,
            status: new_status.to_owned(),
            rebuild,
            note,
        })
    }
}

/// The folders the loose files of a `stray` proposal are in now.
fn stray_folders(source: SourceId, proposal: &Value) -> Vec<(SourceId, String)> {
    let mut out: Vec<(SourceId, String)> = Vec::new();
    for a in proposal
        .get("assignments")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some((dir, _)) = a
            .get("path")
            .and_then(Value::as_str)
            .and_then(|p| p.rsplit_once('/'))
        {
            if !out.iter().any(|(_, d)| d == dir) {
                out.push((source, dir.to_owned()));
            }
        }
    }
    out
}

/// Writes a `details` proposal; returns what was there (for undo) and a note about anything
/// that was left out.
async fn write_details(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    course: i64,
    p: &Value,
) -> Result<(Value, String)> {
    let now: (String, Option<String>, Option<String>, Option<String>, Value) = sqlx::query_as(
        "SELECT t.name, t.overview, ci.instructor, ci.category, ci.detected
         FROM titles t JOIN course_info ci ON ci.title_id = t.id WHERE t.id = $1 FOR UPDATE OF t, ci",
    )
    .bind(course)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(Error::NotFound("course"))?;
    let before = json!({ "title": now.0, "description": now.1, "instructor": now.2, "category": now.3, "by": now.4.get("by") });
    let text = |k: &str| {
        p.get(k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let mut note = String::new();
    if let Some(title) = text("title") {
        // a name another show has is left alone
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM titles o JOIN titles me ON me.id = $1
                            WHERE o.id <> me.id AND o.kind = 'show' AND o.tmdb_id IS NULL
                              AND lower(o.name) = lower($2) AND coalesce(o.year, 0) = coalesce(me.year, 0))",
        )
        .bind(course)
        .bind(&title)
        .fetch_one(&mut **tx)
        .await?;
        if taken {
            note = format!("Another course is already called \"{title}\", so the name stays.");
        } else {
            sqlx::query(
                "UPDATE titles SET name = $2, sort_name = $3, updated_at = now() WHERE id = $1",
            )
            .bind(course)
            .bind(&title)
            .bind(sort_name_of(&title))
            .execute(&mut **tx)
            .await?;
        }
    }
    if let Some(d) = text("description") {
        sqlx::query("UPDATE titles SET overview = $2, updated_at = now() WHERE id = $1")
            .bind(course)
            .bind(d.chars().take(600).collect::<String>())
            .execute(&mut **tx)
            .await?;
    }
    sqlx::query(
        "UPDATE course_info SET instructor = coalesce($2, instructor), category = coalesce($3, category),
             detected = detected || jsonb_build_object('by', 'ai', 'aiAt', now()), updated_at = now()
         WHERE title_id = $1",
    )
    .bind(course)
    .bind(text("instructor"))
    .bind(text("category").map(|c| category_of(&c)))
    .execute(&mut **tx)
    .await?;
    Ok((before, note))
}

async fn restore_details(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    course: i64,
    before: &Value,
) -> Result<()> {
    let s = |k: &str| before.get(k).and_then(Value::as_str).map(str::to_owned);
    if let Some(title) = s("title") {
        // the name is only put back if it is still free
        sqlx::query(
            "UPDATE titles SET name = $2, sort_name = $3, updated_at = now() WHERE id = $1
               AND NOT EXISTS (SELECT 1 FROM titles o WHERE o.id <> $1 AND o.kind = 'show' AND o.tmdb_id IS NULL
                               AND lower(o.name) = lower($2) AND coalesce(o.year, 0) = coalesce(titles.year, 0))",
        )
        .bind(course)
        .bind(&title)
        .bind(sort_name_of(&title))
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query("UPDATE titles SET overview = $2, updated_at = now() WHERE id = $1")
        .bind(course)
        .bind(s("description"))
        .execute(&mut **tx)
        .await?;
    sqlx::query(
        "UPDATE course_info SET instructor = $2, category = $3,
             detected = CASE WHEN $4::text IS NULL THEN detected - 'by' ELSE detected || jsonb_build_object('by', $4::text) END,
             updated_at = now() WHERE title_id = $1",
    )
    .bind(course)
    .bind(s("instructor"))
    .bind(s("category"))
    .bind(s("by"))
    .execute(&mut **tx)
    .await?;
    Ok(())
}
