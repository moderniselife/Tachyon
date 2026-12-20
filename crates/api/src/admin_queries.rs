//! SQL behind the admin API (`admin.rs`). Plain functions over a pool.

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::error::ApiError;

// ---- permissions --------------------------------------------------------------------------

pub async fn permissions_of(pool: &PgPool, user: i64) -> Result<Option<Value>, ApiError> {
    Ok(
        sqlx::query_scalar("SELECT permissions FROM users WHERE id = $1")
            .bind(user)
            .fetch_optional(pool)
            .await?,
    )
}

// ---- libraries ----------------------------------------------------------------------------

pub struct LibraryRow {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub rules: Value,
    pub created_at: DateTime<Utc>,
}

pub async fn libraries(pool: &PgPool) -> Result<Vec<LibraryRow>, ApiError> {
    let rows: Vec<(i64, String, String, Value, DateTime<Utc>)> =
        sqlx::query_as("SELECT id, name, kind, rules, created_at FROM libraries ORDER BY id")
            .fetch_all(pool)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, kind, rules, created_at)| LibraryRow {
            id,
            name,
            kind,
            rules,
            created_at,
        })
        .collect())
}

/// Per library: (library id or None for unassigned) -> (titles, files, bytes).
pub async fn library_stats(pool: &PgPool) -> Result<Vec<(Option<i64>, i64, i64, i64)>, ApiError> {
    let titles: Vec<(Option<i64>, i64)> = sqlx::query_as(
        "SELECT library_id, count(*) FROM titles WHERE kind IN ('movie', 'show') GROUP BY 1",
    )
    .fetch_all(pool)
    .await?;
    let files: Vec<(Option<i64>, i64, i64)> = sqlx::query_as(
        "SELECT coalesce(t.library_id, s.library_id, sh.library_id), count(*), coalesce(sum(f.size), 0)::bigint
         FROM files f
         LEFT JOIN titles t ON t.id = f.title_id
         LEFT JOIN titles s ON s.id = t.parent_id
         LEFT JOIN titles sh ON sh.id = s.parent_id
         WHERE f.state = 'available' GROUP BY 1",
    )
    .fetch_all(pool)
    .await?;
    let mut out: Vec<(Option<i64>, i64, i64, i64)> = Vec::new();
    for (lib, n, bytes) in &files {
        let t = titles
            .iter()
            .find(|(l, _)| l == lib)
            .map(|x| x.1)
            .unwrap_or(0);
        out.push((*lib, t, *n, *bytes));
    }
    for (lib, t) in &titles {
        if !files.iter().any(|(l, _, _)| l == lib) {
            out.push((*lib, *t, 0, 0));
        }
    }
    Ok(out)
}

pub async fn source_names(pool: &PgPool) -> Result<Vec<String>, ApiError> {
    Ok(sqlx::query_scalar("SELECT name FROM sources ORDER BY id")
        .fetch_all(pool)
        .await?)
}

pub async fn insert_library(
    pool: &PgPool,
    name: &str,
    kind: &str,
    rules: &Value,
) -> Result<i64, ApiError> {
    sqlx::query_scalar("INSERT INTO libraries (name, kind, rules) VALUES ($1, $2, $3) RETURNING id")
        .bind(name)
        .bind(kind)
        .bind(rules)
        .fetch_one(pool)
        .await
        .map_err(unique_as_conflict(
            "a library with that name already exists",
        ))
}

pub async fn update_library(
    pool: &PgPool,
    id: i64,
    name: &str,
    kind: &str,
    rules: &Value,
) -> Result<bool, ApiError> {
    let r = sqlx::query("UPDATE libraries SET name = $2, kind = $3, rules = $4 WHERE id = $1")
        .bind(id)
        .bind(name)
        .bind(kind)
        .bind(rules)
        .execute(pool)
        .await
        .map_err(unique_as_conflict(
            "a library with that name already exists",
        ))?;
    Ok(r.rows_affected() > 0)
}

