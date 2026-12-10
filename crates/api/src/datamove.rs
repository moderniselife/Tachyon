//! Moving Tachyon's data folder (`cache_dir`: open indexes, start chunks, artwork, trickplay,
//! downloads) to another disk without stopping anyone's playback.
//!
//! 1. Copy everything across in the background, a file at a time, pausing while someone is
//!    streaming so the disk is theirs.
//! 2. Wait until nobody has watched anything for three minutes.
//! 3. Copy what changed since, save the new folder as the `data_dir` setting (it goes over the
//!    config file's `cache_dir` at start) and restart, which takes a few seconds.
//!
//! The old folder stays where it was until the admin deletes it from the same page, so a move
//! can be undone by pointing the setting back.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use serde_json::{json, Value};
use sqlx::PgPool;

/// Saved setting: the data folder in use, over the config file's `cache_dir`.
pub const DATA_DIR: &str = "data_dir";
/// Saved setting: the folder a move left behind, until it is deleted.
pub const PREVIOUS: &str = "data_dir_previous";

/// Working folders not worth copying: they are rebuilt or emptied at start.
const SKIP: &[&str] = &["transcode", "live"];
/// Quiet time before the switch.
const IDLE_FOR: Duration = Duration::from_secs(180);

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Idle,
    Copying,
    Waiting,
    Switching,
    Done,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub phase: Phase,
    pub from: String,
    pub to: Option<String>,
    pub copied_bytes: u64,
    pub total_bytes: u64,
    pub files: u64,
    pub message: Option<String>,
}

pub struct DataMove {
    from: PathBuf,
    pool: PgPool,
    /// Whether anyone streamed within the given time.
    watched_within: Box<dyn Fn(Duration) -> bool + Send + Sync>,
    /// Starts the server again (exits under a supervisor).
    restart: Box<dyn Fn() -> Result<(), String> + Send + Sync>,
    /// Whether this process runs in a container, where a folder must be mounted to last.
    in_container: bool,
    status: Mutex<Status>,
    cancel: AtomicBool,
}

