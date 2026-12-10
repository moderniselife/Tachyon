//! Bulk operations for the ingester: files and titles in batches (one round trip per few
//! hundred rows), so a 400 k file tree ingests in minutes. Everything here is idempotent:
//! rows that already match are read, never written.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use sqlx::FromRow;

use crate::catalog::{sort_name_of, Catalog};
use crate::error::{Error, Result};
use crate::model::*;

#[derive(FromRow)]
struct ExistingFile {
    path: String,
    id: FileId,
    size: i64,
    etag: Option<String>,
    mtime: Option<DateTime<Utc>>,
    release: serde_json::Value,
    state: FileState,
    title_id: Option<TitleId>,
}

/// A movie or show row found by match key.
#[derive(Debug, Clone, FromRow)]
pub struct TopLevelRow {
    pub id: TitleId,
    pub match_key: String,
    pub year: Option<i32>,
    pub library_id: Option<LibraryId>,
}

fn micros(t: DateTime<Utc>) -> i64 {
    t.timestamp_micros()
}

impl Catalog {
    pub async fn libraries(&self) -> Result<Vec<Library>> {
        Ok(
            sqlx::query_as("SELECT id, name, kind, rules, created_at FROM libraries ORDER BY id")
                .fetch_all(self.pool())
                .await?,
        )
    }

    pub async fn source_by_name(&self, name: &str) -> Result<Option<Source>> {
        Ok(sqlx::query_as("SELECT * FROM sources WHERE name = $1")
            .bind(name)
            .fetch_optional(self.pool())
            .await?)
    }