/// Deletes the library (its titles stay, unassigned) and removes it from users' and invites' access lists.
pub async fn delete_library(pool: &PgPool, id: i64) -> Result<bool, ApiError> {
    let mut tx = pool.begin().await?;
    let r = sqlx::query("DELETE FROM libraries WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if r.rows_affected() == 0 {
        return Ok(false);
    }
    sqlx::query(
        "UPDATE users SET permissions = jsonb_set(permissions, '{libraries}',
             coalesce((SELECT jsonb_agg(v) FROM jsonb_array_elements(permissions->'libraries') v WHERE v <> to_jsonb($1::bigint)), '[]'::jsonb))
         WHERE jsonb_typeof(permissions->'libraries') = 'array'",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE invites SET libraries = coalesce((SELECT jsonb_agg(v) FROM jsonb_array_elements(libraries) v WHERE v <> to_jsonb($1::bigint)), '[]'::jsonb)
         WHERE jsonb_typeof(libraries) = 'array'",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn existing_library_ids(pool: &PgPool, ids: &[i64]) -> Result<Vec<i64>, ApiError> {
    Ok(
        sqlx::query_scalar("SELECT id FROM libraries WHERE id = ANY($1)")
            .bind(ids)
            .fetch_all(pool)
            .await?,
    )
}

pub fn unique_as_conflict(msg: &'static str) -> impl Fn(sqlx::Error) -> ApiError {
    move |e| match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => ApiError::conflict(msg),
        _ => e.into(),
    }
}

// ---- sources ------------------------------------------------------------------------------

pub struct SourceRow {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub config: Value,
    pub health: String,
    pub p50: Option<i32>,
    pub p95: Option<i32>,
    pub updated_at: DateTime<Utc>,
    pub files: i64,
    pub bytes: i64,
}

pub async fn sources(pool: &PgPool) -> Result<Vec<SourceRow>, ApiError> {
    type R = (
        i64,
        String,
        String,
        Value,
        String,
        Option<i32>,
        Option<i32>,
        DateTime<Utc>,
    );
    let rows: Vec<R> = sqlx::query_as("SELECT id, name, kind, config, health, latency_p50_ms, latency_p95_ms, updated_at FROM sources ORDER BY id")
        .fetch_all(pool)
        .await?;
    let sums: Vec<(i64, i64, i64)> =
        sqlx::query_as("SELECT source_id, count(*), coalesce(sum(size), 0)::bigint FROM files WHERE state = 'available' GROUP BY 1")
            .fetch_all(pool)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, kind, config, health, p50, p95, updated_at)| {
            let (files, bytes) = sums
                .iter()
                .find(|s| s.0 == id)
                .map(|s| (s.1, s.2))
                .unwrap_or((0, 0));
            SourceRow {
                id,
                name,
                kind,
                config,
                health,
                p50,
                p95,
                updated_at,
                files,
                bytes,
            }
        })
        .collect())
}

pub async fn set_source_health(
    pool: &PgPool,
    name: &str,
    health: &str,
    latency_ms: Option<i32>,
) -> Result<bool, ApiError> {
    let r = sqlx::query(
        "UPDATE sources SET health = $2, latency_p50_ms = $3, updated_at = now() WHERE name = $1",
    )
    .bind(name)
    .bind(health)
    .bind(latency_ms)
    .execute(pool)
    .await?;
    Ok(r.rows_affected() > 0)
}

// ---- users --------------------------------------------------------------------------------

pub struct UserRow {
    pub id: i64,
    pub name: String,
    pub permissions: Value,
    pub created_at: DateTime<Utc>,
    pub last_played: Option<DateTime<Utc>>,
    pub profiles: Vec<(i64, String)>,
    /// Songs this user's playlist imports may request a day; none: the server's default.
    pub playlist_import_limit: Option<i32>,
}

