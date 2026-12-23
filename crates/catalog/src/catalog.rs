use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgPool, QueryBuilder};

use crate::error::{Error, Result};
use crate::model::*;

const TITLE_COLS: &str = "id, kind, parent_id, library_id, tmdb_id, tvdb_id, imdb_id, name, \
    sort_name, year, season_number, episode_number, absolute_number, air_date, overview, \
    metadata, added_at, updated_at";

/// Handle to the catalog database. Cheap to clone.
#[derive(Clone)]
pub struct Catalog {
    pool: PgPool,
    event_lease: Duration,
}

impl Catalog {
    /// Connect to Postgres. Does not migrate; call [`Catalog::migrate`].
    pub async fn connect(url: &str) -> Result<Self> {
        // Room for the app's requests while the background workers (intro detection, previews,
        // posters, metadata, Live TV checks) hold connections for their longer queries.
        let pool = PgPoolOptions::new()
            .max_connections(40)
            .connect(url)
            .await?;
        Ok(Self::from_pool(pool))
    }

    pub fn from_pool(pool: PgPool) -> Self {
        Self {
            pool,
            event_lease: Duration::from_secs(300),
        }
    }

    /// How long a claimed event stays invisible to other workers before it is handed out again.
    pub fn with_event_lease(mut self, lease: Duration) -> Self {
        self.event_lease = lease;
        self
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Apply pending migrations (idempotent).
    /// Applies pending migrations. Migrations the database has but this build doesn't know (a
    /// newer build ran here before) are tolerated, so rolling back to an older binary works.
    pub async fn migrate(&self) -> Result<()> {
        let mut m = sqlx::migrate!("./migrations");
        m.set_ignore_missing(true);
        m.run(&self.pool).await?;
        Ok(())
    }

    // ---- sources, libraries, users ------------------------------------------------------

    /// Create a source or update its kind/config. Returns its id.
    pub async fn upsert_source(
        &self,
        name: &str,
        kind: SourceKind,
        config: &Value,
    ) -> Result<SourceId> {
        let id = sqlx::query_scalar(
            "INSERT INTO sources (name, kind, config) VALUES ($1, $2, $3)
             ON CONFLICT (name) DO UPDATE SET kind = EXCLUDED.kind, config = EXCLUDED.config, updated_at = now()
             RETURNING id",
        )
        .bind(name)
        .bind(kind)
        .bind(config)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    pub async fn source(&self, id: SourceId) -> Result<Option<Source>> {
        Ok(sqlx::query_as("SELECT * FROM sources WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    pub async fn update_source_health(
        &self,
        id: SourceId,
        health: SourceHealth,
        p50_ms: Option<i32>,
        p95_ms: Option<i32>,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE sources SET health = $2, latency_p50_ms = $3, latency_p95_ms = $4, updated_at = now() WHERE id = $1",
        )
        .bind(id)
        .bind(health)
        .bind(p50_ms)
        .bind(p95_ms)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn upsert_library(
        &self,
        name: &str,
        kind: LibraryKind,
        rules: &Value,
    ) -> Result<LibraryId> {
        let id = sqlx::query_scalar(
            "INSERT INTO libraries (name, kind, rules) VALUES ($1, $2, $3)
             ON CONFLICT (name) DO UPDATE SET kind = EXCLUDED.kind, rules = EXCLUDED.rules
             RETURNING id",
        )
        .bind(name)
        .bind(kind)
        .bind(rules)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    pub async fn create_user(
        &self,
        name: &str,
        password_hash: &str,
        permissions: &Value,
    ) -> Result<UserId> {
        let id = sqlx::query_scalar(
            "INSERT INTO users (name, password_hash, permissions) VALUES ($1, $2, $3) RETURNING id",
        )
        .bind(name)
        .bind(password_hash)
        .bind(permissions)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    /// Create a profile for a user, or return the existing one with that name.
    pub async fn upsert_profile(&self, user: UserId, name: &str) -> Result<ProfileId> {
        let id = sqlx::query_scalar(
            "INSERT INTO profiles (user_id, name) VALUES ($1, $2)
             ON CONFLICT (user_id, name) DO UPDATE SET name = EXCLUDED.name
             RETURNING id",
        )
        .bind(user)
        .bind(name)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    // ---- files --------------------------------------------------------------------------

    /// Insert or refresh a file, idempotent on `(source, path)`. A re-scan that finds nothing
    /// changed writes nothing. If size, etag or mtime changed (or the file was missing/dead),
    /// the row is refreshed, marked available and its probe is invalidated.
    pub async fn upsert_file(
        &self,
        source: SourceId,
        path: &str,
        size: i64,
        etag: Option<&str>,
        mtime: Option<DateTime<Utc>>,
        release: &Value,
    ) -> Result<FileId> {
        let id = sqlx::query_scalar(
            "WITH up AS (
                 INSERT INTO files AS f (source_id, path, size, etag, mtime, release)
                 VALUES ($1, $2, $3, $4, $5, $6)
                 ON CONFLICT (source_id, path) DO UPDATE SET
                     size = EXCLUDED.size, etag = EXCLUDED.etag, mtime = EXCLUDED.mtime,
                     release = EXCLUDED.release, state = 'available', probed_at = NULL, broken_at = NULL
                 WHERE NOT f.suppressed
                   -- a copy retired as broken stays so for three days unless the file changed
                   AND NOT (f.broken_at IS NOT NULL AND f.broken_at > now() - interval '3 days'
                            AND f.size IS NOT DISTINCT FROM EXCLUDED.size AND f.etag IS NOT DISTINCT FROM EXCLUDED.etag)
                   AND (f.state <> 'available'
                    OR f.size IS DISTINCT FROM EXCLUDED.size
                    OR f.etag IS DISTINCT FROM EXCLUDED.etag
                    OR f.mtime IS DISTINCT FROM EXCLUDED.mtime
                    OR f.release IS DISTINCT FROM EXCLUDED.release)
                 RETURNING f.id
             )
             SELECT id FROM up
             UNION ALL
             SELECT id FROM files WHERE source_id = $1 AND path = $2
             LIMIT 1",
        )
        .bind(source)
        .bind(path)
        .bind(size)
        .bind(etag)
        .bind(mtime)
        .bind(release)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    pub async fn file(&self, id: FileId) -> Result<Option<CatalogFile>> {
        Ok(sqlx::query_as("SELECT id, source_id, title_id, path, size, etag, mtime, release, state, probed_at, duration_ms, container, added_at FROM files WHERE id = $1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?)
    }

    /// Mark a file missing (it vanished from its source). Returns whether a row changed.
    pub async fn mark_file_missing(&self, source: SourceId, path: &str) -> Result<bool> {
        let r = sqlx::query("UPDATE files SET state = 'missing' WHERE source_id = $1 AND path = $2 AND state <> 'missing'")
            .bind(source)
            .bind(path)
            .execute(&self.pool)
            .await?;
        Ok(r.rows_affected() > 0)
    }

    /// Mark a file dead (permanently unreadable, e.g. a failed probe). Returns whether a row changed.
    pub async fn mark_file_dead(&self, file: FileId) -> Result<bool> {
        let r = sqlx::query("UPDATE files SET state = 'dead' WHERE id = $1 AND state <> 'dead'")
            .bind(file)
            .execute(&self.pool)
            .await?;
        Ok(r.rows_affected() > 0)
    }

    /// Delete a file together with its streams and index entries (they have no FK).
    pub async fn delete_file(&self, file: FileId) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM streams WHERE file_id = $1")
            .bind(file)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM index_entries WHERE file_id = $1")
            .bind(file)
            .execute(&mut *tx)
            .await?;
        // A copy-to-local shadow involving this file (either side) is moot once it is gone.
        sqlx::query("DELETE FROM file_shadows WHERE file_id = $1 OR shadowed_by = $1")
            .bind(file)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM local_copies WHERE dest_file_id = $1")
            .bind(file)
            .execute(&mut *tx)
            .await?;
        let r = sqlx::query("DELETE FROM files WHERE id = $1")
            .bind(file)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(r.rows_affected() > 0)
    }

    /// Store the result of probing a file; replaces its streams. Errors with `NotFound` for an unknown file.
    /// Replaces a file's chapters: `(start_ms, end_ms, title)` in order.
    pub async fn record_chapters(
        &self,
        file: FileId,
        chapters: &[(i64, i64, Option<String>)],
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM file_chapters WHERE file_id = $1")
            .bind(file)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO chapter_checks (file_id) VALUES ($1) ON CONFLICT (file_id) DO UPDATE SET checked_at = now()").bind(file).execute(&mut *tx).await?;
        for (i, (start, end, title)) in chapters.iter().enumerate() {
            sqlx::query("INSERT INTO file_chapters (file_id, idx, start_ms, end_ms, title) VALUES ($1, $2, $3, $4, $5)")
                .bind(file)
                .bind(i as i32)
                .bind(start)
                .bind(end)
                .bind(title)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// A file's chapters: `(start_ms, end_ms, title)` in order.
    pub async fn chapters(&self, file: FileId) -> Result<Vec<(i64, i64, Option<String>)>> {
        Ok(sqlx::query_as(
            "SELECT start_ms, end_ms, title FROM file_chapters WHERE file_id = $1 ORDER BY idx",
        )
        .bind(file)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn record_probe(
        &self,
        file: FileId,
        duration_ms: i64,
        container: &str,
        streams: &[StreamInfo],
    ) -> Result<()> {
        let mut tx = self.pool.begin().await?;
        let r = sqlx::query(
            "UPDATE files SET probed_at = now(), duration_ms = $2, container = $3 WHERE id = $1",
        )
        .bind(file)
        .bind(duration_ms)
        .bind(container)
        .execute(&mut *tx)
        .await?;
        if r.rows_affected() == 0 {
            return Err(Error::NotFound("file"));
        }
        sqlx::query("DELETE FROM streams WHERE file_id = $1")
            .bind(file)
            .execute(&mut *tx)
            .await?;
        if !streams.is_empty() {
            let mut qb = QueryBuilder::new(
                "INSERT INTO streams (file_id, idx, kind, codec, language, channels, bitrate, width, height, hdr, is_default, pix_fmt) ",
            );
            qb.push_values(streams, |mut b, s| {
                b.push_bind(file)
                    .push_bind(s.idx)
                    .push_bind(s.kind)
                    .push_bind(&s.codec)
                    .push_bind(&s.language)
                    .push_bind(s.channels)
                    .push_bind(s.bitrate)
                    .push_bind(s.width)
                    .push_bind(s.height)
                    .push_bind(&s.hdr)
                    .push_bind(s.is_default)
                    .push_bind(&s.pix_fmt);
            });
            qb.build().execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn streams(&self, file: FileId) -> Result<Vec<StreamInfo>> {
        Ok(sqlx::query_as(
            "SELECT idx, kind, codec, language, channels, bitrate, width, height, hdr, is_default, pix_fmt
             FROM streams WHERE file_id = $1 ORDER BY idx",
        )
        .bind(file)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Available files never probed (or invalidated by a change), oldest first.
    pub async fn files_needing_probe(&self, limit: i64) -> Result<Vec<FileToProbe>> {
        Ok(sqlx::query_as(
            "SELECT id, source_id, path, size, etag FROM files
             WHERE state = 'available' AND probed_at IS NULL AND NOT (release ? 'media')
             ORDER BY added_at, id LIMIT $1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Record (or replace) a cached open index or start chunk for a file.
    pub async fn record_index_entry(
        &self,
        file: FileId,
        kind: IndexKind,
        bytes: i64,
        location: &str,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO index_entries (file_id, kind, bytes, location) VALUES ($1, $2, $3, $4)
             ON CONFLICT (file_id, kind) DO UPDATE SET bytes = EXCLUDED.bytes, location = EXCLUDED.location,
                 last_used = now()",
        )
        .bind(file)
        .bind(kind)
        .bind(bytes)
        .bind(location)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Fetch an index entry and bump its `last_used`.
    pub async fn use_index_entry(
        &self,
        file: FileId,
        kind: IndexKind,
    ) -> Result<Option<IndexEntry>> {
        Ok(sqlx::query_as(
            "UPDATE index_entries SET last_used = now() WHERE file_id = $1 AND kind = $2
             RETURNING file_id, kind, bytes, location, last_used, created",
        )
        .bind(file)
        .bind(kind)
        .fetch_optional(&self.pool)
        .await?)
    }

    // ---- titles -------------------------------------------------------------------------

    pub async fn upsert_movie(&self, t: &NewTitle) -> Result<TitleId> {
        self.upsert_top_level(TitleKind::Movie, t).await
    }

    pub async fn upsert_show(&self, t: &NewTitle) -> Result<TitleId> {
        self.upsert_top_level(TitleKind::Show, t).await
    }

    /// Movies and shows are keyed by `(kind, tmdb_id)` when a TMDB id is known, otherwise by
    /// `(kind, lower(name), year)`.
    async fn upsert_top_level(&self, kind: TitleKind, t: &NewTitle) -> Result<TitleId> {
        let target = if t.tmdb_id.is_some() {
            "(kind, tmdb_id) WHERE tmdb_id IS NOT NULL AND kind IN ('movie', 'show')"
        } else {
            "(kind, lower(name), (coalesce(year, 0))) WHERE tmdb_id IS NULL AND kind IN ('movie', 'show')"
        };
        let sql = format!(
            "INSERT INTO titles (kind, name, sort_name, year, tmdb_id, tvdb_id, imdb_id, air_date, overview, metadata, library_id, match_key)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, COALESCE($10, '{{}}'::jsonb), $11, COALESCE($12, lower($2)))
             ON CONFLICT {target} DO UPDATE SET
                 name = EXCLUDED.name, sort_name = EXCLUDED.sort_name,
                 year = COALESCE(EXCLUDED.year, titles.year),
                 tmdb_id = COALESCE(EXCLUDED.tmdb_id, titles.tmdb_id),
                 tvdb_id = COALESCE(EXCLUDED.tvdb_id, titles.tvdb_id),
                 imdb_id = COALESCE(EXCLUDED.imdb_id, titles.imdb_id),
                 air_date = COALESCE(EXCLUDED.air_date, titles.air_date),
                 overview = COALESCE(EXCLUDED.overview, titles.overview),
                 metadata = titles.metadata || EXCLUDED.metadata,
                 library_id = COALESCE(titles.library_id, EXCLUDED.library_id),
                 updated_at = now()
             RETURNING id"
        );
        let id = sqlx::query_scalar(&sql)
            .bind(kind)
            .bind(&t.name)
            .bind(sort_name(t))
            .bind(t.year)
            .bind(t.tmdb_id)
            .bind(t.tvdb_id)
            .bind(&t.imdb_id)
            .bind(t.air_date)
            .bind(&t.overview)
            .bind(&t.metadata)
            .bind(t.library_id)
            .bind(&t.match_key)
            .fetch_one(&self.pool)
            .await?;
        Ok(id)
    }

    /// Create or update season `number` of a show. `name` defaults to "Season N".
    pub async fn upsert_season(&self, show: TitleId, number: i32, t: &NewTitle) -> Result<TitleId> {
        let name = if t.name.is_empty() {
            format!("Season {number}")
        } else {
            t.name.clone()
        };
        let id = sqlx::query_scalar(
            "INSERT INTO titles (kind, parent_id, library_id, name, sort_name, year, season_number, tmdb_id, tvdb_id, air_date, overview, metadata)
             SELECT 'season', p.id, p.library_id, $2, $3, $4, $5, $6, $7, $8, $9, COALESCE($10, '{}'::jsonb)
             FROM titles p WHERE p.id = $1 AND p.kind = 'show'
             ON CONFLICT (parent_id, season_number) WHERE kind = 'season' DO UPDATE SET
                 name = EXCLUDED.name,
                 year = COALESCE(EXCLUDED.year, titles.year),
                 tmdb_id = COALESCE(EXCLUDED.tmdb_id, titles.tmdb_id),
                 tvdb_id = COALESCE(EXCLUDED.tvdb_id, titles.tvdb_id),
                 air_date = COALESCE(EXCLUDED.air_date, titles.air_date),
                 overview = COALESCE(EXCLUDED.overview, titles.overview),
                 metadata = titles.metadata || EXCLUDED.metadata,
                 updated_at = now()
             RETURNING id",
        )
        .bind(show)
        .bind(&name)
        .bind(format!("{number:04}"))
        .bind(t.year)
        .bind(number)
        .bind(t.tmdb_id)
        .bind(t.tvdb_id)
        .bind(t.air_date)
        .bind(&t.overview)
        .bind(&t.metadata)
        .fetch_optional(&self.pool)
        .await?;
        id.ok_or(Error::NotFound("show"))
    }

    /// Create or update episode `number` of a season.
    pub async fn upsert_episode(
        &self,
        season: TitleId,
        number: i32,
        t: &NewTitle,
    ) -> Result<TitleId> {
        let name = if t.name.is_empty() {
            format!("Episode {number}")
        } else {
            t.name.clone()
        };
        let id = sqlx::query_scalar(
            "INSERT INTO titles (kind, parent_id, library_id, name, sort_name, year, episode_number, absolute_number, tmdb_id, tvdb_id, imdb_id, air_date, overview, metadata)
             SELECT 'episode', p.id, p.library_id, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, COALESCE($12, '{}'::jsonb)
             FROM titles p WHERE p.id = $1 AND p.kind = 'season'
             ON CONFLICT (parent_id, episode_number) WHERE kind = 'episode' DO UPDATE SET
                 name = EXCLUDED.name,
                 year = COALESCE(EXCLUDED.year, titles.year),
                 absolute_number = COALESCE(EXCLUDED.absolute_number, titles.absolute_number),
                 tmdb_id = COALESCE(EXCLUDED.tmdb_id, titles.tmdb_id),
                 tvdb_id = COALESCE(EXCLUDED.tvdb_id, titles.tvdb_id),
                 imdb_id = COALESCE(EXCLUDED.imdb_id, titles.imdb_id),
                 air_date = COALESCE(EXCLUDED.air_date, titles.air_date),
                 overview = COALESCE(EXCLUDED.overview, titles.overview),
                 metadata = titles.metadata || EXCLUDED.metadata,
                 updated_at = now()
             RETURNING id",
        )
        .bind(season)
        .bind(&name)
        .bind(format!("{number:06}"))
        .bind(t.year)
        .bind(number)
        .bind(t.absolute_number)
        .bind(t.tmdb_id)
        .bind(t.tvdb_id)
        .bind(&t.imdb_id)
        .bind(t.air_date)
        .bind(&t.overview)
        .bind(&t.metadata)
        .fetch_optional(&self.pool)
        .await?;
        id.ok_or(Error::NotFound("season"))
    }

    /// Link a file to a title (a movie or an episode). Errors with `NotFound` for an unknown file.
    pub async fn attach_file_to_title(&self, file: FileId, title: TitleId) -> Result<()> {
        let r = sqlx::query("UPDATE files SET title_id = $2 WHERE id = $1")
            .bind(file)
            .bind(title)
            .execute(&self.pool)
            .await?;
        if r.rows_affected() == 0 {
            return Err(Error::NotFound("file"));
        }
        Ok(())
    }

    pub async fn title(&self, id: TitleId) -> Result<Option<Title>> {
        Ok(
            sqlx::query_as(&format!("SELECT {TITLE_COLS} FROM titles WHERE id = $1"))
                .bind(id)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    /// Find a title by external id (any of the given ids may match; first non-null wins in this order).
    pub async fn find_by_external_id(
        &self,
        tmdb: Option<i64>,
        tvdb: Option<i64>,
        imdb: Option<&str>,
        kind: TitleKind,
    ) -> Result<Option<Title>> {
        Ok(sqlx::query_as(&format!(
            "SELECT {TITLE_COLS} FROM titles
             WHERE kind = $4 AND (tmdb_id = $1 OR tvdb_id = $2 OR imdb_id = $3)
             ORDER BY (tmdb_id = $1) DESC NULLS LAST, id LIMIT 1"
        ))
        .bind(tmdb)
        .bind(tvdb)
        .bind(imdb)
        .bind(kind)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Children of a title in display order (seasons of a show, episodes of a season).
    pub async fn children(&self, parent: TitleId) -> Result<Vec<Title>> {
        Ok(sqlx::query_as(&format!(
            "SELECT {TITLE_COLS} FROM titles WHERE parent_id = $1
             ORDER BY season_number NULLS LAST, episode_number NULLS LAST, id"
        ))
        .bind(parent)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Newest movies and shows in a library, newest first. Reads titles only.
    pub async fn recently_added(&self, library: LibraryId, limit: i64) -> Result<Vec<Title>> {
        Ok(sqlx::query_as(&format!(
            "SELECT {TITLE_COLS} FROM titles
             WHERE library_id = $1 AND kind IN ('movie', 'show')
             ORDER BY added_at DESC, id DESC LIMIT $2"
        ))
        .bind(library)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Search movies and shows by name (trigram, so typos and partial words work) and by
    /// full text over name and overview. Best match first.
    pub async fn search(&self, query: &str, limit: i64) -> Result<Vec<SearchHit>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let like = format!(
            "%{}%",
            q.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        Ok(sqlx::query_as(&format!(
            "SELECT {TITLE_COLS},
                    (word_similarity($1, name) * 2.0
                     + similarity($1, name)
                     + CASE WHEN lower(name) = lower($1) THEN 2.0 WHEN name ILIKE $2 THEN 0.5 ELSE 0 END
                     + ts_rank(search, plainto_tsquery('simple', $1)))::float4 AS score
             FROM titles
             WHERE kind IN ('movie', 'show')
               AND ($1 <% name OR name ILIKE $2 OR search @@ plainto_tsquery('simple', $1))
             ORDER BY score DESC, id LIMIT $3"
        ))
        .bind(q)
        .bind(like)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Whether the title, or any descendant, has an available file.
    pub async fn is_playable(&self, title: TitleId) -> Result<bool> {
        Ok(sqlx::query_scalar(
            "WITH RECURSIVE d AS (
                 SELECT id FROM titles WHERE id = $1
                 UNION ALL
                 SELECT t.id FROM titles t JOIN d ON t.parent_id = d.id
             )
             SELECT EXISTS (SELECT 1 FROM files f WHERE f.title_id IN (SELECT id FROM d) AND f.state = 'available')",
        )
        .bind(title)
        .fetch_one(&self.pool)
        .await?)
    }

    /// Available files of a title, best (largest) first.
    pub async fn files_for_title(&self, title: TitleId) -> Result<Vec<CatalogFile>> {
        Ok(sqlx::query_as(
            "SELECT id, source_id, title_id, path, size, etag, mtime, release, state, probed_at, duration_ms, container, added_at
             FROM files WHERE title_id = $1 AND state = 'available' ORDER BY size DESC, id",
        )
        .bind(title)
        .fetch_all(&self.pool)
        .await?)
    }

    // ---- watch state --------------------------------------------------------------------

    /// Record progress. `play_count` goes up when `played` flips from false to true.
    pub async fn set_watch_state(
        &self,
        profile: ProfileId,
        title: TitleId,
        position_ms: i64,
        played: bool,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO watch_state (profile_id, title_id, position_ms, played, play_count, last_played)
             VALUES ($1, $2, $3, $4, CASE WHEN $4 THEN 1 ELSE 0 END, now())
             ON CONFLICT (profile_id, title_id) DO UPDATE SET
                 position_ms = EXCLUDED.position_ms,
                 played = EXCLUDED.played,
                 play_count = watch_state.play_count + CASE WHEN EXCLUDED.played AND NOT watch_state.played THEN 1 ELSE 0 END,
                 last_played = now(), updated_at = now()",
        )
        .bind(profile)
        .bind(title)
        .bind(position_ms)
        .bind(played)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Counts a failure of the source to serve this copy. Three, over at least an hour, retire
    /// it (dead, `broken_at` set): true when this call did that.
    pub async fn file_failed(&self, file: FileId, reason: &str) -> Result<bool> {
        let (count, span): (i32, f64) = sqlx::query_as(
            "INSERT INTO file_failures (file_id, reason) VALUES ($1, $2)
             ON CONFLICT (file_id) DO UPDATE SET count = file_failures.count + 1, last_at = now(), reason = EXCLUDED.reason
             RETURNING count, extract(epoch FROM last_at - first_at)::float8",
        )
        .bind(file)
        .bind(reason)
        .fetch_one(&self.pool)
        .await?;
        if count < 3 || span < 3600.0 {
            return Ok(false);
        }
        let n = sqlx::query("UPDATE files SET state = 'dead', broken_at = now() WHERE id = $1 AND state = 'available'")
            .bind(file)
            .execute(&self.pool)
            .await?
            .rows_affected();
        sqlx::query("DELETE FROM file_failures WHERE file_id = $1")
            .bind(file)
            .execute(&self.pool)
            .await?;
        Ok(n > 0)
    }

    /// The source served this copy: forget its failures.
    pub async fn file_served(&self, file: FileId) -> Result<()> {
        sqlx::query("DELETE FROM file_failures WHERE file_id = $1")
            .bind(file)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn watch_state(
        &self,
        profile: ProfileId,
        title: TitleId,
    ) -> Result<Option<WatchState>> {
        Ok(sqlx::query_as(
            "SELECT profile_id, title_id, position_ms, played, play_count, last_played, updated_at
             FROM watch_state WHERE profile_id = $1 AND title_id = $2",
        )
        .bind(profile)
        .bind(title)
        .fetch_optional(&self.pool)
        .await?)
    }

    // ---- ingest events ------------------------------------------------------------------

    pub async fn record_file_event(
        &self,
        source: SourceId,
        path: &str,
        event: EventKind,
        payload: &Value,
    ) -> Result<EventId> {
        Ok(sqlx::query_scalar("INSERT INTO file_events (source_id, path, event, payload) VALUES ($1, $2, $3, $4) RETURNING id")
            .bind(source)
            .bind(path)
            .bind(event)
            .bind(payload)
            .fetch_one(&self.pool)
            .await?)
    }

    /// Claim up to `limit` unprocessed events, oldest first. Safe for concurrent workers:
    /// candidates are locked with `FOR UPDATE SKIP LOCKED` and stamped with `claimed_at`, so
    /// each event goes to one worker. A claim expires after the event lease (default 5 min),
    /// so events of a crashed worker are handed out again. Call [`Catalog::mark_event_processed`] when done.
    pub async fn next_unprocessed_events(&self, limit: i64) -> Result<Vec<FileEvent>> {
        Ok(sqlx::query_as(
            "UPDATE file_events SET claimed_at = now()
             WHERE id IN (
                 SELECT id FROM file_events
                 WHERE processed_at IS NULL
                   AND (claimed_at IS NULL OR claimed_at < now() - make_interval(secs => $2))
                 ORDER BY id
                 LIMIT $1
                 FOR UPDATE SKIP LOCKED
             )
             RETURNING id, source_id, path, event, payload, received_at, claimed_at, processed_at",
        )
        .bind(limit)
        .bind(self.event_lease.as_secs_f64())
        .fetch_all(&self.pool)
        .await
        .map(|mut v: Vec<FileEvent>| {
            v.sort_by_key(|e| e.id);
            v
        })?)
    }

    pub async fn mark_event_processed(&self, id: EventId) -> Result<()> {
        sqlx::query("UPDATE file_events SET processed_at = now() WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

fn sort_name(t: &NewTitle) -> String {
    match &t.sort_name {
        Some(s) => s.clone(),
        None => sort_name_of(&t.name),
    }
}

/// Default sort name: lowercase without a leading "the", "a" or "an".
pub fn sort_name_of(name: &str) -> String {
    let l = name.trim().to_lowercase();
    for p in ["the ", "an ", "a "] {
        if let Some(rest) = l.strip_prefix(p) {
            return rest.to_string();
        }
    }
    l
}
