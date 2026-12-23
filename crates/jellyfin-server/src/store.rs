//! SQL behind the Jellyfin endpoints: row types and the statements that fill them.
//! Integers (profile, title and library ids) are inlined in the SQL text because they come from a
//! verified token or from a parsed GUID; every string a client sends is bound.

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgPool};
use std::collections::HashMap;

use crate::error::JfResult;

/// A title as the Jellyfin DTOs need it, with its parents' names and the profile's state.
#[derive(Debug, Clone, FromRow)]
pub struct ItemRow {
    pub id: i64,
    pub kind: String,
    pub parent_id: Option<i64>,
    pub lib: Option<i64>,
    pub tmdb_id: Option<i64>,
    pub tvdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub name: String,
    pub sort_name: String,
    pub year: Option<i32>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub absolute_number: Option<i32>,
    pub air_date: Option<NaiveDate>,
    pub overview: Option<String>,
    pub metadata: Value,
    pub added_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub show_id: Option<i64>,
    pub show_name: Option<String>,
    pub show_meta: Option<Value>,
    pub season_name: Option<String>,
    pub parent_season_number: Option<i32>,
    pub season_count: Option<i64>,
    pub ep_total: Option<i64>,
    pub ep_unplayed: Option<i64>,
    pub duration_ms: Option<i64>,
    pub position_ms: Option<i64>,
    pub played: Option<bool>,
    pub play_count: Option<i32>,
    pub last_played: Option<DateTime<Utc>>,
    pub favorite: bool,
}

#[derive(Debug, Clone, FromRow)]
pub struct FileRow {
    pub id: i64,
    pub title_id: i64,
    pub path: String,
    pub size: i64,
    pub container: Option<String>,
    pub duration_ms: Option<i64>,
    pub source: String,
    /// "4K HDR10 · Remux · Atmos" (edition first when there is one); the MediaSource name.
    pub label: Option<String>,
}

#[derive(Debug, Clone, FromRow)]
pub struct StreamRow {
    pub file_id: i64,
    pub idx: i32,
    pub kind: String,
    pub codec: Option<String>,
    pub language: Option<String>,
    pub channels: Option<i32>,
    pub bitrate: Option<i64>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub hdr: Option<String>,
    pub is_default: bool,
    pub pix_fmt: Option<String>,
}

#[derive(Debug, Clone, FromRow)]
pub struct LibraryRow {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub created_at: DateTime<Utc>,
    pub count: i64,
}

/// A title is playable while it, or a descendant, has an available file (same rule as `/api/v1`).
/// Kept current by triggers on `files` (migration 0600).
pub const PLAYABLE: &str = "(t.playable AND NOT t.lang_hidden)";

/// `SELECT ... FROM titles t ...` producing [`ItemRow`]; the caller appends `WHERE`.
pub fn item_select(profile: i64) -> String {
    format!(
        "SELECT t.id, t.kind, t.parent_id, coalesce(t.library_id, p.library_id, g.library_id) AS lib,
                t.tmdb_id, t.tvdb_id, t.imdb_id, t.name, t.sort_name, t.year, t.season_number, t.episode_number,
                t.absolute_number, t.air_date, t.overview, t.metadata, t.added_at, t.updated_at,
                CASE t.kind WHEN 'episode' THEN g.id WHEN 'season' THEN p.id END AS show_id,
                CASE t.kind WHEN 'episode' THEN g.name WHEN 'season' THEN p.name END AS show_name,
                CASE t.kind WHEN 'episode' THEN g.metadata WHEN 'season' THEN p.metadata END AS show_meta,
                CASE WHEN t.kind = 'episode' THEN p.name END AS season_name,
                CASE WHEN t.kind = 'episode' THEN p.season_number END AS parent_season_number,
                CASE WHEN t.kind = 'show' THEN (SELECT count(DISTINCT s.id) FROM titles s JOIN titles e ON e.parent_id = s.id
                      JOIN files f ON f.title_id = e.id AND f.state = 'available' WHERE s.parent_id = t.id) END AS season_count,
                c.total AS ep_total, c.unplayed AS ep_unplayed,
                coalesce((SELECT max(f.duration_ms) FROM files f WHERE f.title_id = t.id AND f.state = 'available'),
                         (t.metadata->>'runtimeMs')::bigint) AS duration_ms,
                w.position_ms, w.played, w.play_count, w.last_played,
                (fav.title_id IS NOT NULL) AS favorite
         FROM titles t
         LEFT JOIN titles p ON p.id = t.parent_id
         LEFT JOIN titles g ON g.id = p.parent_id
         LEFT JOIN watch_state w ON w.profile_id = {profile} AND w.title_id = t.id
         LEFT JOIN user_favorites fav ON fav.profile_id = {profile} AND fav.title_id = t.id
         LEFT JOIN LATERAL (
             SELECT count(*) AS total, count(*) FILTER (WHERE w2.played IS NOT TRUE) AS unplayed
             FROM titles s JOIN titles e ON e.parent_id = s.id
             LEFT JOIN watch_state w2 ON w2.profile_id = {profile} AND w2.title_id = e.id
             WHERE ((t.kind = 'show' AND s.parent_id = t.id) OR (t.kind = 'season' AND s.id = t.id))
               AND EXISTS (SELECT 1 FROM files f WHERE f.title_id = e.id AND f.state = 'available') AND NOT e.lang_hidden
         ) c ON t.kind IN ('show', 'season')"
    )
}

