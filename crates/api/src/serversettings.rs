//! Server settings in the admin panel: every key of `tachyon.toml` except the few the server needs
//! before the database is reachable (`database_url`, `listen`, `token_key`, the data and cache
//! folders, `web_dir`) and the structured lists (`[[sources]]`, `[[tuners]]`, ...), which have
//! pages of their own.
//!
//! How values flow:
//! - The `settings` table is what the server runs with and what history and undo use. A value
//!   saved there wins over the file.
//! - Saving in the panel also writes the value into `tachyon.toml` (comments and layout stay, the
//!   write is atomic), so the file shows what the server runs with. If the file cannot be written
//!   the save still succeeds in the database and the answer says why.
//! - Before a change is written, the file's previous version is copied into a backups folder next
//!   to it, as often as the admin chose (every change, hourly, daily, weekly) and for as long as
//!   they chose; the newest copy is always kept.
//! - On the first start after this was added, what the file says is copied into the table once
//!   (values already there win).
//! - Every change is recorded (who, when, old, new). Secrets are recorded as "changed" only.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use axum::extract::{Path as UrlPath, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Duration, NaiveDateTime, TimeZone, Utc};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use tachyon_catalog::Catalog;
use toml_edit::{DocumentMut, Item, TableLike};

use crate::admin::{check_key, defs, validate_setting, AdminAuthed, Def, Ty};
use crate::admin_queries as aq;
use crate::{ApiError, ApiState};

/// Set once the file's values have been copied into the table.
pub const IMPORT_MARKER: &str = "settings_file_imported";

// ---- what each setting is: its section on the page, its key in the file, its unit ------------

/// The key of a setting in `tachyon.toml` (dots mean a table), for the ones the file knows.
pub fn file_key(key: &str) -> Option<&'static str> {
    Some(match key {
        "media_enabled" => "media.enabled",
        "media_tag_workers" => "media.tag_workers",
        "media_files_per_minute" => "media.files_per_minute",
        "media_read_budget_mb" => "media.read_budget_mb",
        "media_online_lookups" => "media.online_lookups",
        "update_check_enabled" => "update_check",
        "segment_mb" => "segment_mb",
        "prefetch_segments" => "prefetch_segments",
        "parallel_per_stream" => "parallel_per_stream",
        "start_chunk_mb" => "start_chunk_mb",
        "start_chunk_seconds" => "start_chunk_seconds",
        "auto_index" => "auto_index",
        "index_workers" => "index_workers",
        "reconcile_hours" => "reconcile_hours",
        "probe_per_minute" => "probe_per_minute",
        "trickplay_per_hour" => "trickplay_per_hour",
        "posters_per_hour" => "posters_per_hour",
        "markers_per_hour" => "markers_per_hour",
        "loudness_per_hour" => "loudness_per_hour",
        "guide_refresh_hours" => "guide_refresh_hours",
        "dvr_pad_before_secs" => "dvr_pad_before_secs",
        "dvr_pad_after_secs" => "dvr_pad_after_secs",
        "recording_container" => "recording_container",
        "metadata_language" => "metadata_language",
        "metadata_country" => "metadata_country",
        "anilist" => "anilist",
        "tmdb_api_key" => "tmdb_api_key",
        "omdb_api_key" => "omdb_api_key",
        "fanart_api_key" => "fanart_api_key",
        "token_days" => "token_days",
        "network_discovery" => "network_discovery",
        "jellyfin_discovery" => "jellyfin_discovery",
        "jellyfin_public_url" => "jellyfin_public_url",
        "public_url" => "public_url",
        "remote_max_bitrate_kbps" => "remote_max_bitrate_kbps",
        "server_name" => "server_name",
        "ffmpeg_path" => "ffmpeg_path",
        "ffprobe_path" => "ffprobe_path",
        "hwaccel" => "hwaccel",
        "hwaccel_device" => "hwaccel_device",
        "max_transcodes" => "max_transcodes",
        "prefer_workers" => "prefer_workers",
        "auto_step_down" => "auto_step_down",
        "worker_dead_secs" => "worker_dead_secs",
        "worker_stall_secs" => "worker_stall_secs",
        "worker_key" => "worker_key",
        "ingest_key" => "ingest_key",
        "trusted_proxies" => "trusted_proxies",
        "plex_url" => "plex_url",
        "plex_token" => "plex_token",
        "channels_width" => "channels_width",
        "channels_height" => "channels_height",
        "channels_fps" => "channels_fps",
        "channels_copy" => "channels_copy",
        _ => return None,
    })
}

/// The group a setting is shown under on the Server settings page.
pub fn section(key: &str) -> &'static str {
    match key {
        "transcode_enabled"
        | "transcode_max_sessions"
        | "transcode_max_bitrate_kbps"
        | "transcode_hw_accel"
        | "transcode_threads"
        | "pause_limit_minutes"
        | "cast_app_id"
        | "remote_max_bitrate_kbps"
        | "download_transcodes"
        | "download_cache_gb"
        | "ffmpeg_path"
        | "ffprobe_path"
        | "hwaccel"
        | "hwaccel_device"
        | "max_transcodes"
        | "prefer_workers"
        | "auto_step_down"
        | "worker_dead_secs"
        | "worker_stall_secs" => "playback",
        "segment_mb"
        | "prefetch_segments"
        | "parallel_per_stream"
        | "start_chunk_mb"
        | "start_chunk_seconds"
        | "auto_index"
        | "index_workers"
        | "reconcile_hours"
        | "plex_url" => "sources",
        "probe_per_minute"
        | "trickplay_per_hour"
        | "posters_per_hour"
        | "markers_per_hour"
        | "loudness_per_hour"
        | "media_enabled"
        | "media_tag_workers"
        | "media_files_per_minute"
        | "media_read_budget_mb"
        | "media_online_lookups"
        | "canary_enabled"
        | "canary_interval_minutes"
        | "backups_enabled"
        | "backups_keep"
        | "backups_dir" => "jobs",
        "config_backup_cadence" | "config_backup_keep" | "config_backup_keep_unit" => {
            "configbackup"
        }
        "guide_refresh_hours"
        | "dvr_pad_before_secs"
        | "dvr_pad_after_secs"
        | "recording_container"
        | "hide_dead_channels"
        | "channels_width"
        | "channels_height"
        | "channels_fps"
        | "channels_copy" => "livetv",
        "email_signin_enabled" | "email_relay_url" => "email",
        "token_days" | "ingest_key" | "worker_key" | "trusted_proxies" | "invites_enabled" => {
            "security"
        }
        "tidy_versions" | "metadata_language" | "metadata_country" | "anilist" | "tmdb_api_key"
        | "omdb_api_key" | "fanart_api_key" | "plex_token" => "library",
        _ => "general",
    }
}

