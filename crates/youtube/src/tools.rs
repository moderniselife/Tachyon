//! yt-dlp itself, kept in Tachyon's own tools folder and updated daily (YouTube changes often and
//! an old yt-dlp soon stops working), plus the JavaScript runtime yt-dlp needs for YouTube's
//! player code (Deno or Node 20+).

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use tokio::process::Command;
use tokio::sync::{Mutex, RwLock};

const RELEASES: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/";
/// How old the tools-folder copy may get before it is updated.
const UPDATE_EVERY: Duration = Duration::from_secs(20 * 3600);

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ToolStatus {
    /// yt-dlp is there and runs.
    pub ready: bool,
    pub version: Option<String>,
    /// `deno`, `node` or none (then some videos can't be played).
    #[serde(rename = "jsRuntime")]
    pub js_runtime: Option<String>,
    pub path: Option<String>,
    /// Why yt-dlp isn't ready.
    pub error: Option<String>,
}

#[derive(Default)]
struct State {
    exe: Option<PathBuf>,
    version: Option<String>,
    /// `--js-runtimes` value.
    js: Option<String>,
    error: Option<String>,
    probed: bool,
}

pub struct Tools {
    dir: PathBuf,
    http: reqwest::Client,
    state: RwLock<State>,
    /// One download or update at a time.
    busy: Mutex<()>,
}

/// The release file for this machine: the Python zipapp where Python 3.10+ is installed (small,
/// starts fast), otherwise the standalone build.
fn asset(python_ok: bool) -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux" | "freebsd", _) if python_ok => Some("yt-dlp"),
        ("linux", "x86_64") => Some("yt-dlp_linux"),
        ("linux", "aarch64") => Some("yt-dlp_linux_aarch64"),
        ("linux", "arm") => Some("yt-dlp_linux_armv7l"),
        ("macos", _) => Some("yt-dlp_macos"),
        ("windows", "x86") => Some("yt-dlp_x86.exe"),
        ("windows", _) => Some("yt-dlp.exe"),
        _ => None,
    }
}

/// Deno's release file for this machine.
fn deno_asset() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("deno-x86_64-unknown-linux-gnu.zip"),
        ("linux", "aarch64") => Some("deno-aarch64-unknown-linux-gnu.zip"),
        ("macos", "x86_64") => Some("deno-x86_64-apple-darwin.zip"),
        ("macos", "aarch64") => Some("deno-aarch64-apple-darwin.zip"),
        ("windows", "x86_64") => Some("deno-x86_64-pc-windows-msvc.zip"),
        _ => None,
    }
}

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    }
}

