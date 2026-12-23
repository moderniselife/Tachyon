//! Writing a course into the catalog: a show with a season per section and an episode per
//! lesson (see migration `1740_courses.sql`), the downloads that go with them, and the clean-up
//! of what an older scan made of the same files (movies and shows named after lessons).
//!
//! Lessons are told apart by their file, not by their position, so a rescan that finds a new
//! section in the middle, or renumbers things, leaves each lesson's title (and with it everyone's
//! progress) where it was and only changes the numbers.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};

use crate::catalog::{sort_name_of, Catalog};
use crate::error::{Error, Result};
use crate::model::{LibraryId, SourceId, TitleId};

#[derive(Debug, Clone)]
pub struct ResourceSpec {
    /// Full path of the file on its source.
    pub path: String,
    pub name: String,
    /// `pdf`, `archive`, `code`, `document`, `image`, `subtitle` or `other`.
    pub kind: String,
    pub size: i64,
}

#[derive(Debug, Clone)]
pub struct LessonSpec {
    /// Full path of the lesson's video file.
    pub path: String,
    pub title: String,
    pub resources: Vec<ResourceSpec>,
}

#[derive(Debug, Clone)]
pub struct SectionSpec {
    /// Who the section is across rescans: its folder under the course folder.
    pub key: String,
    pub title: String,
    pub lessons: Vec<LessonSpec>,
    pub resources: Vec<ResourceSpec>,
}

#[derive(Debug, Clone)]
pub struct CourseSpec {
    pub source: SourceId,
    pub library: LibraryId,
    /// The course's folder on the source (no leading or trailing slash).
    pub folder: String,
    pub title: String,
    /// A picture in the folder to use as the cover.
    pub cover: Option<String>,
    pub sections: Vec<SectionSpec>,
    /// Downloads for the whole course.
    pub resources: Vec<ResourceSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CourseApplied {
    pub course: TitleId,
    pub lessons: usize,
    /// Movies, shows and episodes an older scan made of these files that are now empty and gone.
    pub removed_titles: u64,
}

/// What the course's show starts with: it is never sent to TMDB and never listed for review.
fn course_metadata() -> Value {
    json!({
        "course": true,
        "enrichedAt": chrono::Utc::now().to_rfc3339(),
        "tmdbMatched": false,
        "matchSource": "course",
        "matchReviewed": true,
    })
}

/// `folder` as the start of a LIKE pattern (`%`, `_` and `\` in it taken literally).
fn like_under(folder: &str) -> String {
    let mut p = String::with_capacity(folder.len() + 2);
    for c in folder.chars() {
        if matches!(c, '%' | '_' | '\\') {
            p.push('\\');
        }
        p.push(c);
    }
    if !folder.is_empty() {
        p.push('/');
    }
    p.push('%');
    p
}

impl Catalog {
    /// Every source.
    pub async fn all_sources(&self) -> Result<Vec<crate::model::Source>> {
        Ok(sqlx::query_as("SELECT * FROM sources ORDER BY id")
            .fetch_all(self.pool())
            .await?)
    }

    /// The available files (path, size) under `folder` of a source that were read as course
    /// files (`release.course`), for rebuilding the courses in it.
    pub async fn course_files_under(
        &self,
        source: SourceId,
        folder: &str,
    ) -> Result<Vec<(String, i64)>> {
        Ok(sqlx::query_as(
            "SELECT path, size FROM files WHERE source_id = $1 AND state = 'available' AND NOT suppressed
               AND release ? 'course' AND path LIKE $2 ESCAPE '\\' ORDER BY path",
        )
        .bind(source)
        .bind(like_under(folder))
        .fetch_all(self.pool())
        .await?)
    }

    /// The available course files (path, size) with exactly these paths.
    pub async fn course_files_at(
        &self,
        source: SourceId,
        paths: &[String],
    ) -> Result<Vec<(String, i64)>> {
        Ok(sqlx::query_as(
            "SELECT path, size FROM files WHERE source_id = $1 AND state = 'available' AND NOT suppressed
               AND release ? 'course' AND path = ANY($2) ORDER BY path",
        )
        .bind(source)
        .bind(paths)
        .fetch_all(self.pool())
        .await?)
    }