/// The unit a number is in, for the page ("" when it has none).
pub fn unit(key: &str) -> &'static str {
    match key {
        "segment_mb" | "start_chunk_mb" | "media_read_budget_mb" => "MB",
        "download_cache_gb" => "GB",
        "transcode_max_bitrate_kbps" | "remote_max_bitrate_kbps" => "kbps",
        "pause_limit_minutes" | "canary_interval_minutes" => "minutes",
        "reconcile_hours" | "guide_refresh_hours" => "hours",
        "start_chunk_seconds"
        | "dvr_pad_before_secs"
        | "dvr_pad_after_secs"
        | "worker_dead_secs"
        | "worker_stall_secs" => "seconds",
        "token_days" | "backups_keep" => "days",
        "trickplay_per_hour" | "posters_per_hour" | "markers_per_hour" | "loudness_per_hour" => {
            "per hour"
        }
        "probe_per_minute" | "media_files_per_minute" => "per minute",
        "channels_width" | "channels_height" => "pixels",
        "channels_fps" => "frames per second",
        "prefetch_segments" => "segments",
        "parallel_per_stream" => "connections",
        _ => "",
    }
}

/// `tachyon.toml` keys that stay in the file: they are needed before the database can be reached
/// (or are lists with a page of their own). Shown read-only on the page.
pub const STARTUP_KEYS: [&str; 8] = [
    "database_url",
    "listen",
    "cache_dir",
    "token_key",
    "web_dir",
    "art_dir",
    "trickplay_dir",
    "transcode_dir",
];

// ---- the file: reading, and editing it with its comments kept --------------------------------

fn lookup<'a>(v: &'a toml::Value, path: &str) -> Option<&'a toml::Value> {
    path.split('.').try_fold(v, |v, p| v.get(p))
}

/// What a TOML file says for the settings the panel knows, checked like a save would be. A key
/// with a value the panel would refuse (out of range, wrong type) is left out and named in the
/// second part, so that the server keeps using the file's value for it as before.
pub fn file_values(file: &toml::Value) -> (BTreeMap<String, Value>, Vec<String>) {
    let mut out = BTreeMap::new();
    let mut skipped = Vec::new();
    for d in defs() {
        let Some(path) = file_key(d.key) else {
            continue;
        };
        let Some(v) = lookup(file, path) else {
            continue;
        };
        let Ok(json) = serde_json::to_value(v) else {
            skipped.push(d.key.to_owned());
            continue;
        };
        match validate_setting(&d, &json) {
            Ok(v) => {
                out.insert(d.key.to_owned(), v);
            }
            Err(_) => skipped.push(d.key.to_owned()),
        }
    }
    (out, skipped)
}

/// A TOML error without the file's text: its line can hold a secret.
fn toml_error(text: &str, span: Option<std::ops::Range<usize>>) -> String {
    match span {
        Some(s) => {
            let line = text[..s.start.min(text.len())].matches('\n').count() + 1;
            format!("it is not valid TOML (see line {line})")
        }
        None => "it is not valid TOML".into(),
    }
}

pub fn parse_file(text: &str) -> Result<toml::Value, String> {
    text.parse::<toml::Value>()
        .map_err(|e| toml_error(text, e.span()))
}

fn to_toml(v: &Value) -> Result<toml_edit::Value, String> {
    Ok(match v {
        Value::Bool(b) => toml_edit::Value::from(*b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => toml_edit::Value::from(i),
            None => toml_edit::Value::from(n.as_f64().ok_or("a number out of range")?),
        },
        Value::String(s) => toml_edit::Value::from(s.as_str()),
        Value::Array(a) => {
            let mut arr = toml_edit::Array::new();
            for i in a {
                arr.push(i.as_str().ok_or("a list of text values")?);
            }
            toml_edit::Value::from(arr)
        }
        _ => return Err("a value the file cannot hold".into()),
    })
}

/// Sets (or, with `None`, removes) one key in the document, keeping the comment on its line and
/// everything else as it was. A dotted key lives in a table, which is made when missing.
fn set_in_doc(doc: &mut DocumentMut, path: &str, v: Option<&Value>) -> Result<(), String> {
    let parts: Vec<&str> = path.split('.').collect();
    let (last, parents) = parts.split_last().ok_or("an empty key")?;
    let mut table: &mut dyn TableLike = doc.as_table_mut();
    for p in parents {
        if table.get(p).is_none() {
            if v.is_none() {
                return Ok(());
            }
            table.insert(p, Item::Table(toml_edit::Table::new()));
        }
        table = table
            .get_mut(p)
            .and_then(Item::as_table_like_mut)
            .ok_or_else(|| format!("{p} in the file is not a table"))?;
    }
    match v {
        None => {
            table.remove(last);
        }
        Some(v) => {
            let mut new = to_toml(v)?;
            match table.get_mut(last) {
                Some(item) => {
                    if let Some(old) = item.as_value() {
                        *new.decor_mut() = old.decor().clone();
                    }
                    *item = Item::Value(new);
                }
                None => {
                    table.insert(last, Item::Value(new));
                }
            }
        }
    }
    Ok(())
}

/// The file's text with these keys set or removed (`None` removes). Comments, layout and every
/// other key stay as they were.
pub fn edit_toml(text: &str, changes: &[(&str, Option<Value>)]) -> Result<String, String> {
    let mut doc = text
        .parse::<DocumentMut>()
        .map_err(|e| toml_error(text, e.span()))?;
    for (path, v) in changes {
        set_in_doc(&mut doc, path, v.as_ref())?;
    }
    Ok(doc.to_string())
}

/// A copy of the file's text that is safe to hand to a browser: passwords, keys, tokens and the
/// credentials in addresses are replaced.
pub fn redacted(text: &str) -> Result<String, String> {
    fn is_secret_name(k: &str) -> bool {
        let k = k.to_ascii_lowercase();
        ["password", "passwd", "secret", "token", "key", "creds"]
            .iter()
            .any(|w| k.contains(w))
    }
    fn clean(item: &mut Item, name: &str) {
        match item {
            Item::Value(v) => clean_value(v, name),
            Item::Table(t) => {
                for (k, i) in t.iter_mut() {
                    clean(i, k.get());
                }
            }
            Item::ArrayOfTables(a) => {
                for t in a.iter_mut() {
                    for (k, i) in t.iter_mut() {
                        clean(i, k.get());
                    }
                }
            }
            Item::None => {}
        }
    }
    fn clean_value(v: &mut toml_edit::Value, name: &str) {
        match v {
            toml_edit::Value::String(s) => {
                let text = s.value().clone();
                let new = if is_secret_name(name) {
                    "hidden".to_owned()
                } else if text.contains("://") {
                    crate::admin::redact_url(&text)
                } else {
                    return;
                };
                let decor = s.decor().clone();
                let mut nv = toml_edit::Value::from(new);
                *nv.decor_mut() = decor;
                *v = nv;
            }
            toml_edit::Value::Array(a) => {
                for i in a.iter_mut() {
                    clean_value(i, name);
                }
            }
            toml_edit::Value::InlineTable(t) => {
                for (k, i) in t.iter_mut() {
                    clean_value(i, k.get());
                }
            }
            _ => {}
        }
    }
    let mut doc = text
        .parse::<DocumentMut>()
        .map_err(|e| toml_error(text, e.span()))?;
    for (k, i) in doc.as_table_mut().iter_mut() {
        clean(i, k.get());
    }
    Ok(doc.to_string())
}