#[allow(clippy::type_complexity)]
pub async fn users(pool: &PgPool) -> Result<Vec<UserRow>, ApiError> {
    let users: Vec<(i64, String, Value, DateTime<Utc>, Option<i32>)> =
        sqlx::query_as("SELECT id, name, permissions, created_at, playlist_import_limit FROM users WHERE left(name, 2) <> '__' ORDER BY id").fetch_all(pool).await?;
    let profiles: Vec<(i64, i64, String)> =
        sqlx::query_as("SELECT id, user_id, name FROM profiles ORDER BY id")
            .fetch_all(pool)
            .await?;
    let last: Vec<(i64, DateTime<Utc>)> = sqlx::query_as(
        "SELECT user_id, max(started_at) FROM play_history WHERE user_id IS NOT NULL GROUP BY 1",
    )
    .fetch_all(pool)
    .await?;
    Ok(users
        .into_iter()
        .map(
            |(id, name, permissions, created_at, playlist_import_limit)| UserRow {
                playlist_import_limit,
                id,
                name,
                permissions,
                created_at,
                last_played: last.iter().find(|l| l.0 == id).map(|l| l.1),
                profiles: profiles
                    .iter()
                    .filter(|p| p.1 == id)
                    .map(|p| (p.0, p.2.clone()))
                    .collect(),
            },
        )
        .collect())
}

pub async fn name_taken(pool: &PgPool, name: &str, except: Option<i64>) -> Result<bool, ApiError> {
    Ok(sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users WHERE lower(name) = lower($1) AND id <> coalesce($2, -1))")
        .bind(name)
        .bind(except)
        .fetch_one(pool)
        .await?)
}

pub async fn admin_count(pool: &PgPool) -> Result<i64, ApiError> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM users WHERE permissions->>'admin' = 'true'")
            .fetch_one(pool)
            .await?,
    )
}

pub async fn insert_user(
    pool: &PgPool,
    name: &str,
    hash: &str,
    permissions: &Value,
) -> Result<(i64, i64), ApiError> {
    let mut tx = pool.begin().await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO users (name, password_hash, permissions) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(name)
    .bind(hash)
    .bind(permissions)
    .fetch_one(&mut *tx)
    .await
    .map_err(unique_as_conflict("that username is taken"))?;
    let profile: i64 =
        sqlx::query_scalar("INSERT INTO profiles (user_id, name) VALUES ($1, $2) RETURNING id")
            .bind(id)
            .bind(name)
            .fetch_one(&mut *tx)
            .await?;
    tx.commit().await?;
    Ok((id, profile))
}

pub async fn update_user(
    pool: &PgPool,
    id: i64,
    name: Option<&str>,
    permissions: Option<&Value>,
) -> Result<bool, ApiError> {
    let r = sqlx::query("UPDATE users SET name = coalesce($2, name), permissions = coalesce($3, permissions) WHERE id = $1")
        .bind(id)
        .bind(name)
        .bind(permissions)
        .execute(pool)
        .await
        .map_err(unique_as_conflict("that username is taken"))?;
    Ok(r.rows_affected() > 0)
}

pub async fn set_password(pool: &PgPool, id: i64, hash: &str) -> Result<bool, ApiError> {
    let r = sqlx::query("UPDATE users SET password_hash = $2 WHERE id = $1")
        .bind(id)
        .bind(hash)
        .execute(pool)
        .await?;
    Ok(r.rows_affected() > 0)
}