    /// The available files under `folder` that are not part of a course yet: no title, or one
    /// that is not a lesson of a course. With their size, for turning an existing library's
    /// movies and shows into courses.
    pub async fn files_outside_courses(
        &self,
        source: SourceId,
        folder: &str,
    ) -> Result<Vec<(i64, String, i64)>> {
        Ok(sqlx::query_as(
            "SELECT f.id, f.path, f.size FROM files f
             LEFT JOIN titles e ON e.id = f.title_id
             LEFT JOIN titles se ON se.id = e.parent_id
             WHERE f.source_id = $1 AND f.state = 'available' AND NOT f.suppressed AND f.path ILIKE $2 ESCAPE '\\'
               AND NOT (f.release ? 'media')
               AND (NOT (f.release ? 'course') OR NOT EXISTS (SELECT 1 FROM course_info ci WHERE ci.title_id = se.parent_id))
             ORDER BY f.path",
        )
        .bind(source)
        .bind(like_under(folder))
        .fetch_all(self.pool())
        .await?)
    }

    /// Marks files as course files (so `course_files_under` finds them).
    pub async fn mark_course_files(&self, ids: &[i64]) -> Result<()> {
        sqlx::query("UPDATE files SET release = release || '{\"course\": true}'::jsonb WHERE id = ANY($1) AND NOT (release ? 'course')")
            .bind(ids)
            .execute(self.pool())
            .await?;
        Ok(())
    }

