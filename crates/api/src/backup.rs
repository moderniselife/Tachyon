//! Backups of the database: users, watch history, requests, matches and settings, written once a
//! day as one compressed file that `psql` can read too. On unless `backups_enabled` is switched
//! off. The media itself is never part of it.
//!
//! A backup holds data, not the structure: Tachyon makes the tables itself. To put one back, stop
//! the server and run `tachyon -c tachyon.toml restore-backup <file>`.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use futures::StreamExt;
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::{Connection, PgPool};
use tachyon_catalog::Catalog;

use crate::admin::AdminAuthed;
use crate::{ApiError, ApiState};

/// Tables that fill themselves again: the TV guide and what was kept of other services' answers.
const LEFT_OUT: [&str; 4] = [
    "_sqlx_migrations",
    "tv_programmes",
    "external_cache",
    "tmdb_show_cache",
];
const EVERY: Duration = Duration::from_secs(24 * 3600);
/// A backup isn't started with less free space than this, or twice the last one.
const ROOM: u64 = 2 << 30;
const HEAD: &str = "-- Tachyon backup, schema ";

static RUNNING: AtomicBool = AtomicBool::new(false);
static LAST_ERROR: Mutex<Option<String>> = Mutex::new(None);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    pub name: String,
    pub bytes: u64,
    pub at: DateTime<Utc>,
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// The tables with their plain columns (not the calculated ones). Of a table in parts, the whole.
async fn tables(conn: &mut sqlx::PgConnection) -> Result<Vec<(String, Vec<String>)>> {
    Ok(sqlx::query_as(
        "SELECT c.relname::text, array_agg(a.attname::text ORDER BY a.attnum)
         FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
         JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped AND a.attgenerated = ''
         WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p') AND NOT c.relispartition AND c.relname <> ALL($1)
         GROUP BY c.relname ORDER BY c.relname",
    )
    .bind(LEFT_OUT.map(String::from).to_vec())
    .fetch_all(conn)
    .await?)
}

async fn schema(conn: &mut sqlx::PgConnection) -> Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT coalesce(max(version), 0) FROM _sqlx_migrations WHERE success")
            .fetch_one(conn)
            .await?,
    )
}

/// Writes the whole database to `file`, as it was at one moment.
pub async fn write(pool: &PgPool, file: &Path) -> Result<u64> {
    let partial = file.with_extension("partial");
    let r = write_to(pool, &partial).await;
    if r.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    r?;
    std::fs::rename(&partial, file)?;
    Ok(std::fs::metadata(file)?.len())
}

async fn write_to(pool: &PgPool, partial: &Path) -> Result<()> {
    // Compressing keeps a thread busy: not one that answers people
    let (tx, mut rx) = tokio::sync::mpsc::channel::<bytes::Bytes>(32);
    let path = partial.to_owned();
    let writer = tokio::task::spawn_blocking(move || -> Result<()> {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            // it holds password hashes and keys
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        let out = std::io::BufWriter::new(o.open(&path)?);
        let mut gz = flate2::write::GzEncoder::new(out, flate2::Compression::fast());
        while let Some(b) = rx.blocking_recv() {
            gz.write_all(&b)?;
        }
        gz.finish()?
            .into_inner()
            .map_err(|e| e.into_error())?
            .sync_all()?;
        Ok(())
    });
    let read = async {
        let mut conn = pool.acquire().await?;
        let mut db = conn.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *db)
            .await?;
        let say = |s: String| {
            let tx = tx.clone();
            async move { tx.send(s.into()).await.context("the disk stopped taking it") }
        };
        say(format!(
            "{HEAD}{}\n-- Put it back with: tachyon -c tachyon.toml restore-backup <this file>\nSET session_replication_role = replica;\n",
            schema(&mut db).await?
        ))
        .await?;
        for (table, columns) in tables(&mut db).await? {
            let cols = columns
                .iter()
                .map(|c| quoted(c))
                .collect::<Vec<_>>()
                .join(", ");
            let table = quoted(&table);
            say(format!("COPY {table} ({cols}) FROM stdin;\n")).await?;
            let sql = format!("COPY (SELECT {cols} FROM {table}) TO STDOUT");
            let mut rows = db.copy_out_raw(&sql).await?;
            while let Some(b) = rows.next().await {
                tx.send(b?).await.context("the disk stopped taking it")?;
            }
            drop(rows);
            say("\\.\n".into()).await?;
        }
        say("-- complete\n".into()).await?;
        anyhow::Ok(())
    }
    .await;
    drop(tx);
    // a full disk ends the reading too: what the writer says is the reason
    writer.await??;
    read
}