pub async fn delete_user(pool: &PgPool, id: i64) -> Result<bool, ApiError> {
    Ok(sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

pub async fn insert_profile(pool: &PgPool, user: i64, name: &str) -> Result<i64, ApiError> {
    sqlx::query_scalar("INSERT INTO profiles (user_id, name) VALUES ($1, $2) RETURNING id")
        .bind(user)
        .bind(name)
        .fetch_one(pool)
        .await
        .map_err(unique_as_conflict(
            "that user already has a profile with that name",
        ))
}

/// (user id, profile count) of a profile.
pub async fn profile_owner(pool: &PgPool, profile: i64) -> Result<Option<(i64, i64)>, ApiError> {
    Ok(sqlx::query_as("SELECT p.user_id, (SELECT count(*) FROM profiles q WHERE q.user_id = p.user_id) FROM profiles p WHERE p.id = $1")
        .bind(profile)
        .fetch_optional(pool)
        .await?)
}

pub async fn rename_profile(pool: &PgPool, id: i64, name: &str) -> Result<bool, ApiError> {
    let r = sqlx::query("UPDATE profiles SET name = $2 WHERE id = $1")
        .bind(id)
        .bind(name)
        .execute(pool)
        .await
        .map_err(unique_as_conflict(
            "that user already has a profile with that name",
        ))?;
    Ok(r.rows_affected() > 0)
}

/// Name, colour and icon of a profile; what is `None` stays, and an empty icon goes back to the letter.
pub async fn edit_profile(
    pool: &PgPool,
    id: i64,
    name: Option<&str>,
    color: Option<&str>,
    icon: Option<&str>,
) -> Result<bool, ApiError> {
    let r = sqlx::query(
        "UPDATE profiles SET name = COALESCE($2, name), color = COALESCE($3, color),
                icon = CASE WHEN $4::text IS NULL THEN icon WHEN $4 = '' THEN NULL ELSE $4 END
          WHERE id = $1",
    )
    .bind(id)
    .bind(name)
    .bind(color)
    .bind(icon)
    .execute(pool)
    .await
    .map_err(unique_as_conflict(
        "that user already has a profile with that name",
    ))?;
    Ok(r.rows_affected() > 0)
}

pub async fn delete_profile(pool: &PgPool, id: i64) -> Result<bool, ApiError> {
    Ok(sqlx::query("DELETE FROM profiles WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

// ---- invites ------------------------------------------------------------------------------

pub struct InviteRow {
    pub code: String,
    pub note: Option<String>,
    pub libraries: Option<Value>,
    pub max_uses: i32,
    pub uses: i32,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub created_by: Option<String>,
}

pub async fn invites(pool: &PgPool) -> Result<Vec<InviteRow>, ApiError> {
    type R = (
        String,
        Option<String>,
        Option<Value>,
        i32,
        i32,
        DateTime<Utc>,
        DateTime<Utc>,
        Option<String>,
    );
    let rows: Vec<R> = sqlx::query_as(
        "SELECT i.code, i.note, i.libraries, i.max_uses, i.uses, i.expires_at, i.created_at, u.name
         FROM invites i LEFT JOIN users u ON u.id = i.created_by ORDER BY i.created_at DESC",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(code, note, libraries, max_uses, uses, expires_at, created_at, created_by)| {
                InviteRow {
                    code,
                    note,
                    libraries: libraries.filter(|v| !v.is_null()),
                    max_uses,
                    uses,
                    expires_at,
                    created_at,
                    created_by,
                }
            },
        )
        .collect())
}

pub async fn insert_invite(
    pool: &PgPool,
    code: &str,
    by: i64,
    note: Option<&str>,
    libraries: Option<&Value>,
    max_uses: i32,
    expires_at: DateTime<Utc>,
) -> Result<(), ApiError> {
    sqlx::query("INSERT INTO invites (code, created_by, note, libraries, max_uses, expires_at) VALUES ($1, $2, $3, $4, $5, $6)")
        .bind(code)
        .bind(by)
        .bind(note)
        .bind(libraries)
        .bind(max_uses)
        .bind(expires_at)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn delete_invite(pool: &PgPool, code: &str) -> Result<bool, ApiError> {
    Ok(sqlx::query("DELETE FROM invites WHERE code = $1")
        .bind(code)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

/// An invite that can still be used: (libraries, expires_at).
pub async fn usable_invite(
    pool: &PgPool,
    code: &str,
) -> Result<Option<(Option<Value>, DateTime<Utc>)>, ApiError> {
    let row: Option<(Option<Value>, DateTime<Utc>)> =
        sqlx::query_as("SELECT libraries, expires_at FROM invites WHERE code = $1 AND expires_at > now() AND uses < max_uses")
            .bind(code)
            .fetch_optional(pool)
            .await?;
    Ok(row.map(|(l, e)| (l.filter(|v| !v.is_null()), e)))
}

/// Create the user and profile and count the use, atomically. `None` when the invite ran out meanwhile.
pub async fn redeem_invite(
    pool: &PgPool,
    code: &str,
    name: &str,
    hash: &str,
) -> Result<Option<(i64, i64)>, ApiError> {
    let mut tx = pool.begin().await?;
    let row: Option<(Option<Value>,)> =
        sqlx::query_as("SELECT libraries FROM invites WHERE code = $1 AND expires_at > now() AND uses < max_uses FOR UPDATE")
            .bind(code)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((libraries,)) = row else {
        return Ok(None);
    };
    let permissions = json!({ "admin": false, "libraries": libraries.filter(|v| !v.is_null()) });
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO users (name, password_hash, permissions) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(name)
    .bind(hash)
    .bind(&permissions)
    .fetch_one(&mut *tx)
    .await
    .map_err(unique_as_conflict("that username is taken"))?;
    let profile: i64 =
        sqlx::query_scalar("INSERT INTO profiles (user_id, name) VALUES ($1, $2) RETURNING id")
            .bind(id)
            .bind(name)
            .fetch_one(&mut *tx)
            .await?;
    sqlx::query("UPDATE invites SET uses = uses + 1 WHERE code = $1")
        .bind(code)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Some((id, profile)))
}

// ---- settings -----------------------------------------------------------------------------

pub async fn settings(pool: &PgPool) -> Result<Vec<(String, Value)>, ApiError> {
    Ok(sqlx::query_as("SELECT key, value FROM settings")
        .fetch_all(pool)
        .await?)
}

pub async fn set_setting(pool: &PgPool, key: &str, value: &Value) -> Result<(), ApiError> {
    sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = now()")
        .bind(key)
        .bind(value)
        .execute(pool)
        .await?;
    Ok(())
}

// ---- play history -------------------------------------------------------------------------

pub struct PlayStart<'a> {
    pub session_id: &'a str,
    pub user: i64,
    pub profile: i64,
    pub title: i64,
    pub title_name: &'a str,
    pub group_name: &'a str,
    pub kind: &'a str,
    pub duration_ms: Option<i64>,
    pub client: &'a str,
    pub ip: Option<&'a str>,
    pub method: &'a str,
}

/// Records a play and returns (history id, user name, profile name).
pub async fn history_start(
    pool: &PgPool,
    p: &PlayStart<'_>,
) -> Result<(i64, String, String), ApiError> {
    let names: Option<(String, String)> = sqlx::query_as(
        "SELECT u.name, p.name FROM profiles p JOIN users u ON u.id = p.user_id WHERE p.id = $1",
    )
    .bind(p.profile)
    .fetch_optional(pool)
    .await?;
    let (user_name, profile_name) = names.unwrap_or_default();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO play_history (session_id, user_id, profile_id, title_id, user_name, profile_name, title_name, group_name, kind,
                                   started_at, ended_at, duration_ms, client, ip, method)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, now(), now(), $10, $11, $12, $13) RETURNING id",
    )
    .bind(p.session_id)
    .bind(p.user)
    .bind(p.profile)
    .bind(p.title)
    .bind(&user_name)
    .bind(&profile_name)
    .bind(p.title_name)
    .bind(p.group_name)
    .bind(p.kind)
    .bind(p.duration_ms)
    .bind(p.client)
    .bind(p.ip)
    .bind(p.method)
    .fetch_one(pool)
    .await?;
    Ok((id, user_name, profile_name))
}

pub async fn history_progress(pool: &PgPool, id: i64, position_ms: i64) -> Result<(), ApiError> {
    sqlx::query("UPDATE play_history SET ended_at = now(), position_ms = $2 WHERE id = $1")
        .bind(id)
        .bind(position_ms.max(0))
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn history_method(pool: &PgPool, id: i64, method: &str) -> Result<(), ApiError> {
    sqlx::query("UPDATE play_history SET method = $2 WHERE id = $1")
        .bind(id)
        .bind(method)
        .execute(pool)
        .await?;
    Ok(())
}

pub struct HistoryRow {
    pub id: i64,
    pub user: String,
    pub profile: String,
    pub title: String,
    pub group: String,
    pub kind: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    pub position_ms: i64,
    pub duration_ms: Option<i64>,
    pub client: String,
    pub ip: Option<String>,
    pub method: String,
}

pub async fn history(
    pool: &PgPool,
    q: &str,
    user: Option<&str>,
    limit: i64,
    offset: i64,
) -> Result<Vec<HistoryRow>, ApiError> {
    type R = (
        i64,
        String,
        String,
        String,
        String,
        String,
        DateTime<Utc>,
        Option<DateTime<Utc>>,
        i64,
        Option<i64>,
        String,
        Option<String>,
        String,
    );
    let like = format!(
        "%{}%",
        q.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    );
    let rows: Vec<R> = sqlx::query_as(
        "SELECT id, user_name, profile_name, title_name, group_name, kind, started_at, ended_at, position_ms, duration_ms, client, ip, method
         FROM play_history
         WHERE ($1 = '' OR title_name ILIKE $2 OR user_name ILIKE $2 OR client ILIKE $2)
           AND ($3::text IS NULL OR user_name = $3)
         ORDER BY started_at DESC, id DESC LIMIT $4 OFFSET $5",
    )
    .bind(q)
    .bind(like)
    .bind(user)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(
                id,
                user,
                profile,
                title,
                group,
                kind,
                started_at,
                ended_at,
                position_ms,
                duration_ms,
                client,
                ip,
                method,
            )| HistoryRow {
                id,
                user,
                profile,
                title,
                group,
                kind,
                started_at,
                ended_at,
                position_ms,
                duration_ms,
                client,
                ip,
                method,
            },
        )
        .collect())
}

pub struct Stats {
    pub per_day: Vec<(NaiveDate, i64, f64)>,
    pub top_titles: Vec<(String, String, i64, i64)>,
    pub per_user: Vec<(String, i64, f64, Option<DateTime<Utc>>)>,
    pub by_client: Vec<(String, i64)>,
    pub by_method: Vec<(String, i64)>,
    pub plays: i64,
    pub minutes: f64,
    pub users: i64,
}

const MINUTES: &str = "extract(epoch FROM (coalesce(ended_at, started_at) - started_at)) / 60.0";

pub async fn stats(pool: &PgPool, days: i32) -> Result<Stats, ApiError> {
    let w = "started_at >= date_trunc('day', now()) - ($1::int - 1) * interval '1 day'";
    let per_day: Vec<(NaiveDate, i64, f64)> = sqlx::query_as(&format!(
        "SELECT date_trunc('day', started_at)::date, count(*), coalesce(sum({MINUTES}), 0)::float8 FROM play_history WHERE {w} GROUP BY 1 ORDER BY 1"
    ))
    .bind(days)
    .fetch_all(pool)
    .await?;
    let top_titles: Vec<(String, String, i64, i64)> = sqlx::query_as(&format!(
        "SELECT group_name, min(kind), count(*), count(DISTINCT user_name) FROM play_history WHERE {w}
         GROUP BY group_name ORDER BY count(*) DESC, group_name LIMIT 10"
    ))
    .bind(days)
    .fetch_all(pool)
    .await?;
    let per_user: Vec<(String, i64, f64, Option<DateTime<Utc>>)> = sqlx::query_as(&format!(
        "SELECT user_name, count(*), coalesce(sum({MINUTES}), 0)::float8, max(started_at) FROM play_history WHERE {w}
         GROUP BY user_name ORDER BY count(*) DESC, user_name"
    ))
    .bind(days)
    .fetch_all(pool)
    .await?;
    let by_client: Vec<(String, i64)> = sqlx::query_as(&format!(
        "SELECT CASE WHEN client = '' THEN 'Unknown' ELSE client END, count(*) FROM play_history WHERE {w} GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT 8"
    ))
    .bind(days)
    .fetch_all(pool)
    .await?;
    let by_method: Vec<(String, i64)> = sqlx::query_as(&format!(
        "SELECT method, count(*) FROM play_history WHERE {w} GROUP BY 1 ORDER BY 2 DESC"
    ))
    .bind(days)
    .fetch_all(pool)
    .await?;
    let plays = per_day.iter().map(|d| d.1).sum();
    let minutes = per_day.iter().map(|d| d.2).sum();
    let users = per_user.len() as i64;
    Ok(Stats {
        per_day,
        top_titles,
        per_user,
        by_client,
        by_method,
        plays,
        minutes,
        users,
    })
}

pub async fn recent_additions(pool: &PgPool, limit: i64) -> Result<Vec<Value>, ApiError> {
    type AdditionRow = (
        i64,
        String,
        String,
        Option<i32>,
        Option<String>,
        DateTime<Utc>,
    );
    let rows: Vec<AdditionRow> = sqlx::query_as(
        "SELECT t.id, t.kind, t.name, t.year, l.name, t.added_at FROM titles t LEFT JOIN libraries l ON l.id = t.library_id
         WHERE t.kind IN ('movie', 'show') ORDER BY t.added_at DESC, t.id DESC LIMIT $1",
    )
    .bind(limit)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, kind, title, year, library, added)| json!({ "id": id.to_string(), "kind": kind, "title": title, "year": year, "library": library, "addedAt": added }))
        .collect())
}