    /// Paths of a source's files that are currently `available` (for reconciling after a full walk).
    pub async fn available_paths(&self, source: SourceId) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT path FROM files WHERE source_id = $1 AND state = 'available'",
        )
        .bind(source)
        .fetch_all(self.pool())
        .await?)
    }

    /// Insert or refresh many files of one source in a single transaction. Paths should be
    /// unique within the batch (the last occurrence wins). Per file:
    ///
    /// - new: inserted;
    /// - size, etag or mtime differ (only compared when known), or the file was missing/dead:
    ///   refreshed, marked available, `probed_at` cleared and its cached index entries deleted;
    /// - only the release or title link differs: updated, the probe stays valid;
    /// - otherwise nothing is written.
    pub async fn upsert_files_batch(
        &self,
        source: SourceId,
        files: &[FileUpsert],
    ) -> Result<Vec<FileUpsertResult>> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        // last occurrence of a path wins
        let mut last: HashMap<&str, usize> = HashMap::with_capacity(files.len());
        for (i, f) in files.iter().enumerate() {
            last.insert(f.path.as_str(), i);
        }
        let items: Vec<&FileUpsert> = files
            .iter()
            .enumerate()
            .filter(|(i, f)| last[f.path.as_str()] == *i)
            .map(|(_, f)| f)
            .collect();
        let paths: Vec<&str> = items.iter().map(|f| f.path.as_str()).collect();

        let mut tx = self.pool().begin().await?;
        let existing: Vec<ExistingFile> = sqlx::query_as(
            "SELECT path, id, size, etag, mtime, release, state, title_id FROM files
             WHERE source_id = $1 AND path = ANY($2)",
        )
        .bind(source)
        .bind(&paths)
        .fetch_all(&mut *tx)
        .await?;
        let existing: HashMap<&str, &ExistingFile> =
            existing.iter().map(|e| (e.path.as_str(), e)).collect();

        let mut results: HashMap<&str, (FileId, FileChange)> = HashMap::with_capacity(items.len());
        let mut new: Vec<&FileUpsert> = Vec::new();
        // update arrays
        let mut u_id: Vec<i64> = Vec::new();
        let mut u_size: Vec<Option<i64>> = Vec::new();
        let mut u_etag: Vec<Option<&str>> = Vec::new();
        let mut u_mtime: Vec<Option<DateTime<Utc>>> = Vec::new();
        let mut u_release: Vec<&serde_json::Value> = Vec::new();
        let mut u_title: Vec<Option<i64>> = Vec::new();
        let mut u_reprobe: Vec<bool> = Vec::new();
        let mut dropped: Vec<i64> = Vec::new();

        for f in &items {
            let Some(e) = existing.get(f.path.as_str()) else {
                new.push(f);
                continue;
            };
            let content = e.state != FileState::Available
                || f.size.is_some_and(|s| s != e.size)
                || f.etag
                    .as_deref()
                    .is_some_and(|t| e.etag.as_deref() != Some(t))
                || f.mtime
                    .is_some_and(|m| e.mtime.map(micros) != Some(micros(m)));
            let link = e.release != f.release || f.title_id.is_some_and(|t| e.title_id != Some(t));
            if !content && !link {
                results.insert(&f.path, (e.id, FileChange::Unchanged));
                continue;
            }
            u_id.push(e.id.0);
            u_size.push(f.size);
            u_etag.push(f.etag.as_deref());
            u_mtime.push(f.mtime);
            u_release.push(&f.release);
            u_title.push(f.title_id.map(|t| t.0));
            u_reprobe.push(content);
            if content {
                dropped.push(e.id.0);
                results.insert(&f.path, (e.id, FileChange::Changed));
            } else {
                results.insert(&f.path, (e.id, FileChange::Relinked));
            }
        }

        if !u_id.is_empty() {
            sqlx::query(
                "UPDATE files f SET
                     size = COALESCE(u.size, f.size), etag = COALESCE(u.etag, f.etag),
                     mtime = COALESCE(u.mtime, f.mtime), release = u.release,
                     title_id = COALESCE(u.title_id, f.title_id),
                     state = CASE WHEN u.reprobe THEN 'available' ELSE f.state END,
                     probed_at = CASE WHEN u.reprobe THEN NULL ELSE f.probed_at END
                 FROM UNNEST($2::bigint[], $3::bigint[], $4::text[], $5::timestamptz[], $6::jsonb[], $7::bigint[], $8::bool[])
                      AS u(id, size, etag, mtime, release, title_id, reprobe)
                 -- a copy replaced for its language stays hidden, whatever a rescan finds
                 WHERE f.source_id = $1 AND f.id = u.id AND NOT f.suppressed",
            )
            .bind(source)
            .bind(&u_id)
            .bind(&u_size)
            .bind(&u_etag)
            .bind(&u_mtime)
            .bind(&u_release)
            .bind(&u_title)
            .bind(&u_reprobe)
            .execute(&mut *tx)
            .await?;
        }
        if !dropped.is_empty() {
            sqlx::query("DELETE FROM index_entries WHERE file_id = ANY($1)")
                .bind(&dropped)
                .execute(&mut *tx)
                .await?;
        }

        if !new.is_empty() {
            let n_path: Vec<&str> = new.iter().map(|f| f.path.as_str()).collect();
            let n_size: Vec<i64> = new.iter().map(|f| f.size.unwrap_or(0)).collect();
            let n_etag: Vec<Option<&str>> = new.iter().map(|f| f.etag.as_deref()).collect();
            let n_mtime: Vec<Option<DateTime<Utc>>> = new.iter().map(|f| f.mtime).collect();
            let n_release: Vec<&serde_json::Value> = new.iter().map(|f| &f.release).collect();
            let n_title: Vec<Option<i64>> = new.iter().map(|f| f.title_id.map(|t| t.0)).collect();
            let inserted: Vec<(String, FileId)> = sqlx::query_as(
                "INSERT INTO files (source_id, path, size, etag, mtime, release, title_id)
                 SELECT $1, * FROM UNNEST($2::text[], $3::bigint[], $4::text[], $5::timestamptz[], $6::jsonb[], $7::bigint[])
                 ON CONFLICT (source_id, path) DO NOTHING
                 RETURNING path, id",
            )
            .bind(source)
            .bind(&n_path)
            .bind(&n_size)
            .bind(&n_etag)
            .bind(&n_mtime)
            .bind(&n_release)
            .bind(&n_title)
            .fetch_all(&mut *tx)
            .await?;
            let inserted: HashMap<String, FileId> = inserted.into_iter().collect();
            let mut raced: Vec<&str> = Vec::new();
            for f in &new {
                match inserted.get(&f.path) {
                    Some(id) => {
                        results.insert(&f.path, (*id, FileChange::Added));
                    }
                    None => raced.push(&f.path),
                }
            }
            if !raced.is_empty() {
                // another writer inserted these between our read and write; they are theirs
                let rows: Vec<(String, FileId)> = sqlx::query_as(
                    "SELECT path, id FROM files WHERE source_id = $1 AND path = ANY($2)",
                )
                .bind(source)
                .bind(&raced)
                .fetch_all(&mut *tx)
                .await?;
                for (p, id) in rows {
                    if let Some(f) = new.iter().find(|f| f.path == p) {
                        results.insert(&f.path, (id, FileChange::Unchanged));
                    }
                }
            }
        }
        tx.commit().await?;

        files
            .iter()
            .map(|f| {
                let (id, change) = results
                    .get(f.path.as_str())
                    .copied()
                    .ok_or(Error::NotFound("file"))?;
                Ok(FileUpsertResult {
                    path: f.path.clone(),
                    id,
                    change,
                })
            })
            .collect()
    }

    /// Mark many files missing (they vanished from their source). Returns how many changed.
    pub async fn mark_files_missing_batch(
        &self,
        source: SourceId,
        paths: &[String],
    ) -> Result<u64> {
        if paths.is_empty() {
            return Ok(0);
        }
        let r = sqlx::query("UPDATE files SET state = 'missing' WHERE source_id = $1 AND path = ANY($2) AND state <> 'missing'")
            .bind(source)
            .bind(paths)
            .execute(self.pool())
            .await?;
        Ok(r.rows_affected())
    }

    /// Movies or shows with any of the given match keys (every year, any external id).
    pub async fn find_top_level_by_match_key(
        &self,
        kind: TitleKind,
        keys: &[String],
    ) -> Result<Vec<TopLevelRow>> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        Ok(sqlx::query_as(
            "SELECT id, match_key, coalesce(match_year, year) AS year, library_id FROM titles
             WHERE kind = $1 AND match_key = ANY($2) ORDER BY id",
        )
        .bind(kind)
        .bind(keys)
        .fetch_all(self.pool())
        .await?)
    }

    /// Find or create movies or shows by `(match_key, year)`; returns ids in input order.
    /// Existing rows (including ones enriched with external ids) are reused and not modified.
    pub async fn resolve_top_level_batch(
        &self,
        kind: TitleKind,
        keys: &[TopLevelKey],
    ) -> Result<Vec<TitleId>> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let mut found = self.lookup_top_level(kind, keys).await?;
        let missing: Vec<&TopLevelKey> = keys
            .iter()
            .filter(|k| !found.contains_key(&(k.match_key.clone(), k.year.unwrap_or(0))))
            .collect();
        if !missing.is_empty() {
            let names: Vec<&str> = missing.iter().map(|k| k.name.as_str()).collect();
            let sorts: Vec<String> = missing.iter().map(|k| sort_name_of(&k.name)).collect();
            let years: Vec<Option<i32>> = missing.iter().map(|k| k.year).collect();
            let libs: Vec<Option<i64>> =
                missing.iter().map(|k| k.library_id.map(|l| l.0)).collect();
            let mks: Vec<&str> = missing.iter().map(|k| k.match_key.as_str()).collect();
            sqlx::query(
                "INSERT INTO titles (kind, name, sort_name, year, library_id, match_key)
                 SELECT $1, * FROM UNNEST($2::text[], $3::text[], $4::int[], $5::bigint[], $6::text[])
                 ON CONFLICT (kind, lower(name), (coalesce(year, 0))) WHERE tmdb_id IS NULL AND kind IN ('movie', 'show')
                 DO NOTHING",
            )
            .bind(kind)
            .bind(&names)
            .bind(&sorts)
            .bind(&years)
            .bind(&libs)
            .bind(&mks)
            .execute(self.pool())
            .await?;
            found = self.lookup_top_level(kind, keys).await?;
        }
        keys.iter()
            .map(|k| {
                found
                    .get(&(k.match_key.clone(), k.year.unwrap_or(0)))
                    .copied()
                    .ok_or(Error::NotFound("title"))
            })
            .collect()
    }

    async fn lookup_top_level(
        &self,
        kind: TitleKind,
        keys: &[TopLevelKey],
    ) -> Result<HashMap<(String, i32), TitleId>> {
        let mks: Vec<&str> = keys.iter().map(|k| k.match_key.as_str()).collect();
        let names: Vec<String> = keys.iter().map(|k| k.name.to_lowercase()).collect();
        let years: Vec<i32> = keys.iter().map(|k| k.year.unwrap_or(0)).collect();
        // match on the normalised key; fall back to lower(name) for titles created elsewhere
        // (their match_key defaults to lower(name)). Two index lookups, not an OR.
        let rows: Vec<(String, i32, TitleId)> = sqlx::query_as(
            "SELECT DISTINCT ON (mk, y) mk, y, id FROM (
                 SELECT k.mk, k.y, t.id
                 FROM UNNEST($2::text[], $3::text[], $4::int[]) AS k(mk, nm, y)
                 JOIN titles t ON t.kind = $1 AND t.match_key = k.mk AND coalesce(t.match_year, t.year, 0) = k.y
                 UNION ALL
                 SELECT k.mk, k.y, t.id
                 FROM UNNEST($2::text[], $3::text[], $4::int[]) AS k(mk, nm, y)
                 JOIN titles t ON t.kind = $1 AND t.match_key = k.nm AND coalesce(t.match_year, t.year, 0) = k.y
             ) m ORDER BY mk, y, id",
        )
        .bind(kind)
        .bind(&mks)
        .bind(&names)
        .bind(&years)
        .fetch_all(self.pool())
        .await?;
        Ok(rows.into_iter().map(|(m, y, id)| ((m, y), id)).collect())
    }

    /// Set the library of titles (and their seasons and episodes) that have none yet.
    /// Returns how many rows changed.
    pub async fn assign_library(&self, titles: &[TitleId], library: LibraryId) -> Result<u64> {
        if titles.is_empty() {
            return Ok(0);
        }
        let ids: Vec<i64> = titles.iter().map(|t| t.0).collect();
        let r = sqlx::query(
            "UPDATE titles SET library_id = $2
             WHERE library_id IS NULL
               AND (id = ANY($1) OR parent_id = ANY($1)
                    OR parent_id IN (SELECT id FROM titles WHERE parent_id = ANY($1)))",
        )
        .bind(&ids)
        .bind(library)
        .execute(self.pool())
        .await?;
        Ok(r.rows_affected())
    }

    /// Find or create seasons; ids in input order. Season 0 is named "Specials".
    pub async fn upsert_seasons_batch(&self, seasons: &[SeasonKey]) -> Result<Vec<TitleId>> {
        if seasons.is_empty() {
            return Ok(Vec::new());
        }
        let uniq: Vec<(i64, i32)> = dedupe(seasons.iter().map(|s| (s.show.0, s.number)));
        let mut found = self
            .lookup_children("season", "season_number", &uniq)
            .await?;
        let missing: Vec<(i64, i32)> = uniq
            .iter()
            .filter(|k| !found.contains_key(k))
            .copied()
            .collect();
        if !missing.is_empty() {
            let (shows, nums): (Vec<i64>, Vec<i32>) = missing.iter().copied().unzip();
            sqlx::query(
                "INSERT INTO titles (kind, parent_id, library_id, name, sort_name, season_number)
                 SELECT 'season', p.id, p.library_id,
                        CASE WHEN k.n = 0 THEN 'Specials' ELSE 'Season ' || k.n END,
                        lpad(k.n::text, 4, '0'), k.n
                 FROM UNNEST($1::bigint[], $2::int[]) AS k(show, n)
                 JOIN titles p ON p.id = k.show AND p.kind = 'show'
                 ON CONFLICT (parent_id, season_number) WHERE kind = 'season' DO NOTHING",
            )
            .bind(&shows)
            .bind(&nums)
            .execute(self.pool())
            .await?;
            found = self
                .lookup_children("season", "season_number", &uniq)
                .await?;
        }
        seasons
            .iter()
            .map(|s| {
                found
                    .get(&(s.show.0, s.number))
                    .copied()
                    .ok_or(Error::NotFound("show"))
            })
            .collect()
    }

    /// Find or create episodes; ids in input order. Existing episodes are not modified.
    pub async fn upsert_episodes_batch(&self, episodes: &[EpisodeKey]) -> Result<Vec<TitleId>> {
        if episodes.is_empty() {
            return Ok(Vec::new());
        }
        let mut first: HashMap<(i64, i32), &EpisodeKey> = HashMap::new();
        for e in episodes {
            first.entry((e.season.0, e.number)).or_insert(e);
        }
        let uniq: Vec<(i64, i32)> = first.keys().copied().collect();
        let mut found = self
            .lookup_children("episode", "episode_number", &uniq)
            .await?;
        let missing: Vec<&EpisodeKey> = uniq
            .iter()
            .filter(|k| !found.contains_key(k))
            .map(|k| first[k])
            .collect();
        if !missing.is_empty() {
            let seasons: Vec<i64> = missing.iter().map(|e| e.season.0).collect();
            let nums: Vec<i32> = missing.iter().map(|e| e.number).collect();
            let abs: Vec<Option<i32>> = missing.iter().map(|e| e.absolute_number).collect();
            let names: Vec<Option<&str>> = missing.iter().map(|e| e.name.as_deref()).collect();
            let airs: Vec<Option<chrono::NaiveDate>> = missing.iter().map(|e| e.air_date).collect();
            sqlx::query(
                "INSERT INTO titles (kind, parent_id, library_id, name, sort_name, episode_number, absolute_number, air_date)
                 SELECT 'episode', p.id, p.library_id, COALESCE(k.name, 'Episode ' || k.n),
                        lpad(k.n::text, 6, '0'), k.n, k.abs, k.air
                 FROM UNNEST($1::bigint[], $2::int[], $3::int[], $4::text[], $5::date[]) AS k(season, n, abs, name, air)
                 JOIN titles p ON p.id = k.season AND p.kind = 'season'
                 ON CONFLICT (parent_id, episode_number) WHERE kind = 'episode' DO NOTHING",
            )
            .bind(&seasons)
            .bind(&nums)
            .bind(&abs)
            .bind(&names)
            .bind(&airs)
            .execute(self.pool())
            .await?;
            found = self
                .lookup_children("episode", "episode_number", &uniq)
                .await?;
        }
        episodes
            .iter()
            .map(|e| {
                found
                    .get(&(e.season.0, e.number))
                    .copied()
                    .ok_or(Error::NotFound("season"))
            })
            .collect()
    }

    async fn lookup_children(
        &self,
        kind: &str,
        number_col: &str,
        keys: &[(i64, i32)],
    ) -> Result<HashMap<(i64, i32), TitleId>> {
        let (parents, nums): (Vec<i64>, Vec<i32>) = keys.iter().copied().unzip();
        let sql = format!(
            "SELECT t.parent_id, t.{number_col}, t.id
             FROM UNNEST($1::bigint[], $2::int[]) AS k(p, n)
             JOIN titles t ON t.parent_id = k.p AND t.kind = '{kind}' AND t.{number_col} = k.n"
        );
        let rows: Vec<(i64, i32, TitleId)> = sqlx::query_as(&sql)
            .bind(&parents)
            .bind(&nums)
            .fetch_all(self.pool())
            .await?;
        Ok(rows.into_iter().map(|(p, n, id)| ((p, n), id)).collect())
    }
}

fn dedupe<T: std::hash::Hash + Eq + Copy>(it: impl Iterator<Item = T>) -> Vec<T> {
    let mut seen = HashSet::new();
    it.filter(|x| seen.insert(*x)).collect()
}