    /// Makes the catalog say what `spec` says: creates or updates the course, its sections and
    /// lessons, attaches the files, replaces the course's downloads and removes the titles an
    /// earlier scan made of the same files that have nothing left. One transaction.
    pub async fn apply_course(&self, spec: &CourseSpec) -> Result<CourseApplied> {
        let mut tx = self.pool().begin().await?;

        // the files of the lessons, and the title each is attached to now
        let lesson_paths: Vec<&str> = spec
            .sections
            .iter()
            .flat_map(|s| s.lessons.iter().map(|l| l.path.as_str()))
            .collect();
        let rows: Vec<(i64, String, Option<i64>)> = sqlx::query_as(
            "SELECT id, path, title_id FROM files WHERE source_id = $1 AND path = ANY($2)",
        )
        .bind(spec.source)
        .bind(&lesson_paths)
        .fetch_all(&mut *tx)
        .await?;
        let files: HashMap<&str, (i64, Option<i64>)> = rows
            .iter()
            .map(|(id, p, t)| (p.as_str(), (*id, *t)))
            .collect();

        // the course: by folder, else the course its files already belong to, else a new one
        let by_folder: Option<i64> = sqlx::query_scalar(
            "SELECT title_id FROM course_info WHERE source_id = $1 AND folder = $2",
        )
        .bind(spec.source)
        .bind(&spec.folder)
        .fetch_optional(&mut *tx)
        .await?;
        let existing = match by_folder {
            Some(id) => Some(id),
            None => {
                let current: Vec<i64> = rows.iter().filter_map(|r| r.2).collect();
                // every file this course is made of: a course whose folder still holds anything
                // else is another course that merely lent some lessons, not this one moved
                let mut mine: Vec<String> = lesson_paths.iter().map(|p| (*p).to_owned()).collect();
                let res = |r: &ResourceSpec| r.path.clone();
                mine.extend(spec.resources.iter().map(res));
                for s in &spec.sections {
                    mine.extend(s.resources.iter().map(res));
                    for l in &s.lessons {
                        mine.extend(l.resources.iter().map(res));
                    }
                }
                sqlx::query_scalar(
                    "SELECT sh.id FROM titles e JOIN titles se ON se.id = e.parent_id JOIN titles sh ON sh.id = se.parent_id
                     JOIN course_info ci ON ci.title_id = sh.id
                     WHERE e.id = ANY($1) AND e.kind = 'episode'
                       AND NOT EXISTS (SELECT 1 FROM files f2 WHERE f2.source_id = ci.source_id AND f2.state = 'available'
                                       AND f2.release ? 'course' AND f2.path LIKE ci.folder || '/%' AND NOT (f2.path = ANY($2)))
                     GROUP BY sh.id ORDER BY count(*) DESC, sh.id LIMIT 1",
                )
                .bind(&current)
                .bind(&mine)
                .fetch_optional(&mut *tx)
                .await?
            }
        };
        let course = match existing {
            Some(id) => {
                // a title chosen by the AI or by hand stays, and so does a name another show has
                // taken since; the folder's name only names a course the first time
                let rename: bool = sqlx::query_scalar(
                    "SELECT NOT EXISTS (SELECT 1 FROM course_info c WHERE c.title_id = $1 AND c.detected->>'by' IN ('ai', 'manual'))
                        AND NOT EXISTS (SELECT 1 FROM titles o JOIN titles me ON me.id = $1
                                        WHERE o.id <> me.id AND o.kind = 'show' AND o.tmdb_id IS NULL
                                          AND lower(o.name) = lower($2) AND coalesce(o.year, 0) = coalesce(me.year, 0))",
                )
                .bind(id)
                .bind(&spec.title)
                .fetch_one(&mut *tx)
                .await?;
                sqlx::query(
                    "UPDATE titles SET library_id = $2,
                         name = CASE WHEN $5 THEN $3 ELSE name END,
                         sort_name = CASE WHEN $5 THEN $4 ELSE sort_name END,
                         updated_at = now()
                     WHERE id = $1",
                )
                .bind(id)
                .bind(spec.library)
                .bind(&spec.title)
                .bind(sort_name_of(&spec.title))
                .bind(rename)
                .execute(&mut *tx)
                .await?;
                sqlx::query(
                    "UPDATE course_info SET source_id = $2, folder = $3, updated_at = now(),
                         detected = detected || jsonb_build_object('cover', $4::text, 'scannedAt', now())
                     WHERE title_id = $1",
                )
                .bind(id)
                .bind(spec.source)
                .bind(&spec.folder)
                .bind(&spec.cover)
                .execute(&mut *tx)
                .await?;
                id
            }
            None => {
                let parent = spec.folder.rsplit('/').nth(1).unwrap_or("").to_owned();
                let mut id = None;
                for attempt in 0..20 {
                    // another title may already have the name (a second "Python Bootcamp"):
                    // the folder above tells them apart, then a number
                    let name = match attempt {
                        0 => spec.title.clone(),
                        1 if !parent.is_empty() => format!("{} ({parent})", spec.title),
                        n => format!("{} ({})", spec.title, n + 1),
                    };
                    id = sqlx::query_scalar(
                        "INSERT INTO titles (kind, library_id, name, sort_name, metadata) VALUES ('show', $1, $2, $3, $4)
                         ON CONFLICT DO NOTHING RETURNING id",
                    )
                    .bind(spec.library)
                    .bind(&name)
                    .bind(sort_name_of(&name))
                    .bind(course_metadata())
                    .fetch_optional(&mut *tx)
                    .await?;
                    if id.is_some() {
                        break;
                    }
                }
                let id: i64 = id.ok_or(Error::NotFound("a free name for the course"))?;
                sqlx::query(
                    "INSERT INTO course_info (title_id, source_id, folder, detected)
                     VALUES ($1, $2, $3, jsonb_build_object('by', 'scan', 'cover', $4::text, 'scannedAt', now()))",
                )
                .bind(id)
                .bind(spec.source)
                .bind(&spec.folder)
                .bind(&spec.cover)
                .execute(&mut *tx)
                .await?;
                id
            }
        };

        // sections and lessons: everything of the course gets numbers out of the way first
        let seasons: Vec<(i64, Option<String>)> = sqlx::query_as(
            "SELECT id, metadata->>'folder' FROM titles WHERE parent_id = $1 AND kind = 'season'",
        )
        .bind(course)
        .fetch_all(&mut *tx)
        .await?;
        let season_ids: Vec<i64> = seasons.iter().map(|s| s.0).collect();
        sqlx::query("UPDATE titles SET season_number = -id WHERE id = ANY($1)")
            .bind(&season_ids)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE titles SET episode_number = -id WHERE kind = 'episode' AND parent_id = ANY($1)",
        )
        .bind(&season_ids)
        .execute(&mut *tx)
        .await?;
        let owned: HashSet<i64> = sqlx::query_scalar::<_, i64>(
            "SELECT id FROM titles WHERE kind = 'episode' AND parent_id = ANY($1)",
        )
        .bind(&season_ids)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .collect();
        let mut by_key: HashMap<String, i64> = seasons
            .iter()
            .filter_map(|(id, k)| k.clone().map(|k| (k, *id)))
            .collect();