/// Rows for `ids`, in the order given (missing ids are skipped).
/// What a profile may see: its account's libraries and its parental limit (same rules as
/// Tachyon's own API).
#[derive(Debug, Clone, Default)]
pub struct Limits {
    pub libraries: Option<Vec<i64>>,
    pub max_age: Option<i32>,
}

impl Limits {
    /// WHERE clauses over `item_select`'s aliases (t, its parent p, grandparent g).
    pub fn sql(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(libs) = &self.libraries {
            let list = if libs.is_empty() {
                "NULL".to_string()
            } else {
                libs.iter()
                    .map(i64::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            };
            out.push(format!(
                "coalesce(t.library_id, p.library_id, g.library_id) IN ({list})"
            ));
        }
        if let Some(age) = self.max_age {
            out.push(format!(
                "coalesce(tachyon_rating_age(coalesce(t.metadata->>'contentRating',
                     CASE t.kind WHEN 'episode' THEN g.metadata->>'contentRating' WHEN 'season' THEN p.metadata->>'contentRating' END)), 99) <= {age}"
            ));
        }
        out
    }

    pub fn library_ok(&self, lib: i64) -> bool {
        self.libraries.as_ref().is_none_or(|l| l.contains(&lib))
    }
}

pub async fn limits_for(pool: &PgPool, profile: i64) -> JfResult<Limits> {
    let perms: Option<serde_json::Value> = sqlx::query_scalar(
        "SELECT u.permissions FROM profiles p JOIN users u ON u.id = p.user_id WHERE p.id = $1",
    )
    .bind(profile)
    .fetch_optional(pool)
    .await?;
    let perms = perms.unwrap_or_default();
    let max_age = tachyon_api::parental::limit_for(pool, &perms, profile)
        .await
        .map_err(|e| crate::error::JfError::internal(e.message))?;
    Ok(Limits {
        libraries: tachyon_api::admin::allowed_libraries(&perms),
        max_age,
    })
}

pub async fn items_by_ids(pool: &PgPool, profile: i64, ids: &[i64]) -> JfResult<Vec<ItemRow>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let limits = limits_for(pool, profile).await?;
    let mut sql = format!("{} WHERE t.id = ANY($1)", item_select(profile));
    for c in limits.sql() {
        sql.push_str(" AND ");
        sql.push_str(&c);
    }
    let rows: Vec<ItemRow> = sqlx::query_as(&sql).bind(ids).fetch_all(pool).await?;
    let mut by_id: HashMap<i64, ItemRow> = rows.into_iter().map(|r| (r.id, r)).collect();
    Ok(ids.iter().filter_map(|id| by_id.remove(id)).collect())
}

pub async fn item_by_id(pool: &PgPool, profile: i64, id: i64) -> JfResult<Option<ItemRow>> {
    Ok(items_by_ids(pool, profile, &[id]).await?.pop())
}

/// Available files of titles, best version first: healthy source, quality score, size (the same
/// order as Tachyon's own API, see `tachyon_catalog::quality`).
pub async fn files_for(pool: &PgPool, titles: &[i64]) -> JfResult<HashMap<i64, Vec<FileRow>>> {
    let mut out: HashMap<i64, Vec<FileRow>> = HashMap::new();
    for (title, versions) in tachyon_catalog::versions(pool, titles).await? {
        let rows = versions
            .into_iter()
            .map(|v| FileRow {
                label: v.is_described().then(|| v.label()),
                id: v.file_id,
                title_id: v.title_id,
                path: v.path,
                size: v.size,
                container: v.container,
                duration_ms: v.duration_ms,
                source: v.source,
            })
            .collect();
        out.insert(title, rows);
    }
    Ok(out)
}