pub async fn cache_totals(pool: &PgPool) -> Result<(i64, i64), ApiError> {
    Ok(
        sqlx::query_as("SELECT count(*), coalesce(sum(bytes), 0)::bigint FROM index_entries")
            .fetch_one(pool)
            .await?,
    )
}

pub async fn db_version(pool: &PgPool) -> Result<String, ApiError> {
    Ok(sqlx::query_scalar("SELECT version()")
        .fetch_one(pool)
        .await?)
}

// ---- library access (client API) ------------------------------------------------------------

/// Library a title belongs to: its own, or its season's or show's.
pub async fn title_library(pool: &PgPool, title: i64) -> Result<Option<Option<i64>>, ApiError> {
    let row: Option<(Option<i64>,)> = sqlx::query_as(
        "SELECT coalesce(t.library_id, s.library_id, sh.library_id) FROM titles t
         LEFT JOIN titles s ON s.id = t.parent_id LEFT JOIN titles sh ON sh.id = s.parent_id WHERE t.id = $1",
    )
    .bind(title)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| r.0))
}

/// The ids that belong to one of `libraries`, in the order given.
pub async fn ids_in_libraries(
    pool: &PgPool,
    ids: &[i64],
    libraries: &[i64],
) -> Result<Vec<i64>, ApiError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let ok: Vec<i64> = sqlx::query_scalar(
        "SELECT t.id FROM titles t LEFT JOIN titles s ON s.id = t.parent_id LEFT JOIN titles sh ON sh.id = s.parent_id
         WHERE t.id = ANY($1) AND coalesce(t.library_id, s.library_id, sh.library_id) = ANY($2)",
    )
    .bind(ids)
    .bind(libraries)
    .fetch_all(pool)
    .await?;
    let ok: std::collections::HashSet<i64> = ok.into_iter().collect();
    Ok(ids.iter().copied().filter(|i| ok.contains(i)).collect())
}