/// The file with every key the panel edits removed: what is left must not change by saving there
/// (used to tell whether restoring a backup changes anything only a restart can pick up).
fn startup_part(v: &toml::Value) -> toml::Value {
    fn remove(t: &mut toml::map::Map<String, toml::Value>, parts: &[&str]) {
        match parts {
            [] => {}
            [last] => {
                t.remove(*last);
            }
            [first, rest @ ..] => {
                if let Some(n) = t.get_mut(*first).and_then(toml::Value::as_table_mut) {
                    remove(n, rest);
                }
            }
        }
    }
    let mut v = v.clone();
    if let Some(t) = v.as_table_mut() {
        for d in defs() {
            if let Some(path) = file_key(d.key) {
                remove(t, &path.split('.').collect::<Vec<_>>());
            }
        }
    }
    v
}

// ---- backups of the file: when one is due, and which to delete -------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cadence {
    EveryChange,
    Hourly,
    Daily,
    Weekly,
}

impl Cadence {
    pub fn parse(s: &str) -> Self {
        match s {
            "change" => Cadence::EveryChange,
            "hourly" => Cadence::Hourly,
            "weekly" => Cadence::Weekly,
            _ => Cadence::Daily,
        }
    }
    fn every(self) -> Duration {
        match self {
            Cadence::EveryChange => Duration::zero(),
            Cadence::Hourly => Duration::hours(1),
            Cadence::Daily => Duration::days(1),
            Cadence::Weekly => Duration::days(7),
        }
    }
}

/// Is a backup due: at most one per period, the first one always.
pub fn backup_due(cadence: Cadence, last: Option<DateTime<Utc>>, now: DateTime<Utc>) -> bool {
    match last {
        None => true,
        Some(last) => now - last >= cadence.every(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeepUnit {
    Days,
    Weeks,
    Months,
}

impl KeepUnit {
    pub fn parse(s: &str) -> Self {
        match s {
            "weeks" => KeepUnit::Weeks,
            "months" => KeepUnit::Months,
            _ => KeepUnit::Days,
        }
    }
}

/// Which backups to delete: those older than `keep` days, weeks or months (a month is 30 days),
/// never the newest one, so there is always something to go back to.
pub fn backups_to_delete(
    backups: &[(String, DateTime<Utc>)],
    keep: u32,
    unit: KeepUnit,
    now: DateTime<Utc>,
) -> Vec<String> {
    let days = i64::from(keep.max(1))
        * match unit {
            KeepUnit::Days => 1,
            KeepUnit::Weeks => 7,
            KeepUnit::Months => 30,
        };
    let cutoff = now - Duration::days(days);
    let newest = backups.iter().map(|b| b.1).max();
    let mut kept_newest = false;
    let mut out = Vec::new();
    // newest first, so a tie for newest keeps exactly one
    let mut sorted: Vec<&(String, DateTime<Utc>)> = backups.iter().collect();
    sorted.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.cmp(&a.0)));
    for (name, at) in sorted {
        if Some(*at) == newest && !kept_newest {
            kept_newest = true;
            continue;
        }
        if *at < cutoff {
            out.push(name.clone());
        }
    }
    out
}

const STAMP: &str = "%Y%m%dT%H%M%SZ";

/// `tachyon.toml.bak-20261230T120201Z`.
pub fn backup_name(file_name: &str, at: DateTime<Utc>) -> String {
    format!("{file_name}.bak-{}", at.format(STAMP))
}

/// When a backup of `file_name` was made, from its name; `None` for any other name.
pub fn backup_time(file_name: &str, name: &str) -> Option<DateTime<Utc>> {
    let stamp = name.strip_prefix(file_name)?.strip_prefix(".bak-")?;
    let t = NaiveDateTime::parse_from_str(stamp, STAMP).ok()?;
    Some(Utc.from_utc_datetime(&t))
}

#[derive(Debug, Clone)]
pub struct BackupFile {
    pub name: String,
    pub at: DateTime<Utc>,
    pub bytes: u64,
}

/// The folder backups go in: next to the config file, so it has the same owner and the same
/// care taken of it.
pub fn backup_dir(config: &Path) -> PathBuf {
    config
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join("tachyon-config-backups")
}

fn file_name(config: &Path) -> String {
    config
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "tachyon.toml".into())
}

/// The backups there are, newest first.
pub fn list_backups(config: &Path) -> Vec<BackupFile> {
    let name = file_name(config);
    let Ok(rd) = std::fs::read_dir(backup_dir(config)) else {
        return Vec::new();
    };
    let mut out: Vec<BackupFile> = rd
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            let at = backup_time(&name, &n)?;
            Some(BackupFile {
                name: n,
                at,
                bytes: e.metadata().map(|m| m.len()).unwrap_or(0),
            })
        })
        .collect();
    out.sort_by(|a, b| b.at.cmp(&a.at).then(b.name.cmp(&a.name)));
    out
}

#[cfg(unix)]
fn mode_of(p: &Path) -> Option<u32> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .ok()
        .map(|m| m.permissions().mode() & 0o777)
}

/// Writes `text` to `path` through a temporary file in the same folder, so a reader sees the old
/// file or the new one, never half. The new file is no more open than `like` was.
fn write_atomic(path: &Path, text: &str, like: Option<&Path>) -> std::io::Result<()> {
    use std::io::Write;
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let tmp = dir.join(format!(".{}.tmp-{}", file_name(path), std::process::id()));
    let result = (|| {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(like.and_then(mode_of).unwrap_or(0o600));
        }
        let mut f = o.open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        #[cfg(unix)]
        if let Some(m) = like.and_then(mode_of) {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(m))?;
        }
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Copies the config file into the backups folder (as private as the file itself).
fn make_backup(config: &Path, text: &str, now: DateTime<Utc>) -> std::io::Result<String> {
    let dir = backup_dir(config);
    if !dir.exists() {
        let mut b = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            // read bits of the file become read and search bits of the folder
            let m = mode_of(config).unwrap_or(0o600);
            b.mode(m | ((m & 0o444) >> 2));
        }
        b.create(&dir)?;
    }
    let name = backup_name(&file_name(config), now);
    let target = dir.join(&name);
    if !target.exists() {
        write_atomic(&target, text, Some(config))?;
    }
    Ok(name)
}

fn prune_backups(config: &Path, keep: u32, unit: KeepUnit, now: DateTime<Utc>) {
    let list: Vec<(String, DateTime<Utc>)> = list_backups(config)
        .into_iter()
        .map(|b| (b.name, b.at))
        .collect();
    for n in backups_to_delete(&list, keep, unit, now) {
        let _ = std::fs::remove_file(backup_dir(config).join(n));
    }
}