/// Replaces everything in the database with a backup. All or nothing.
pub async fn restore(pool: &PgPool, file: &Path) -> Result<usize> {
    let f = std::fs::File::open(file).with_context(|| format!("{}", file.display()))?;
    let mut lines = std::io::BufReader::new(flate2::read::GzDecoder::new(f));
    let mut line = Vec::new();
    lines.read_until(b'\n', &mut line)?;
    let made_by: i64 = std::str::from_utf8(&line)
        .ok()
        .and_then(|l| l.strip_prefix(HEAD)?.trim().parse().ok())
        .context("this isn't a Tachyon backup")?;
    let mut conn = pool.acquire().await?;
    let mut db = conn.begin().await?;
    let now = schema(&mut db).await?;
    if made_by > now {
        bail!("the backup is from a newer Tachyon (schema {made_by}, this one has {now}): update Tachyon first");
    }
    let known = tables(&mut db).await?;
    // Lets rows arrive before the ones they point to
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *db)
        .await
        .context("the database user has to be a superuser to restore")?;
    let all = known
        .iter()
        .map(|(t, _)| quoted(t))
        .collect::<Vec<_>>()
        .join(", ");
    sqlx::query(&format!("TRUNCATE {all} CASCADE"))
        .execute(&mut *db)
        .await?;
    let (mut done, mut complete) = (0, false);
    loop {
        line.clear();
        if lines.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        complete |= line == b"-- complete\n";
        let Some(copy) = std::str::from_utf8(&line)
            .ok()
            .filter(|l| l.starts_with("COPY "))
        else {
            continue;
        };
        let copy = copy.trim_end().trim_end_matches(';').to_owned();
        // a table a later version dropped has nowhere to go
        let there = known
            .iter()
            .any(|(t, _)| copy.starts_with(&format!("COPY {} (", quoted(t))));
        let mut into = if there {
            Some(db.copy_in_raw(&copy).await?)
        } else {
            None
        };
        let mut buf: Vec<u8> = Vec::with_capacity(1 << 20);
        loop {
            line.clear();
            if lines.read_until(b'\n', &mut line)? == 0 {
                bail!("the backup ends too early");
            }
            if line == b"\\.\n" {
                break;
            }
            buf.extend_from_slice(&line);
            if buf.len() > 1 << 20 {
                if let Some(c) = into.as_mut() {
                    c.send(std::mem::take(&mut buf)).await?;
                }
                buf.clear();
            }
        }
        if let Some(mut c) = into {
            if !buf.is_empty() {
                c.send(buf).await?;
            }
            c.finish().await.with_context(|| copy.clone())?;
            done += 1;
        }
    }
    if !complete {
        bail!("the backup ends too early");
    }
    // New rows get numbers after the ones that came back
    let sequences: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT s.seq, c.relname::text, a.attname::text FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
         JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped
         CROSS JOIN LATERAL (SELECT pg_get_serial_sequence(quote_ident(c.relname), a.attname) AS seq) s
         WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p') AND NOT c.relispartition AND s.seq IS NOT NULL",
    )
    .fetch_all(&mut *db)
    .await?;
    for (seq, table, column) in sequences {
        sqlx::query(&format!(
            "SELECT setval('{seq}', coalesce((SELECT max({}) FROM {}), 0) + 1, false)",
            quoted(&column),
            quoted(&table)
        ))
        .execute(&mut *db)
        .await?;
    }
    db.commit().await?;
    Ok(done)
}

/// The backups in `dir`, newest first.
pub fn list(dir: &Path) -> Vec<Backup> {
    let mut out: Vec<Backup> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            if !(name.starts_with("tachyon-") && name.ends_with(".sql.gz")) {
                return None;
            }
            let m = e.metadata().ok()?;
            Some(Backup {
                name,
                bytes: m.len(),
                at: m.modified().ok()?.into(),
            })
        })
        .collect();
    out.sort_by_key(|b| std::cmp::Reverse(b.at));
    out
}