async fn output(cmd: &str, args: &[&str]) -> Option<String> {
    let out = tokio::time::timeout(
        Duration::from_secs(20),
        Command::new(cmd).args(args).kill_on_drop(true).output(),
    )
    .await
    .ok()?
    .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// `Python 3.12.3` → whether it is 3.10 or newer.
pub(crate) fn python_new_enough(version: &str) -> bool {
    let v = version.trim().trim_start_matches("Python").trim();
    let mut p = v.split('.').map(|s| s.parse::<u32>().unwrap_or(0));
    let (major, minor) = (p.next().unwrap_or(0), p.next().unwrap_or(0));
    major > 3 || (major == 3 && minor >= 10)
}

/// `v22.1.0` → whether Node is 20 or newer (yt-dlp's minimum).
pub(crate) fn node_new_enough(version: &str) -> bool {
    version
        .trim()
        .trim_start_matches('v')
        .split('.')
        .next()
        .and_then(|m| m.parse::<u32>().ok())
        .is_some_and(|m| m >= 20)
}

fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

fn age(p: &Path) -> Option<Duration> {
    let m = std::fs::metadata(p).ok()?.modified().ok()?;
    SystemTime::now().duration_since(m).ok()
}

impl Tools {
    pub fn new(dir: PathBuf, http: reqwest::Client) -> Self {
        Self {
            dir,
            http,
            state: Default::default(),
            busy: Mutex::new(()),
        }
    }

    fn own_copy(&self) -> PathBuf {
        self.dir.join(exe_name())
    }

    /// The `--js-runtimes` value, once probed.
    pub async fn js_arg(&self) -> Option<String> {
        self.state.read().await.js.clone()
    }

    pub async fn status(&self) -> ToolStatus {
        let probed = self.state.read().await.probed;
        if !probed && self.own_copy().is_file() {
            // quick when yt-dlp is already downloaded
            let _ = self.ensure().await;
        }
        let s = self.state.read().await;
        ToolStatus {
            ready: s.exe.is_some(),
            version: s.version.clone(),
            js_runtime: s
                .js
                .as_ref()
                .map(|j| j.split(':').next().unwrap_or(j).to_string()),
            path: s.exe.as_ref().map(|p| p.display().to_string()),
            error: s.error.clone(),
        }
    }

    async fn probe_js(&self) -> Option<String> {
        for deno in [self.dir.join("deno"), on_path("deno").unwrap_or_default()] {
            if deno.is_file()
                && output(&deno.to_string_lossy(), &["--version"])
                    .await
                    .is_some()
            {
                return Some(format!("deno:{}", deno.display()));
            }
        }
        let node = on_path("node").or_else(|| on_path("nodejs"))?;
        let v = output(&node.to_string_lossy(), &["--version"]).await?;
        node_new_enough(&v).then(|| format!("node:{}", node.display()))
    }

    /// Deno for yt-dlp's YouTube player code, into the tools folder, when the machine has no
    /// JavaScript runtime. Without one yt-dlp can't solve YouTube's stream signatures, and many
    /// videos give addresses YouTube then refuses.
    async fn download_deno(&self) -> Result<PathBuf, String> {
        let asset = deno_asset().ok_or("Deno has no build for this kind of machine")?;
        let resp = self
            .http
            .get(format!(
                "https://github.com/denoland/deno/releases/latest/download/{asset}"
            ))
            .timeout(Duration::from_secs(600))
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| format!("downloading Deno failed: {e}"))?;
        let body = resp
            .bytes()
            .await
            .map_err(|e| format!("downloading Deno failed: {e}"))?;
        let dir = self.dir.clone();
        tokio::task::spawn_blocking(move || -> Result<PathBuf, String> {
            let mut zip = zip::ZipArchive::new(std::io::Cursor::new(body))
                .map_err(|e| format!("Deno's download isn't a zip: {e}"))?;
            let name = if cfg!(windows) { "deno.exe" } else { "deno" };
            let mut f = zip
                .by_name(name)
                .map_err(|_| "Deno's download has no deno in it".to_string())?;
            let dest = dir.join(name);
            let tmp = dest.with_extension("download");
            let mut out = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
            std::io::copy(&mut f, &mut out).map_err(|e| e.to_string())?;
            drop(out);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
            }
            std::fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
            Ok(dest)
        })
        .await
        .map_err(|e| e.to_string())?
    }

    async fn download(&self) -> Result<PathBuf, String> {
        let python_ok = match output("python3", &["--version"]).await {
            Some(v) => python_new_enough(&v),
            None => false,
        };
        let name = asset(python_ok).ok_or("yt-dlp has no build for this kind of machine")?;
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| format!("can't make {}: {e}", self.dir.display()))?;
        let resp = self
            .http
            .get(format!("{RELEASES}{name}"))
            .timeout(Duration::from_secs(300))
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| format!("downloading yt-dlp from GitHub failed: {e}"))?;
        let body = resp
            .bytes()
            .await
            .map_err(|e| format!("downloading yt-dlp failed: {e}"))?;
        if body.len() < 100_000 {
            return Err("GitHub sent something that isn't yt-dlp".into());
        }
        let dest = self.own_copy();
        let tmp = dest.with_extension("download");
        std::fs::write(&tmp, &body).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
        }
        std::fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
        tracing::info!(file = %dest.display(), "youtube: downloaded yt-dlp");
        Ok(dest)
    }

    /// yt-dlp, downloading it the first time. Errors are kept for the status.
    pub async fn ensure(&self) -> Result<PathBuf, String> {
        {
            let s = self.state.read().await;
            if let Some(e) = &s.exe {
                return Ok(e.clone());
            }
            if s.probed && s.error.is_some() {
                // retried by the daily update; don't hammer GitHub on every request
                return Err(s.error.clone().unwrap_or_default());
            }
        }
        let _g = self.busy.lock().await;
        if let Some(e) = &self.state.read().await.exe {
            return Ok(e.clone());
        }
        let own = self.own_copy();
        let exe = if own.is_file() {
            Ok(own)
        } else {
            match self.download().await {
                Ok(p) => Ok(p),
                Err(e) => on_path(exe_name()).ok_or(e),
            }
        };
        let mut js = self.probe_js().await;
        if js.is_none() {
            match self.download_deno().await {
                Ok(p) => {
                    tracing::info!(file = %p.display(), "youtube: downloaded Deno for yt-dlp");
                    js = self.probe_js().await;
                }
                Err(e) => tracing::warn!(error = %e, "youtube: no JavaScript runtime for yt-dlp"),
            }
        }
        let mut s = self.state.write().await;
        s.probed = true;
        s.js = js;
        match exe {
            Ok(p) => {
                s.version = output(&p.to_string_lossy(), &["--version"]).await;
                if s.version.is_none() {
                    s.error = Some(format!("{} doesn't run", p.display()));
                    return Err(s.error.clone().unwrap_or_default());
                }
                s.error = None;
                s.exe = Some(p.clone());
                Ok(p)
            }
            Err(e) => {
                tracing::warn!(error = %e, "youtube: yt-dlp is not available");
                s.error = Some(e.clone());
                Err(e)
            }
        }
    }

    /// Updates the tools-folder copy when it is old (or `force`), and retries a failed download.
    pub async fn update(&self, force: bool) {
        let failed = {
            let s = self.state.read().await;
            s.exe.is_none() && s.probed
        };
        if failed {
            let mut s = self.state.write().await;
            s.probed = false;
            s.error = None;
        }
        let Ok(exe) = self.ensure().await else { return };
        if exe != self.own_copy() || !(force || age(&exe).is_some_and(|a| a > UPDATE_EVERY)) {
            return;
        }
        let _g = self.busy.lock().await;
        let r = tokio::time::timeout(
            Duration::from_secs(300),
            Command::new(&exe)
                .args(["-U", "--no-colors"])
                .kill_on_drop(true)
                .output(),
        )
        .await;
        match r {
            Ok(Ok(out)) if out.status.success() => {
                // -U leaves the file alone when it's already the newest
                if let Ok(f) = std::fs::File::open(&exe) {
                    let _ = f.set_modified(SystemTime::now());
                }
                let v = output(&exe.to_string_lossy(), &["--version"]).await;
                let mut s = self.state.write().await;
                if v != s.version {
                    tracing::info!(from = ?s.version, to = ?v, "youtube: updated yt-dlp");
                }
                s.version = v;
            }
            Ok(Ok(out)) => tracing::warn!(
                stderr = %String::from_utf8_lossy(&out.stderr).trim(),
                "youtube: yt-dlp update failed"
            ),
            _ => tracing::warn!("youtube: yt-dlp update timed out"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(python_new_enough("Python 3.12.3"));
        assert!(python_new_enough("Python 3.10.0"));
        assert!(!python_new_enough("Python 3.9.18"));
        assert!(!python_new_enough("Python 2.7.18"));
        assert!(node_new_enough("v22.23.5"));
        assert!(!node_new_enough("v18.19.0"));
        assert!(!node_new_enough("garbage"));
    }
}