/// Puts files on sources that are down after the others, keeping the quality order within each
/// group (a stable partition). `down` is the live health, which the stored order may lag behind.
pub fn healthy_first(files: &mut [FileRow], down: impl Fn(&str) -> bool) {
    files.sort_by_cached_key(|f| down(&f.source));
}

pub async fn streams_for(pool: &PgPool, files: &[i64]) -> JfResult<HashMap<i64, Vec<StreamRow>>> {
    if files.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<StreamRow> = sqlx::query_as(
        "SELECT file_id, idx, kind, codec, language, channels, bitrate, width, height, hdr, is_default, pix_fmt
         FROM streams WHERE file_id = ANY($1) ORDER BY file_id, idx",
    )
    .bind(files)
    .fetch_all(pool)
    .await?;
    let mut out: HashMap<i64, Vec<StreamRow>> = HashMap::new();
    for r in rows {
        out.entry(r.file_id).or_default().push(r);
    }
    Ok(out)
}

/// The libraries a profile may see.
pub async fn libraries_for(pool: &PgPool, profile: i64) -> JfResult<Vec<LibraryRow>> {
    let limits = limits_for(pool, profile).await?;
    Ok(libraries(pool)
        .await?
        .into_iter()
        .filter(|l| limits.library_ok(l.id))
        .collect())
}

pub async fn libraries(pool: &PgPool) -> JfResult<Vec<LibraryRow>> {
    Ok(sqlx::query_as(
        "SELECT l.id, l.name, l.kind, l.created_at,
                (SELECT count(*) FROM titles t WHERE t.library_id = l.id AND t.kind IN ('movie', 'show')) AS count
         FROM libraries l ORDER BY l.id",
    )
    .fetch_all(pool)
    .await?)
}

pub async fn library(pool: &PgPool, id: i64) -> JfResult<Option<LibraryRow>> {
    Ok(libraries(pool).await?.into_iter().find(|l| l.id == id))
}