        let mut previous_owners: Vec<i64> = Vec::new();
        let mut attach: Vec<(i64, i64)> = Vec::new(); // (file, episode)
        let mut section_ids: Vec<i64> = Vec::new();
        let mut lesson_ids: Vec<Vec<Option<i64>>> = Vec::new();
        let mut lessons = 0usize;
        for (si, s) in spec.sections.iter().enumerate() {
            let number = si as i32 + 1;
            let meta = json!({ "folder": s.key });
            let season = match by_key.remove(&s.key) {
                Some(id) => {
                    sqlx::query(
                        "UPDATE titles SET season_number = $2, name = $3, sort_name = $4, library_id = $5,
                             metadata = metadata || $6, updated_at = now() WHERE id = $1",
                    )
                    .bind(id)
                    .bind(number)
                    .bind(&s.title)
                    .bind(sort_name_of(&s.title))
                    .bind(spec.library)
                    .bind(&meta)
                    .execute(&mut *tx)
                    .await?;
                    id
                }
                None => {
                    sqlx::query_scalar(
                        "INSERT INTO titles (kind, parent_id, library_id, name, sort_name, season_number, metadata)
                         VALUES ('season', $1, $2, $3, $4, $5, $6) RETURNING id",
                    )
                    .bind(course)
                    .bind(spec.library)
                    .bind(&s.title)
                    .bind(sort_name_of(&s.title))
                    .bind(number)
                    .bind(&meta)
                    .fetch_one(&mut *tx)
                    .await?
                }
            };
            section_ids.push(season);
            let mut ids = Vec::new();
            for (li, l) in s.lessons.iter().enumerate() {
                let Some(&(file, current)) = files.get(l.path.as_str()) else {
                    ids.push(None);
                    continue;
                };
                let n = li as i32 + 1;
                let ep = match current.filter(|t| owned.contains(t)) {
                    Some(ep) => {
                        sqlx::query(
                            "UPDATE titles SET parent_id = $2, episode_number = $3, name = $4, sort_name = $5,
                                 library_id = $6, updated_at = now() WHERE id = $1",
                        )
                        .bind(ep)
                        .bind(season)
                        .bind(n)
                        .bind(&l.title)
                        .bind(sort_name_of(&l.title))
                        .bind(spec.library)
                        .execute(&mut *tx)
                        .await?;
                        ep
                    }
                    None => {
                        if let Some(old) = current {
                            previous_owners.push(old);
                        }
                        sqlx::query_scalar(
                            "INSERT INTO titles (kind, parent_id, library_id, name, sort_name, episode_number)
                             VALUES ('episode', $1, $2, $3, $4, $5) RETURNING id",
                        )
                        .bind(season)
                        .bind(spec.library)
                        .bind(&l.title)
                        .bind(sort_name_of(&l.title))
                        .bind(n)
                        .fetch_one(&mut *tx)
                        .await?
                    }
                };
                if current != Some(ep) {
                    attach.push((file, ep));
                }
                ids.push(Some(ep));
                lessons += 1;
            }
            lesson_ids.push(ids);
        }
        // files go onto their lessons last, so the playable flags see the finished structure
        for (file, ep) in &attach {
            sqlx::query("UPDATE files SET title_id = $2 WHERE id = $1")
                .bind(file)
                .bind(ep)
                .execute(&mut *tx)
                .await?;
        }