#[derive(Debug, Clone)]
pub struct Policy {
    pub cadence: Cadence,
    pub keep: u32,
    pub unit: KeepUnit,
}

#[derive(Debug, Default, Clone)]
pub struct FileWrite {
    pub written: bool,
    pub backup: Option<String>,
    pub error: Option<String>,
}

impl FileWrite {
    fn json(&self) -> Value {
        json!({ "written": self.written, "backup": self.backup, "error": self.error })
    }
}

/// Writes the changes into the config file: backs the old file up first when one is due.
fn write_through(
    config: &Path,
    changes: &[(&str, Option<Value>)],
    policy: &Policy,
    now: DateTime<Utc>,
    force_backup: bool,
) -> FileWrite {
    let name = file_name(config);
    let fail = |why: String| FileWrite {
        error: Some(format!("could not write {name}: {why}")),
        ..Default::default()
    };
    let text = match std::fs::read_to_string(config) {
        Ok(t) => t,
        Err(e) => return fail(e.to_string()),
    };
    let new = match edit_toml(&text, changes) {
        Ok(t) => t,
        Err(e) => return fail(e),
    };
    if new == text {
        return FileWrite {
            written: true,
            ..Default::default()
        };
    }
    let last = list_backups(config).first().map(|b| b.at);
    let mut backup = None;
    if force_backup || backup_due(policy.cadence, last, now) {
        match make_backup(config, &text, now) {
            Ok(n) => backup = Some(n),
            Err(e) => return fail(format!("the backup folder is not writable ({e})")),
        }
    }
    if let Err(e) = write_atomic(config, &new, Some(config)) {
        return fail(e.to_string());
    }
    prune_backups(config, policy.keep, policy.unit, now);
    FileWrite {
        written: true,
        backup,
        error: None,
    }
}

// ---- the first start: file into table, once --------------------------------------------------

/// Copies what the config file says for the panel's settings into the `settings` table, once.
/// Values already in the table win, and an invalid value in the file is left to the file. Returns
/// how many values were copied (0 once it has run before).
pub async fn import_file_once(catalog: &Catalog, text: &str) -> Result<usize, String> {
    let done: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
        .bind(IMPORT_MARKER)
        .fetch_optional(catalog.pool())
        .await
        .map_err(|e| e.to_string())?;
    if done.is_some() {
        return Ok(0);
    }
    let file = parse_file(text)?;
    let (values, skipped) = file_values(&file);
    let mut tx = catalog.pool().begin().await.map_err(|e| e.to_string())?;
    let mut copied = 0;
    for (k, v) in &values {
        let r = sqlx::query(
            "INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT (key) DO NOTHING",
        )
        .bind(k)
        .bind(v)
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
        copied += r.rows_affected() as usize;
    }
    sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT (key) DO NOTHING")
        .bind(IMPORT_MARKER)
        .bind(json!({ "at": Utc::now().to_rfc3339(), "copied": copied, "skipped": skipped }))
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    if !skipped.is_empty() {
        tracing::warn!(keys = %skipped.join(", "), "tachyon.toml has values the admin panel would not accept; the file's value stays in use for them");
    }
    Ok(copied)
}

// ---- applying changes: table, history, file --------------------------------------------------

/// Where a value comes from when nothing is saved: the file, else the built-in default.
struct Snapshot {
    saved: BTreeMap<String, Value>,
    file: BTreeMap<String, Value>,
    file_secrets: Vec<String>,
}

fn load_file(st: &ApiState) -> (BTreeMap<String, Value>, Vec<String>) {
    let Some(path) = st.admin.hooks.config_path() else {
        return Default::default();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return Default::default();
    };
    let Ok(v) = text.parse::<toml::Value>() else {
        return Default::default();
    };
    let (values, _) = file_values(&v);
    let secrets = defs()
        .iter()
        .filter(|d| d.ty == Ty::Secret)
        .filter(|d| {
            file_key(d.key)
                .and_then(|p| lookup(&v, p))
                .and_then(toml::Value::as_str)
                .is_some_and(|s| !s.trim().is_empty())
        })
        .map(|d| d.key.to_owned())
        .collect();
    (values, secrets)
}

async fn snapshot(st: &ApiState) -> Result<Snapshot, ApiError> {
    let saved: BTreeMap<String, Value> =
        aq::settings(st.catalog.pool()).await?.into_iter().collect();
    let (file, file_secrets) = load_file(st);
    Ok(Snapshot {
        saved,
        file,
        file_secrets,
    })
}

impl Snapshot {
    /// What the server uses for a setting: saved, else the file's, else the default.
    fn effective(&self, d: &Def) -> Value {
        self.saved
            .get(d.key)
            .or_else(|| self.file.get(d.key))
            .cloned()
            .unwrap_or_else(|| d.default.clone())
    }

    fn policy(&self) -> Policy {
        let text = |k: &str, dflt: &str| {
            self.saved
                .get(k)
                .and_then(Value::as_str)
                .unwrap_or(dflt)
                .to_owned()
        };
        Policy {
            cadence: Cadence::parse(&text("config_backup_cadence", "daily")),
            keep: self
                .saved
                .get("config_backup_keep")
                .and_then(Value::as_u64)
                .unwrap_or(30) as u32,
            unit: KeepUnit::parse(&text("config_backup_keep_unit", "days")),
        }
    }
}

#[derive(Clone)]
pub enum Target {
    Set(Value),
    Reset,
}

#[derive(Default)]
struct Outcome {
    changed: Vec<&'static str>,
    restart: Vec<&'static str>,
    unchecked: Vec<&'static str>,
    file: FileWrite,
}

struct Who {
    id: i64,
    name: String,
}

async fn who(st: &ApiState, a: &AdminAuthed) -> Who {
    let name: Option<String> = sqlx::query_scalar("SELECT name FROM users WHERE id = $1")
        .bind(a.0.user)
        .fetch_optional(st.catalog.pool())
        .await
        .ok()
        .flatten();
    Who {
        id: a.0.user,
        name: name.unwrap_or_else(|| "an admin".into()),
    }
}