impl DataMove {
    pub fn new(
        from: PathBuf,
        pool: PgPool,
        watched_within: impl Fn(Duration) -> bool + Send + Sync + 'static,
        restart: impl Fn() -> Result<(), String> + Send + Sync + 'static,
    ) -> Arc<Self> {
        let status = Status {
            phase: Phase::Idle,
            from: from.display().to_string(),
            to: None,
            copied_bytes: 0,
            total_bytes: 0,
            files: 0,
            message: None,
        };
        Arc::new(Self {
            from,
            pool,
            watched_within: Box::new(watched_within),
            restart: Box::new(restart),
            in_container: Path::new("/.dockerenv").exists(),
            status: Mutex::new(status),
            cancel: AtomicBool::new(false),
        })
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    /// The page's view: where the data is, the disk it is on, a move in progress, and a folder
    /// an earlier move left behind.
    pub async fn overview(&self) -> Value {
        let from = self.from.clone();
        let disk = tokio::task::spawn_blocking(move || crate::sysinfo::disk(&from))
            .await
            .ok()
            .flatten();
        let previous = sqlx::query_scalar::<_, Value>("SELECT value FROM settings WHERE key = $1")
            .bind(PREVIOUS)
            .fetch_optional(&self.pool)
            .await
            .ok()
            .flatten()
            .and_then(|v| v.as_str().map(str::to_owned))
            .filter(|p| Path::new(p).exists() && Path::new(p) != self.from);
        json!({
            "dir": self.from.display().to_string(),
            "disk": disk.map(|d| json!({ "total": d.total, "free": d.free })),
            "move": self.status(),
            "previous": previous,
            "inContainer": self.in_container,
        })
    }

    /// Checks the target and starts copying in the background.
    pub fn start(self: &Arc<Self>, to: &str) -> Result<Status, String> {
        {
            let s = self.status.lock().unwrap();
            if matches!(s.phase, Phase::Copying | Phase::Waiting | Phase::Switching) {
                return Err("A move is already running.".into());
            }
        }
        let to = check_target(&self.from, Path::new(to.trim()), self.in_container)?;
        self.cancel.store(false, Ordering::SeqCst);
        *self.status.lock().unwrap() = Status {
            phase: Phase::Copying,
            from: self.from.display().to_string(),
            to: Some(to.display().to_string()),
            copied_bytes: 0,
            total_bytes: 0,
            files: 0,
            message: Some("Working out how much there is to copy".into()),
        };
        let me = self.clone();
        tokio::spawn(async move {
            if let Err(e) = me.run(&to).await {
                let mut s = me.status.lock().unwrap();
                if s.phase != Phase::Cancelled {
                    s.phase = Phase::Failed;
                    s.message = Some(e);
                }
            }
        });
        Ok(self.status())
    }

    pub fn cancel(&self) -> Status {
        let mut s = self.status.lock().unwrap();
        if matches!(s.phase, Phase::Copying | Phase::Waiting) {
            self.cancel.store(true, Ordering::SeqCst);
            s.phase = Phase::Cancelled;
            s.message = Some("Stopped. What was copied so far is still in the new folder; the data stays where it was.".into());
        }
        s.clone()
    }

    /// Deletes the folder an earlier move left behind.
    pub async fn delete_previous(&self) -> Result<(), String> {
        let prev: Option<String> =
            sqlx::query_scalar::<_, Value>("SELECT value FROM settings WHERE key = $1")
                .bind(PREVIOUS)
                .fetch_optional(&self.pool)
                .await
                .map_err(|e| e.to_string())?
                .and_then(|v| v.as_str().map(str::to_owned));
        let Some(prev) = prev else {
            return Err("There is no old data folder to delete.".into());
        };
        let prev = PathBuf::from(prev);
        if prev == self.from || self.from.starts_with(&prev) || prev.parent().is_none() {
            return Err("That folder is the one in use.".into());
        }
        let p = prev.clone();
        tokio::task::spawn_blocking(move || {
            if p.exists() {
                std::fs::remove_dir_all(&p)
            } else {
                Ok(())
            }
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Couldn't delete {}: {e}", prev.display()))?;
        let _ = sqlx::query("DELETE FROM settings WHERE key = $1")
            .bind(PREVIOUS)
            .execute(&self.pool)
            .await;
        Ok(())
    }

    fn cancelled(&self) -> Result<(), String> {
        if self.cancel.load(Ordering::SeqCst) {
            Err("cancelled".into())
        } else {
            Ok(())
        }
    }

    fn set(&self, f: impl FnOnce(&mut Status)) {
        f(&mut self.status.lock().unwrap());
    }

    async fn run(self: &Arc<Self>, to: &Path) -> Result<(), String> {
        let (from, dest) = (self.from.clone(), to.to_path_buf());
        let total = tokio::task::spawn_blocking(move || size_of(&from))
            .await
            .map_err(|e| e.to_string())?;
        // Room for it all, plus a little.
        if let Some(d) = tokio::task::spawn_blocking(move || crate::sysinfo::disk(&dest))
            .await
            .ok()
            .flatten()
        {
            if d.free < total + total / 20 {
                return Err(format!(
                    "Not enough room: {} to copy, {} free there.",
                    human(total),
                    human(d.free)
                ));
            }
        }
        self.set(|s| {
            s.total_bytes = total;
            s.message = None;
        });
        self.copy_pass(to).await?;
        self.set(|s| {
            s.phase = Phase::Waiting;
            s.message = Some(
                "Copied. Switching over once nobody has watched anything for three minutes.".into(),
            );
        });
        while (self.watched_within)(IDLE_FOR) {
            self.cancelled()?;
            tokio::time::sleep(Duration::from_secs(15)).await;
        }
        self.cancelled()?;
        self.set(|s| {
            s.phase = Phase::Switching;
            s.message = Some("Copying what changed, then restarting".into());
        });
        // What changed while the bulk copy ran: new indexes, artwork, trickplay sheets.
        self.copy_pass(to).await?;
        for (k, v) in [
            (DATA_DIR, to.display().to_string()),
            (PREVIOUS, self.from.display().to_string()),
        ] {
            sqlx::query("INSERT INTO settings (key, value, updated_at) VALUES ($1, $2, now()) ON CONFLICT (key) DO UPDATE SET value = $2, updated_at = now()")
                .bind(k)
                .bind(json!(v))
                .execute(&self.pool)
                .await
                .map_err(|e| e.to_string())?;
        }
        tracing::warn!(from = %self.from.display(), to = %to.display(), "data folder moved; restarting to use it");
        match (self.restart)() {
            Ok(()) => self.set(|s| {
                s.phase = Phase::Done;
                s.message = Some("Restarting with the new folder.".into());
            }),
            Err(_) => self.set(|s| {
                s.phase = Phase::Done;
                s.message =
                    Some("Copied and saved. Restart Tachyon to start using the new folder.".into());
            }),
        }
        Ok(())
    }

    /// Copies every file that is missing or a different size at `to`. Pauses while someone
    /// streams, so a viewer's reads don't queue behind the copy.
    async fn copy_pass(self: &Arc<Self>, to: &Path) -> Result<(), String> {
        let files = {
            let from = self.from.clone();
            tokio::task::spawn_blocking(move || list(&from))
                .await
                .map_err(|e| e.to_string())?
        };
        let mut done: u64 = 0;
        self.set(|s| {
            s.copied_bytes = 0;
            s.files = 0;
        });
        for (rel, len) in files {
            self.cancelled()?;
            while (self.watched_within)(Duration::from_secs(20)) {
                self.cancelled()?;
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
            let (src, dst) = (self.from.join(&rel), to.join(&rel));
            let copied = tokio::task::spawn_blocking(move || copy_if_changed(&src, &dst, len))
                .await
                .map_err(|e| e.to_string())?;
            copied.map_err(|e| format!("Copying {}: {e}", rel.display()))?;
            done += len;
            let shown = done;
            self.set(|s| {
                s.copied_bytes = shown.min(s.total_bytes.max(shown));
                s.files += 1;
            });
        }
        Ok(())
    }
}

/// The target must be an absolute folder outside the current one (and not holding it), that
/// this process can write to, and in a container one that is mounted from the host.
pub fn check_target(from: &Path, to: &Path, in_container: bool) -> Result<PathBuf, String> {
    if !to.is_absolute() {
        return Err("Give the full path of the new folder, starting with /.".into());
    }
    let to: PathBuf = to.components().collect();
    if to == from {
        return Err("That is the folder already in use.".into());
    }
    if to.starts_with(from) || from.starts_with(&to) {
        return Err("The new folder can't be inside the current one, or hold it.".into());
    }
    std::fs::create_dir_all(&to).map_err(|e| format!("Couldn't create {}: {e}", to.display()))?;
    let probe = to.join(".tachyon-write-test");
    std::fs::write(&probe, b"ok")
        .map_err(|e| format!("Tachyon can't write to {}: {e}", to.display()))?;
    let _ = std::fs::remove_file(&probe);
    if in_container && same_device(&to, Path::new("/")) {
        return Err(format!(
            "{} is inside Tachyon's container, so it would be lost when the container is replaced. Mount a folder from the host there first (for example -v {0}:{0}), then try again.",
            to.display()
        ));
    }
    Ok(to)
}

fn same_device(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(x), Ok(y)) => x.dev() == y.dev(),
        _ => false,
    }
}

/// Every file under `root` (relative path, size), the skipped working folders left out.
fn list(root: &Path) -> Vec<(PathBuf, u64)> {
    let mut out = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(root.join(&rel)) else {
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name();
            let child = rel.join(&name);
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                if rel.as_os_str().is_empty() && SKIP.iter().any(|s| name == *s) {
                    continue;
                }
                stack.push(child);
            } else if ft.is_file() {
                out.push((child, e.metadata().map(|m| m.len()).unwrap_or(0)));
            }
        }
    }
    out
}