/// Where they go: the folder that was set, else `backups` in the data folder.
pub async fn dir(catalog: &Catalog, data: &Path) -> PathBuf {
    match crate::admin::setting(catalog, "backups_dir").await.as_str() {
        Some(d) if !d.trim().is_empty() => PathBuf::from(d.trim()),
        _ => data.join("backups"),
    }
}

/// Makes a backup now and removes the oldest beyond the number to keep.
pub async fn run(catalog: &Catalog, data: &Path) -> Result<String> {
    if RUNNING.swap(true, Ordering::SeqCst) {
        bail!("a backup is already being made");
    }
    let r = make(catalog, data).await;
    RUNNING.store(false, Ordering::SeqCst);
    *LAST_ERROR.lock().unwrap() = r.as_ref().err().map(|e| format!("{e:#}"));
    r
}

async fn make(catalog: &Catalog, data: &Path) -> Result<String> {
    let dir = dir(catalog, data).await;
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("the folder {} can't be made", dir.display()))?;
    for old in std::fs::read_dir(&dir)?.flatten() {
        // cut short by a restart
        if old.path().extension().is_some_and(|x| x == "partial") {
            let _ = std::fs::remove_file(old.path());
        }
    }
    let need = list(&dir)
        .first()
        .map_or(0, |b| b.bytes.saturating_mul(2))
        .max(ROOM);
    if let Some(d) = crate::sysinfo::disk(&dir).filter(|d| d.free < need) {
        bail!(
            "only {} MB is free in {}, and a backup needs {} MB",
            d.free >> 20,
            dir.display(),
            need >> 20
        );
    }
    let name = format!("tachyon-{}.sql.gz", Utc::now().format("%Y-%m-%d-%H%M%S"));
    let bytes = write(catalog.pool(), &dir.join(&name)).await?;
    let keep = crate::admin::setting(catalog, "backups_keep")
        .await
        .as_u64()
        .unwrap_or(7)
        .max(1) as usize;
    for b in list(&dir).into_iter().skip(keep) {
        let _ = std::fs::remove_file(dir.join(b.name));
    }
    Ok(format!("{name}, {} MB", bytes.div_ceil(1 << 20)))
}

/// Whether one is due: none yet, or the newest is a day old.
async fn due(catalog: &Catalog, data: &Path) -> bool {
    let newest = list(&dir(catalog, data).await).first().map(|b| b.at);
    newest.is_none_or(|at| (Utc::now() - at).to_std().unwrap_or_default() >= EVERY)
}

/// Makes a backup a day while they are on. `report` is told what each one came to.
pub fn spawn(catalog: Catalog, data: PathBuf, report: impl Fn(String) + Send + 'static) {
    tokio::spawn(async move {
        // not in the middle of starting up
        tokio::time::sleep(Duration::from_secs(600)).await;
        loop {
            let on = crate::admin::setting(&catalog, "backups_enabled").await != json!(false);
            if on && due(&catalog, &data).await {
                match run(&catalog, &data).await {
                    Ok(made) => {
                        tracing::info!("database backup: {made}");
                        report(made);
                    }
                    Err(e) => {
                        tracing::error!("database backup failed: {e:#}");
                        report(format!("failed: {e:#}"));
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });
}

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new().route("/backups", get(show).post(now))
}

fn data_dir(st: &ApiState) -> Result<PathBuf, ApiError> {
    st.admin
        .hooks
        .cache_dir()
        .ok_or_else(|| ApiError::not_found("this server has no data folder"))
}

async fn show(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let dir = dir(&st.catalog, &data_dir(&st)?).await;
    Ok(Json(json!({
        "dir": dir.display().to_string(),
        "running": RUNNING.load(Ordering::SeqCst),
        "lastError": *LAST_ERROR.lock().unwrap(),
        "items": list(&dir),
    })))
}

/// Starts one; `GET` says when it is there.
async fn now(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    if RUNNING.load(Ordering::SeqCst) {
        return Err(ApiError::conflict("A backup is already being made"));
    }
    let (catalog, data) = (st.catalog.clone(), data_dir(&st)?);
    tokio::spawn(async move {
        if let Err(e) = run(&catalog, &data).await {
            tracing::error!("database backup failed: {e:#}");
        }
    });
    Ok(Json(json!({ "ok": true })))
}