/// Saves each change in the table, records it in the history, tells the running server about the
/// ones that apply at once and writes them into the config file (when `to_file`).
async fn apply(
    st: &ApiState,
    by: &Who,
    action: &str,
    changes: Vec<(&'static str, Target)>,
    to_file: bool,
) -> Result<Outcome, ApiError> {
    let all = defs();
    let snap = snapshot(st).await?;
    let mut out = Outcome::default();
    let mut file_changes: Vec<(&'static str, Option<Value>)> = Vec::new();
    for (key, target) in changes {
        let Some(d) = all.iter().find(|d| d.key == key) else {
            continue;
        };
        let secret = d.ty == Ty::Secret;
        let old = snap.effective(d);
        let (new, file_value, delete_row) = match target {
            Target::Set(v) if secret && v.as_str().is_some_and(str::is_empty) => {
                (Value::String(String::new()), None, true)
            }
            Target::Set(v) => {
                let file_v = if v.is_null() { None } else { Some(v.clone()) };
                (v, file_v, false)
            }
            Target::Reset if secret => (Value::String(String::new()), None, true),
            Target::Reset => (d.default.clone(), None, file_key(d.key).is_none()),
        };
        if delete_row {
            sqlx::query("DELETE FROM settings WHERE key = $1")
                .bind(d.key)
                .execute(st.catalog.pool())
                .await?;
        } else {
            if secret {
                let key_text = new.as_str().unwrap_or("");
                match check_key(d.key, key_text).await {
                    Err(e) => return Err(ApiError::bad_request(&format!("That key {e}."))),
                    Ok(false) if matches!(d.key, "tmdb_api_key" | "omdb_api_key") => {
                        out.unchecked.push(d.key)
                    }
                    Ok(_) => {}
                }
            }
            aq::set_setting(st.catalog.pool(), d.key, &new).await?;
        }
        if !secret {
            st.admin.hooks.setting_changed(d.key, &new);
        }
        if secret || old != new {
            sqlx::query(
                "INSERT INTO settings_history (user_id, user_name, key, old_value, new_value, secret, action)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)",
            )
            .bind(by.id)
            .bind(&by.name)
            .bind(d.key)
            .bind(if secret { None } else { Some(&old) })
            .bind(if secret { None } else { Some(&new) })
            .bind(secret)
            .bind(action)
            .execute(st.catalog.pool())
            .await?;
        }
        if secret || old != new {
            out.changed.push(d.key);
            if d.restart {
                out.restart.push(d.key);
            }
        }
        if let Some(path) = file_key(d.key) {
            file_changes.push((path, file_value));
        }
    }
    if to_file && !file_changes.is_empty() {
        out.file = write_file(st, &snap, file_changes).await;
        if let Some(e) = &out.file.error {
            tracing::warn!(keys = %out.changed.join(", "), "{e}");
        }
    }
    Ok(out)
}

async fn write_file(
    st: &ApiState,
    snap: &Snapshot,
    changes: Vec<(&'static str, Option<Value>)>,
) -> FileWrite {
    let Some(path) = st.admin.hooks.config_path() else {
        return FileWrite::default();
    };
    let policy = snap.policy();
    let now = Utc::now();
    tokio::task::spawn_blocking(move || write_through(&path, &changes, &policy, now, false))
        .await
        .unwrap_or_else(|_| FileWrite {
            error: Some("could not write tachyon.toml: the write was interrupted".into()),
            ..Default::default()
        })
}

// ---- GET and PUT /admin/settings, DELETE /admin/settings/:key --------------------------------

fn item(d: &Def, snap: &Snapshot, pending: &[&str]) -> Value {
    let saved_row = snap.saved.get(d.key);
    let in_file = file_key(d.key);
    let mut v = json!({
        "key": d.key, "label": d.label, "group": d.group, "section": section(d.key), "type": d.ty,
        "description": d.description, "restart": d.restart, "min": d.min, "max": d.max,
        "options": d.options, "nullable": d.nullable, "unit": unit(d.key),
        "fileKey": in_file, "default": d.default,
        "restartPending": pending.contains(&d.key),
    });
    let m = v.as_object_mut().expect("object");
    if d.ty == Ty::Secret {
        // Never the key itself, nor any part of it: only whether one is in use.
        let in_file_set = snap.file_secrets.iter().any(|k| k == d.key);
        let saved = saved_row.is_some_and(|s| s.as_str().is_some_and(|s| !s.is_empty()));
        m.insert("value".into(), json!(""));
        m.insert("default".into(), json!(""));
        m.insert("saved".into(), json!(saved));
        m.insert("isSet".into(), json!(saved || in_file_set));
        m.insert(
            "fileValue".into(),
            if in_file_set {
                json!("set")
            } else {
                Value::Null
            },
        );
    } else {
        m.insert("value".into(), snap.effective(d));
        m.insert(
            "saved".into(),
            json!(saved_row.is_some_and(|s| *s != d.default)),
        );
        m.insert(
            "fileValue".into(),
            snap.file.get(d.key).cloned().unwrap_or(Value::Null),
        );
    }
    v
}

/// The restart-needing settings whose saved value is not the one the running server started with.
fn restart_pending(st: &ApiState, snap: &Snapshot) -> Vec<&'static str> {
    let Some(boot) = st.admin.hooks.boot_settings() else {
        return Vec::new();
    };
    // the file as it was when the server started, for the keys that were not saved then
    let started: BTreeMap<String, Value> = st
        .admin
        .hooks
        .config_info()
        .into_iter()
        .filter(|c| !c.value.is_null())
        .map(|c| (c.key, c.value))
        .collect();
    defs()
        .into_iter()
        .filter(|d| d.restart)
        .filter(|d| {
            let now = snap.saved.get(d.key);
            let then = boot.get(d.key);
            if d.ty == Ty::Secret {
                return now != then;
            }
            let at_start = then
                .or_else(|| started.get(d.key))
                .cloned()
                .unwrap_or_else(|| d.default.clone());
            snap.effective(d) != at_start
        })
        .map(|d| d.key)
        .collect()
}

pub(crate) async fn get_settings(
    State(st): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    let snap = snapshot(&st).await?;
    let pending = restart_pending(&st, &snap);
    let items: Vec<Value> = defs().iter().map(|d| item(d, &snap, &pending)).collect();
    let path = st.admin.hooks.config_path();
    let file = path.as_ref().map(|p| {
        let name = file_name(p);
        let writable = std::fs::OpenOptions::new().append(true).open(p).is_ok();
        json!({
            "name": name,
            "writable": writable,
            "note": if writable { Value::Null } else { json!(format!("could not write {name}: it is not writable here. Changes are kept in the database only.")) },
            "backupFolder": backup_dir(p).file_name().map(|n| n.to_string_lossy().into_owned()),
        })
    });
    Ok(Json(json!({
        "settings": items,
        "config": st.admin.hooks.config_info(),
        "remote": { "listen": st.admin.hooks.listen(), "publicUrl": snap.saved.get("public_url").cloned().unwrap_or(json!("")), "enabled": snap.saved.get("remote_access_enabled").cloned().unwrap_or(json!(false)) },
        "restartPending": pending,
        "canRestart": st.admin.hooks.can_restart(),
        "configFile": file,
        "startupKeys": STARTUP_KEYS,
    })))
}

pub(crate) async fn put_settings(
    State(st): State<ApiState>,
    a: AdminAuthed,
    Json(b): Json<Map<String, Value>>,
) -> Result<Json<Value>, ApiError> {
    let all = defs();
    let mut ok = Vec::new();
    let mut problems = Vec::new();
    for (k, v) in &b {
        match all.iter().find(|d| d.key == k) {
            None => problems.push(format!("{k} is not a setting")),
            Some(d) => match validate_setting(d, v) {
                Ok(v) => ok.push((d.key, Target::Set(v))),
                Err(e) => problems.push(format!("{} {e}", d.label)),
            },
        }
    }
    if !problems.is_empty() {
        return Err(ApiError::bad_request(&problems.join("; ")));
    }
    let by = who(&st, &a).await;
    let out = apply(&st, &by, "change", ok, true).await?;
    Ok(Json(answer(&st, &out)))
}

fn answer(st: &ApiState, out: &Outcome) -> Value {
    json!({
        "saved": out.changed,
        "restartRequired": out.restart,
        "unchecked": out.unchecked,
        "canRestart": st.admin.hooks.can_restart(),
        "file": out.file.json(),
    })
}

/// `DELETE /admin/settings/:key`: back to the built-in default (and out of the config file).
pub(crate) async fn reset_setting(
    State(st): State<ApiState>,
    a: AdminAuthed,
    UrlPath(key): UrlPath<String>,
) -> Result<Json<Value>, ApiError> {
    let Some(d) = defs().into_iter().find(|d| d.key == key) else {
        return Err(ApiError::not_found("That is not a setting."));
    };
    let by = who(&st, &a).await;
    let out = apply(&st, &by, "reset", vec![(d.key, Target::Reset)], true).await?;
    let mut v = answer(&st, &out);
    v["reset"] = json!(d.key);
    v["value"] = if d.ty == Ty::Secret {
        json!("")
    } else {
        d.default.clone()
    };
    Ok(Json(v))
}

// ---- history and undo --------------------------------------------------------------------------

#[derive(Deserialize)]
struct HistoryQuery {
    key: Option<String>,
    limit: Option<i64>,
}

type HistoryRow = (
    i64,
    DateTime<Utc>,
    String,
    String,
    Option<Value>,
    Option<Value>,
    bool,
    String,
);

fn history_json(r: HistoryRow) -> Value {
    let label = defs()
        .iter()
        .find(|d| d.key == r.3)
        .map(|d| d.label)
        .unwrap_or("");
    json!({
        "id": r.0, "at": r.1, "by": r.2, "key": r.3, "label": label,
        // Secrets are only ever "changed": no value is stored.
        "secret": r.6, "old": if r.6 { Value::Null } else { r.4.unwrap_or(Value::Null) },
        "new": if r.6 { Value::Null } else { r.5.unwrap_or(Value::Null) },
        "action": r.7, "canUndo": !r.6 && file_or_db_key(&r.3),
    })
}

fn file_or_db_key(key: &str) -> bool {
    defs().iter().any(|d| d.key == key)
}

async fn history(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Query(q): Query<HistoryQuery>,
) -> Result<Json<Value>, ApiError> {
    let rows: Vec<HistoryRow> = sqlx::query_as(
        "SELECT id, at, user_name, key, old_value, new_value, secret, action FROM settings_history
         WHERE ($1::text IS NULL OR key = $1) ORDER BY id DESC LIMIT $2",
    )
    .bind(q.key)
    .bind(q.limit.unwrap_or(100).clamp(1, 500))
    .fetch_all(st.catalog.pool())
    .await?;
    Ok(Json(
        json!({ "history": rows.into_iter().map(history_json).collect::<Vec<_>>() }),
    ))
}

/// `POST /admin/settings/history/:id/undo`: put the setting back to the value it had before that
/// change. The undo is a history entry of its own.
async fn undo(
    State(st): State<ApiState>,
    a: AdminAuthed,
    UrlPath(id): UrlPath<i64>,
) -> Result<Json<Value>, ApiError> {
    let row: Option<(String, Option<Value>, bool)> =
        sqlx::query_as("SELECT key, old_value, secret FROM settings_history WHERE id = $1")
            .bind(id)
            .fetch_optional(st.catalog.pool())
            .await?;
    let Some((key, old, secret)) = row else {
        return Err(ApiError::not_found("That change is not in the history."));
    };
    if secret {
        return Err(ApiError::bad_request(
            "A key or password is never stored in the history, so it cannot be put back. Enter the one you want.",
        ));
    }
    let all = defs();
    let Some(d) = all.iter().find(|d| d.key == key) else {
        return Err(ApiError::bad_request("That setting no longer exists."));
    };
    let Some(old) = old else {
        return Err(ApiError::bad_request(
            "There is no earlier value to go back to.",
        ));
    };
    let v = validate_setting(d, &old).map_err(|e| {
        ApiError::bad_request(&format!(
            "The earlier value is no longer valid: {} {e}.",
            d.label
        ))
    })?;
    let by = who(&st, &a).await;
    let out = apply(&st, &by, "undo", vec![(d.key, Target::Set(v))], true).await?;
    Ok(Json(answer(&st, &out)))
}

// ---- backups of tachyon.toml -------------------------------------------------------------------

fn config_path(st: &ApiState) -> Result<PathBuf, ApiError> {
    st.admin
        .hooks
        .config_path()
        .ok_or_else(|| ApiError::conflict("This server does not know where its config file is."))
}

fn backup_json(b: &BackupFile) -> Value {
    json!({ "name": b.name, "at": b.at, "bytes": b.bytes })
}

async fn backups(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let path = config_path(&st)?;
    let snap = snapshot(&st).await?;
    let p = snap.policy();
    let list = tokio::task::spawn_blocking(move || list_backups(&path))
        .await
        .unwrap_or_default();
    Ok(Json(json!({
        "backups": list.iter().map(backup_json).collect::<Vec<_>>(),
        "cadence": snap.saved.get("config_backup_cadence").cloned().unwrap_or(json!("daily")),
        "keep": p.keep,
        "keepUnit": snap.saved.get("config_backup_keep_unit").cloned().unwrap_or(json!("days")),
    })))
}

/// `POST /admin/settings/backups`: back the file up now.
async fn backup_now(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let path = config_path(&st)?;
    let policy = snapshot(&st).await?.policy();
    let now = Utc::now();
    let r = tokio::task::spawn_blocking(move || -> Result<String, String> {
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("could not read {}: {e}", file_name(&path)))?;
        let n = make_backup(&path, &text, now)
            .map_err(|e| format!("could not back up {}: {e}", file_name(&path)))?;
        prune_backups(&path, policy.keep, policy.unit, now);
        Ok(n)
    })
    .await
    .map_err(|e| ApiError::internal(&e.to_string()))?;
    match r {
        Ok(n) => Ok(Json(json!({ "backup": n }))),
        Err(e) => Err(ApiError::conflict(&e)),
    }
}

fn checked_backup(config: &Path, name: &str) -> Result<PathBuf, ApiError> {
    if backup_time(&file_name(config), name).is_none() {
        return Err(ApiError::not_found("There is no such backup."));
    }
    let p = backup_dir(config).join(name);
    if !p.is_file() {
        return Err(ApiError::not_found("There is no such backup."));
    }
    Ok(p)
}

/// `GET /admin/settings/backups/:name`: the backup to download, with passwords, keys, tokens and
/// the credentials in addresses hidden (the copy on the server keeps them, for a restore).
async fn download(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    UrlPath(name): UrlPath<String>,
) -> Result<Response, ApiError> {
    let config = config_path(&st)?;
    let p = checked_backup(&config, &name)?;
    let text = tokio::fs::read_to_string(&p)
        .await
        .map_err(|_| ApiError::conflict("That backup could not be read."))?;
    let body = redacted(&text).map_err(|e| ApiError::conflict(&format!("That backup: {e}.")))?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}.txt\""),
            ),
        ],
        body,
    )
        .into_response())
}