fn size_of(root: &Path) -> u64 {
    list(root).iter().map(|(_, n)| n).sum()
}

/// Copies through a temporary name and renames, so a half-copied file never looks complete.
fn copy_if_changed(src: &Path, dst: &Path, len: u64) -> std::io::Result<bool> {
    if std::fs::metadata(dst).is_ok_and(|m| m.len() == len) {
        return Ok(false);
    }
    if let Some(p) = dst.parent() {
        std::fs::create_dir_all(p)?;
    }
    let tmp = dst.with_extension("tachyon-copy");
    match std::fs::copy(src, &tmp) {
        Ok(_) => {}
        // Removed since it was listed (an evicted index): nothing to copy.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    }
    if let Ok(m) = std::fs::metadata(src) {
        if let Ok(t) = m.modified() {
            let _ = std::fs::File::options()
                .write(true)
                .open(&tmp)
                .and_then(|f| f.set_modified(t));
        }
    }
    std::fs::rename(&tmp, dst)?;
    Ok(true)
}

fn human(b: u64) -> String {
    let gb = b as f64 / 1e9;
    if gb >= 1000.0 {
        format!("{:.1} TB", gb / 1000.0)
    } else if gb >= 1.0 {
        format!("{gb:.0} GB")
    } else {
        format!("{:.0} MB", b as f64 / 1e6)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_inside_or_around_the_current_folder_are_refused() {
        let base = tempfile::tempdir().unwrap();
        let from = base.path().join("data");
        std::fs::create_dir_all(&from).unwrap();
        assert!(check_target(&from, Path::new("relative/dir"), false).is_err());
        assert!(check_target(&from, &from, false).is_err());
        assert!(check_target(&from, &from.join("inner"), false).is_err());
        assert!(check_target(&from, base.path(), false).is_err());
        let ok = check_target(&from, &base.path().join("elsewhere"), false).unwrap();
        assert!(ok.is_dir());
    }

    #[test]
    fn a_copy_pass_skips_working_folders_and_unchanged_files() {
        let base = tempfile::tempdir().unwrap();
        let (from, to) = (base.path().join("a"), base.path().join("b"));
        for (p, body) in [
            ("00/ab.idx", "index"),
            ("art/x.jpg", "art"),
            ("transcode/s1/0.ts", "tmp"),
            ("live/c.ts", "tmp"),
        ] {
            let f = from.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, body).unwrap();
        }
        let files = list(&from);
        let names: Vec<String> = files.iter().map(|(p, _)| p.display().to_string()).collect();
        assert_eq!(files.len(), 2, "{names:?}");
        for (rel, len) in &files {
            assert!(copy_if_changed(&from.join(rel), &to.join(rel), *len).unwrap());
        }
        assert_eq!(
            std::fs::read_to_string(to.join("00/ab.idx")).unwrap(),
            "index"
        );
        // A second pass finds nothing to do.
        for (rel, len) in &files {
            assert!(!copy_if_changed(&from.join(rel), &to.join(rel), *len).unwrap());
        }
        assert_eq!(size_of(&from), 8);
    }
}