        // downloads: the course's current set replaces the old one
        let mut keep: Vec<String> = Vec::new();
        let mut put = |r: &ResourceSpec, section: Option<i64>, lesson: Option<i64>| {
            keep.push(r.path.clone());
            (r.clone(), section, lesson)
        };
        let mut all: Vec<(ResourceSpec, Option<i64>, Option<i64>)> = Vec::new();
        for r in &spec.resources {
            all.push(put(r, None, None));
        }
        for (si, s) in spec.sections.iter().enumerate() {
            for r in &s.resources {
                all.push(put(r, Some(section_ids[si]), None));
            }
            for (li, l) in s.lessons.iter().enumerate() {
                if let Some(Some(ep)) = lesson_ids[si].get(li) {
                    for r in &l.resources {
                        all.push(put(r, None, Some(*ep)));
                    }
                }
            }
        }
        sqlx::query("DELETE FROM course_resources WHERE course_id = $1 AND NOT (path = ANY($2))")
            .bind(course)
            .bind(&keep)
            .execute(&mut *tx)
            .await?;
        for (r, section, lesson) in &all {
            sqlx::query(
                "INSERT INTO course_resources (course_id, section_id, lesson_id, name, kind, source_id, path, size)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                 ON CONFLICT (course_id, source_id, path) DO UPDATE SET
                     section_id = EXCLUDED.section_id, lesson_id = EXCLUDED.lesson_id,
                     name = EXCLUDED.name, kind = EXCLUDED.kind, size = EXCLUDED.size",
            )
            .bind(course)
            .bind(section)
            .bind(lesson)
            .bind(&r.name)
            .bind(&r.kind)
            .bind(spec.source)
            .bind(&r.path)
            .bind(r.size)
            .execute(&mut *tx)
            .await?;
        }

        // what an older scan made of these files and has nothing left
        let removed = remove_emptied(&mut tx, &previous_owners, course).await?;

        // every flag under the course, whatever moved
        sqlx::query(
            "SELECT tachyon_refresh_playable(ARRAY(
                 SELECT e.id FROM titles s JOIN titles e ON e.parent_id = s.id
                 WHERE s.parent_id = $1 AND e.kind = 'episode'))",
        )
        .bind(course)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(CourseApplied {
            course: TitleId(course),
            lessons,
            removed_titles: removed,
        })
    }
}

/// Deletes the movies and episodes in `owners` that have no file left, then the seasons and
/// shows that held only them (never `keep`).
async fn remove_emptied(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    owners: &[i64],
    keep: i64,
) -> Result<u64> {
    if owners.is_empty() {
        return Ok(0);
    }
    let parents: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT parent_id FROM titles WHERE id = ANY($1) AND parent_id IS NOT NULL",
    )
    .bind(owners)
    .fetch_all(&mut **tx)
    .await?;
    let grand: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT parent_id FROM titles WHERE id = ANY($1) AND parent_id IS NOT NULL",
    )
    .bind(&parents)
    .fetch_all(&mut **tx)
    .await?;
    let mut n = sqlx::query(
        "DELETE FROM titles t WHERE t.id = ANY($1) AND t.kind IN ('movie', 'episode')
           AND NOT EXISTS (SELECT 1 FROM files f WHERE f.title_id = t.id)",
    )
    .bind(owners)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    n += sqlx::query(
        "DELETE FROM titles t WHERE t.id = ANY($1) AND t.kind = 'season' AND t.id <> $2
           AND NOT EXISTS (SELECT 1 FROM titles c WHERE c.parent_id = t.id)",
    )
    .bind(&parents)
    .bind(keep)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    n += sqlx::query(
        "DELETE FROM titles t WHERE t.id = ANY($1) AND t.kind = 'show' AND t.id <> $2
           AND NOT EXISTS (SELECT 1 FROM titles c WHERE c.parent_id = t.id)
           AND NOT EXISTS (SELECT 1 FROM course_info ci WHERE ci.title_id = t.id)",
    )
    .bind(&grand)
    .bind(keep)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    Ok(n)
}