/// `POST /admin/settings/backups/:name/restore`: the file goes back to that backup (the current
/// one is backed up first) and the settings it holds are applied in the database, each as a
/// history entry. A key the backup does not mention goes back to its default.
async fn restore(
    State(st): State<ApiState>,
    a: AdminAuthed,
    UrlPath(name): UrlPath<String>,
) -> Result<Json<Value>, ApiError> {
    let config = config_path(&st)?;
    let p = checked_backup(&config, &name)?;
    let text = tokio::fs::read_to_string(&p)
        .await
        .map_err(|_| ApiError::conflict("That backup could not be read."))?;
    let parsed = parse_file(&text)
        .map_err(|e| ApiError::bad_request(&format!("That backup cannot be restored: {e}.")))?;
    // validate everything before anything changes
    let all = defs();
    let mut changes = Vec::new();
    let mut problems = Vec::new();
    for d in &all {
        let Some(path) = file_key(d.key) else {
            continue;
        };
        match lookup(&parsed, path) {
            None => changes.push((d.key, Target::Reset)),
            Some(v) => match serde_json::to_value(v)
                .map_err(|e| e.to_string())
                .and_then(|j| validate_setting(d, &j))
            {
                Ok(v) => changes.push((d.key, Target::Set(v))),
                Err(e) => problems.push(format!("{} {e}", d.label)),
            },
        }
    }
    if !problems.is_empty() {
        return Err(ApiError::bad_request(&format!(
            "That backup cannot be restored: {}.",
            problems.join("; ")
        )));
    }
    let current = tokio::fs::read_to_string(&config).await.unwrap_or_default();
    let startup_changed = parse_file(&current)
        .map(|c| startup_part(&c) != startup_part(&parsed))
        .unwrap_or(true);
    let by = who(&st, &a).await;
    let mut out = apply(&st, &by, "restore", changes, false).await?;
    let snap = snapshot(&st).await?;
    let policy = snap.policy();
    let now = Utc::now();
    let (cfg2, text2, cur2) = (config.clone(), text.clone(), current.clone());
    out.file = tokio::task::spawn_blocking(move || {
        let fail = |why: String| FileWrite {
            error: Some(format!("could not write {}: {why}", file_name(&cfg2))),
            ..Default::default()
        };
        let backup = match make_backup(&cfg2, &cur2, now) {
            Ok(n) => Some(n),
            Err(e) => return fail(format!("the backup folder is not writable ({e})")),
        };
        if let Err(e) = write_atomic(&cfg2, &text2, Some(&cfg2)) {
            return fail(e.to_string());
        }
        prune_backups(&cfg2, policy.keep, policy.unit, now);
        FileWrite {
            written: true,
            backup,
            error: None,
        }
    })
    .await
    .unwrap_or_default();
    let mut v = answer(&st, &out);
    v["startupChanged"] = json!(startup_changed);
    Ok(Json(v))
}