/// `(kind, library, name)` of a title; the cheap lookup for routing a GUID.
pub async fn title_kind(pool: &PgPool, id: i64) -> JfResult<Option<String>> {
    Ok(sqlx::query_scalar("SELECT kind FROM titles WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?)
}

/// Marks a movie/episode (or a whole show/season) played or unplayed for a profile.
pub async fn set_played_tree(
    pool: &PgPool,
    profile: i64,
    title: i64,
    played: bool,
) -> JfResult<()> {
    const TREE: &str = "WITH RECURSIVE d AS (SELECT id, kind FROM titles WHERE id = $1
                        UNION ALL SELECT t.id, t.kind FROM titles t JOIN d ON t.parent_id = d.id)";
    let sql = if played {
        format!(
            "{TREE}
             INSERT INTO watch_state (profile_id, title_id, position_ms, played, play_count, last_played)
             SELECT $2, id, 0, true, 1, now() FROM d WHERE kind IN ('movie', 'episode')
             ON CONFLICT (profile_id, title_id) DO UPDATE SET position_ms = 0, played = true,
                 play_count = watch_state.play_count + CASE WHEN watch_state.played THEN 0 ELSE 1 END,
                 last_played = now(), updated_at = now()"
        )
    } else {
        format!("{TREE} DELETE FROM watch_state WHERE profile_id = $2 AND title_id IN (SELECT id FROM d)")
    };
    sqlx::query(&sql)
        .bind(title)
        .bind(profile)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn set_favorite(pool: &PgPool, profile: i64, title: i64, favorite: bool) -> JfResult<()> {
    if favorite {
        sqlx::query("INSERT INTO user_favorites (profile_id, title_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
            .bind(profile)
            .bind(title)
            .execute(pool)
            .await?;
    } else {
        sqlx::query("DELETE FROM user_favorites WHERE profile_id = $1 AND title_id = $2")
            .bind(profile)
            .bind(title)
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// Up to `n` playable episodes after `id` in watch order (for read-ahead hints).
pub async fn following_n(pool: &PgPool, id: i64, n: i64) -> JfResult<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "WITH me AS (SELECT se.parent_id AS show, se.season_number AS s, e.episode_number AS n
                     FROM titles e JOIN titles se ON se.id = e.parent_id WHERE e.id = $1 AND e.kind = 'episode')
         SELECT e.id FROM me, titles se JOIN titles e ON e.parent_id = se.id
         WHERE se.parent_id = me.show AND se.season_number > 0
           AND (se.season_number, e.episode_number) > (me.s, me.n)
           AND EXISTS (SELECT 1 FROM files f WHERE f.title_id = e.id AND f.state = 'available') AND NOT e.lang_hidden
         ORDER BY se.season_number, e.episode_number LIMIT $2",
    )
    .bind(id)
    .bind(n)
    .fetch_all(pool)
    .await?)
}

/// What the image endpoint needs of a title: `(kind, name, metadata, show metadata)`.
pub async fn image_meta(
    pool: &PgPool,
    id: i64,
) -> JfResult<Option<(String, String, Value, Option<Value>)>> {
    Ok(sqlx::query_as(
        "SELECT t.kind, t.name, t.metadata,
                CASE t.kind WHEN 'episode' THEN g.metadata WHEN 'season' THEN p.metadata END
         FROM titles t LEFT JOIN titles p ON p.id = t.parent_id LEFT JOIN titles g ON g.id = p.parent_id
         WHERE t.id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

/// The account behind a profile: `(profile name, user id, user is admin)`.
pub async fn profile_account(pool: &PgPool, profile: i64) -> JfResult<Option<(String, i64, bool)>> {
    let row: Option<(String, i64, Value)> =
        sqlx::query_as("SELECT p.name, u.id, u.permissions FROM profiles p JOIN users u ON u.id = p.user_id WHERE p.id = $1").bind(profile).fetch_optional(pool).await?;
    Ok(row.map(|(name, user, perms)| {
        (
            name,
            user,
            perms.get("admin").and_then(Value::as_bool).unwrap_or(false),
        )
    }))
}

pub async fn profile_belongs(pool: &PgPool, profile: i64, user: i64) -> JfResult<bool> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM profiles WHERE id = $1 AND user_id = $2)")
            .bind(profile)
            .bind(user)
            .fetch_one(pool)
            .await?,
    )
}

pub async fn user_by_name(pool: &PgPool, name: &str) -> JfResult<Option<(i64, String)>> {
    Ok(
        sqlx::query_as("SELECT id, password_hash FROM users WHERE lower(name) = lower($1)")
            .bind(name.trim())
            .fetch_optional(pool)
            .await?,
    )
}

/// Profiles of an account in creation order: `(id, name)`.
pub async fn profiles_of(pool: &PgPool, user: i64) -> JfResult<Vec<(i64, String)>> {
    Ok(
        sqlx::query_as("SELECT id, name FROM profiles WHERE user_id = $1 ORDER BY id")
            .bind(user)
            .fetch_all(pool)
            .await?,
    )
}

/// `(kind, duration in ms)` of a title, the duration from its longest available file or the metadata runtime.
pub async fn kind_and_duration(pool: &PgPool, id: i64) -> JfResult<Option<(String, Option<i64>)>> {
    Ok(sqlx::query_as(
        "SELECT t.kind, coalesce((SELECT max(f.duration_ms) FROM files f WHERE f.title_id = t.id AND f.state = 'available'),
                                 (t.metadata->>'runtimeMs')::bigint)
         FROM titles t WHERE t.id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: i64, source: &str) -> FileRow {
        FileRow {
            id,
            title_id: 1,
            path: "m/F.mkv".into(),
            size: 1,
            container: None,
            duration_ms: None,
            source: source.into(),
            label: None,
        }
    }

    #[test]
    fn healthy_sources_come_first_and_keep_their_order() {
        // best first as the catalog lists them: the 4K remux is on a source that just died
        let mut files = vec![
            file(1, "dead"),
            file(2, "ok-a"),
            file(3, "dead"),
            file(4, "ok-b"),
        ];
        healthy_first(&mut files, |s| s == "dead");
        assert_eq!(
            files.iter().map(|f| f.id).collect::<Vec<_>>(),
            vec![2, 4, 1, 3]
        );
        // all healthy: untouched
        let mut files = vec![file(1, "a"), file(2, "b")];
        healthy_first(&mut files, |_| false);
        assert_eq!(files.iter().map(|f| f.id).collect::<Vec<_>>(), vec![1, 2]);
        // all down: untouched too
        healthy_first(&mut files, |_| true);
        assert_eq!(files.iter().map(|f| f.id).collect::<Vec<_>>(), vec![1, 2]);
    }
}