// ---- restart now -------------------------------------------------------------------------------

/// `POST /admin/settings/restart`: restart so changes that need it apply. Nobody watching: at
/// once. Otherwise the apps are told, as for an update (they show "Tachyon is restarting"), and
/// the server restarts 30 seconds later.
async fn restart_now(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    if !st.admin.hooks.can_restart() {
        return Err(ApiError::conflict(
            "Tachyon is not running under systemd or Docker, so nothing would start it again. Restart it yourself.",
        ));
    }
    let watching = crate::updatepoll::watching_json(&st).await;
    if watching.get("watching").and_then(Value::as_bool) != Some(true) {
        st.admin
            .hooks
            .restart()
            .map_err(|e| ApiError::conflict(&e))?;
        return Ok(Json(json!({ "warned": false, "inSecs": 0 })));
    }
    let at = Utc::now().timestamp() + 30;
    let _ = tokio::fs::write(
        "restart-notice.json",
        json!({ "restartAt": at }).to_string(),
    )
    .await;
    let hooks = st.admin.hooks.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        let _ = hooks.restart();
    });
    Ok(Json(json!({ "warned": true, "inSecs": 30 })))
}

pub fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/settings", get(get_settings).put(put_settings))
        .route("/settings/history", get(history))
        .route("/settings/history/:id/undo", post(undo))
        .route("/settings/backups", get(backups).post(backup_now))
        .route("/settings/backups/:name", get(download))
        .route("/settings/backups/:name/restore", post(restore))
        .route("/settings/restart", post(restart_now))
        .route("/settings/:key", axum::routing::delete(reset_setting))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn a_backup_is_due_once_per_period() {
        let now = at("2026-12-30T12:00:00Z");
        assert!(
            backup_due(Cadence::Daily, None, now),
            "the first one always"
        );
        assert!(backup_due(Cadence::EveryChange, Some(now), now));
        assert!(!backup_due(
            Cadence::Hourly,
            Some(at("2026-12-30T11:30:00Z")),
            now
        ));
        assert!(backup_due(
            Cadence::Hourly,
            Some(at("2026-12-30T11:00:00Z")),
            now
        ));
        assert!(!backup_due(
            Cadence::Daily,
            Some(at("2026-12-29T13:00:00Z")),
            now
        ));
        assert!(backup_due(
            Cadence::Daily,
            Some(at("2026-12-29T12:00:00Z")),
            now
        ));
        assert!(!backup_due(
            Cadence::Weekly,
            Some(at("2026-12-24T12:00:01Z")),
            now
        ));
        assert!(backup_due(
            Cadence::Weekly,
            Some(at("2026-12-23T12:00:00Z")),
            now
        ));
        assert_eq!(Cadence::parse("change"), Cadence::EveryChange);
        assert_eq!(Cadence::parse("nonsense"), Cadence::Daily);
    }

    fn names(v: &[(&str, &str)]) -> Vec<(String, DateTime<Utc>)> {
        v.iter().map(|(n, t)| (n.to_string(), at(t))).collect()
    }

    #[test]
    fn old_backups_go_but_the_newest_stays() {
        let now = at("2026-12-30T12:00:00Z");
        let list = names(&[
            ("a", "2026-12-29T00:00:00Z"),
            ("b", "2026-12-01T00:00:00Z"),
            ("c", "2026-10-01T00:00:00Z"),
        ]);
        // keep 30 days: only the one from October goes
        assert_eq!(backups_to_delete(&list, 30, KeepUnit::Days, now), ["c"]);
        // keep 1 week: December 1st goes too
        let mut d = backups_to_delete(&list, 1, KeepUnit::Weeks, now);
        d.sort();
        assert_eq!(d, ["b", "c"]);
        // keep 4 months: nothing is that old
        assert!(backups_to_delete(&list, 4, KeepUnit::Months, now).is_empty());
        assert_eq!(backups_to_delete(&list, 2, KeepUnit::Months, now), ["c"]);
        // everything is old: the newest one is still kept
        let old = names(&[("x", "2020-01-01T00:00:00Z"), ("y", "2021-01-01T00:00:00Z")]);
        assert_eq!(backups_to_delete(&old, 1, KeepUnit::Days, now), ["x"]);
        // a tie for newest keeps exactly one
        let tie = names(&[("p", "2020-01-01T00:00:00Z"), ("q", "2020-01-01T00:00:00Z")]);
        assert_eq!(backups_to_delete(&tie, 1, KeepUnit::Days, now).len(), 1);
        assert!(backups_to_delete(&[], 1, KeepUnit::Days, now).is_empty());
    }

    #[test]
    fn backup_names_read_back() {
        let t = at("2026-12-30T12:02:01Z");
        let n = backup_name("tachyon.toml", t);
        assert_eq!(n, "tachyon.toml.bak-20261230T120201Z");
        assert_eq!(backup_time("tachyon.toml", &n), Some(t));
        for bad in [
            "tachyon.toml",
            "other.toml.bak-20261230T120201Z",
            "tachyon.toml.bak-x",
            "../tachyon.toml.bak-20261230T120201Z",
        ] {
            assert_eq!(backup_time("tachyon.toml", bad), None, "{bad}");
        }
    }

    #[test]
    fn editing_keeps_comments_and_other_keys() {
        let text =
            "# top\nsegment_mb = 8 # eight\nlisten = \"x\"\n\n[media]\n# c\nenabled = true\n";
        let out = edit_toml(
            text,
            &[
                ("segment_mb", Some(json!(16))),
                ("media.enabled", Some(json!(false))),
                ("media.tag_workers", Some(json!(3))),
                ("token_days", Some(json!(30))),
                ("trusted_proxies", Some(json!(["10.0.0.0/8"]))),
                ("auto_index", None),
            ],
        )
        .unwrap();
        assert!(
            out.contains("# top\nsegment_mb = 16 # eight\nlisten = \"x\""),
            "{out}"
        );
        assert!(out.contains("# c\nenabled = false"), "{out}");
        assert!(out.contains("tag_workers = 3"));
        assert!(out.contains("token_days = 30"));
        assert!(out.contains("trusted_proxies = [\"10.0.0.0/8\"]"));
        // a new root key stays above the tables, so it is not read as part of [media]
        let v: toml::Value = out.parse().unwrap();
        assert_eq!(v["token_days"].as_integer(), Some(30));
        assert_eq!(v["media"]["tag_workers"].as_integer(), Some(3));
        // removing what is not there changes nothing
        assert_eq!(
            edit_toml(text, &[("posters_per_hour", None), ("nope.sub", None)]).unwrap(),
            text
        );
        // a value that is a table in the file: a plain message, never the file's text
        let e = edit_toml("segment_mb = 8\n[[x\nsecret = \"hunter2\"", &[]).unwrap_err();
        assert!(!e.contains("hunter2") && e.contains("line"), "{e}");
    }

    #[test]
    fn an_inline_table_is_edited_in_place() {
        let out = edit_toml(
            "media = { enabled = true }\n",
            &[("media.enabled", Some(json!(false)))],
        )
        .unwrap();
        assert_eq!(out, "media = { enabled = false }\n");
    }

    #[test]
    fn the_file_is_read_like_a_save_would_be() {
        let v: toml::Value = "segment_mb = 16\nparallel_per_stream = 999\nposters_per_hour = 5\nreconcile_hours = 12\nrecording_container = \"ts\"\n[media]\nenabled = false\n".parse().unwrap();
        let (vals, skipped) = file_values(&v);
        assert_eq!(vals["segment_mb"], json!(16));
        assert_eq!(vals["media_enabled"], json!(false));
        assert_eq!(vals["recording_container"], json!("ts"));
        assert_eq!(vals["reconcile_hours"], json!(12.0));
        assert_eq!(skipped, ["parallel_per_stream"]);
        assert!(!vals.contains_key("parallel_per_stream"));
        assert!(
            !vals.contains_key("token_days"),
            "what the file does not say is not copied"
        );
    }

    #[test]
    fn a_download_hides_every_secret() {
        let text = "token_key = \"abc\"\ndatabase_url = \"postgres://u:pw@h/db\"\nsegment_mb = 8\n[[sources]]\nname = \"dav\"\npassword = \"p1\"\nbase_url = \"https://u:p2@dav.example.com/x?token=t3\"\n[ai]\napi_key = \"k4\"\nmodel = \"m\"\n";
        let out = redacted(text).unwrap();
        for s in ["abc", "pw@", "p1", "p2", "t3", "k4"] {
            assert!(!out.contains(s), "{s} in {out}");
        }
        for s in [
            "segment_mb = 8",
            "name = \"dav\"",
            "model = \"m\"",
            "dav.example.com/x",
        ] {
            assert!(out.contains(s), "{s} lost in {out}");
        }
    }

    #[test]
    fn only_the_startup_part_is_left_for_comparison() {
        let a: toml::Value = "listen = \"a\"\nsegment_mb = 8\n[media]\nenabled = true\n"
            .parse()
            .unwrap();
        let b: toml::Value = "listen = \"a\"\nsegment_mb = 99\n[media]\nenabled = false\n"
            .parse()
            .unwrap();
        let c: toml::Value = "listen = \"b\"\nsegment_mb = 8\n".parse().unwrap();
        assert_eq!(startup_part(&a), startup_part(&b));
        assert_ne!(startup_part(&a), startup_part(&c));
    }

    #[test]
    fn every_setting_has_a_home_on_the_page_and_a_file_key_is_valid() {
        for d in defs() {
            assert!(
                [
                    "general",
                    "playback",
                    "sources",
                    "jobs",
                    "livetv",
                    "email",
                    "security",
                    "library",
                    "configbackup"
                ]
                .contains(&section(d.key)),
                "{}",
                d.key
            );
            assert!(!d.description.is_empty() && !d.label.is_empty());
            // a default is a value the panel accepts (a blank number is automatic)
            if d.ty != Ty::Secret {
                assert!(
                    validate_setting(&d, &d.default).is_ok(),
                    "default of {}",
                    d.key
                );
            }
            if let Some(p) = file_key(d.key) {
                assert!(!p.is_empty() && !p.starts_with('.'));
            }
        }
        // two settings never write to the same key of the file
        let mut seen = std::collections::BTreeSet::new();
        for d in defs() {
            if let Some(p) = file_key(d.key) {
                assert!(seen.insert(p), "{p} written by two settings");
            }
        }
    }
}
