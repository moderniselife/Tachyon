//! Update notices: asks GitHub for the latest release at most every 12 hours and tells the admin
//! panel when a newer one exists. Nothing is downloaded or replaced; the panel shows the upgrade
//! command for how this server was installed. See `GET /admin/update` in `docs/api.md`.

use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::Mutex;

pub const LATEST_URL: &str = "https://api.github.com/repos/moderniselife/Tachyon/releases/latest";
/// Between two successful checks.
const EVERY: Duration = Duration::from_secs(12 * 3600);
/// After a failed check (offline, rate limited), before trying again.
const RETRY: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Default)]
pub struct Latest {
    pub version: String,
    pub url: String,
    pub notes: String,
}

#[derive(Debug, Clone)]
struct Checked {
    at: DateTime<Utc>,
    when: Instant,
    latest: Option<Latest>,
    error: Option<String>,
}

pub struct UpdateChecker {
    url: String,
    last: Mutex<Option<Checked>>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

impl Default for UpdateChecker {
    fn default() -> Self {
        Self::new(LATEST_URL)
    }
}

impl UpdateChecker {
    pub fn new(url: &str) -> Self {
        Self {
            url: url.to_owned(),
            last: Mutex::new(None),
        }
    }

    /// The latest release, from the cache unless it is older than 12 hours (1 hour after a failure).
    /// Concurrent callers share one request.
    pub async fn status(&self) -> (Option<Latest>, Option<DateTime<Utc>>, Option<String>) {
        let mut last = self.last.lock().await;
        let fresh = last
            .as_ref()
            .is_some_and(|c| c.when.elapsed() < if c.error.is_some() { RETRY } else { EVERY });
        if !fresh {
            let (at, when) = (Utc::now(), Instant::now());
            *last = Some(match self.fetch().await {
                Ok(latest) => Checked {
                    at,
                    when,
                    latest: Some(latest),
                    error: None,
                },
                Err(e) => {
                    tracing::debug!("update check failed: {e}");
                    // keep what we knew, and say why it is stale
                    Checked {
                        at,
                        when,
                        latest: last.as_ref().and_then(|c| c.latest.clone()),
                        error: Some(e),
                    }
                }
            });
        }
        let c = last.as_ref().expect("just set");
        (c.latest.clone(), Some(c.at), c.error.clone())
    }

    async fn fetch(&self) -> Result<Latest, String> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(8))
            .user_agent(concat!("tachyon/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| e.to_string())?;
        let res = client
            .get(&self.url)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;
        if !res.status().is_success() {
            return Err(format!("GitHub answered {}", res.status().as_u16()));
        }
        let bytes = res.bytes().await.map_err(|e| e.without_url().to_string())?;
        let r: Release =
            serde_json::from_slice(&bytes).map_err(|e| format!("unexpected answer: {e}"))?;
        if r.draft || r.prerelease {
            return Err("the newest release is a draft or pre-release".into());
        }
        let notes: String = r.body.unwrap_or_default().chars().take(4000).collect();
        Ok(Latest {
            version: r.tag_name.trim_start_matches('v').to_owned(),
            url: r.html_url,
            notes,
        })
    }
}

/// `1.2.3` (a leading `v` and a `-pre` or `+build` suffix are ignored) as a comparable tuple.
pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let v = v.trim().trim_start_matches('v');
    let core = v.split(['-', '+']).next()?;
    let mut it = core.split('.');
    let major = it.next()?.parse().ok()?;
    let minor = it.next().map_or(Some(0), |s| s.parse().ok())?;
    let patch = it.next().map_or(Some(0), |s| s.parse().ok())?;
    it.next().is_none().then_some((major, minor, patch))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// How this server was installed, from `TACHYON_INSTALL_METHOD` (set by the Docker image and by
/// `install.sh`): `docker`, `script` or `unknown`.
pub fn install_method() -> &'static str {
    match std::env::var("TACHYON_INSTALL_METHOD").as_deref() {
        Ok("docker") => "docker",
        Ok("script") => "script",
        _ if std::path::Path::new("/.dockerenv").exists() => "docker",
        _ => "unknown",
    }
}

/// The command that upgrades an install made this way.
pub fn upgrade_command(method: &str) -> Value {
    let script = "curl -fsSL https://raw.githubusercontent.com/moderniselife/Tachyon/main/deploy/install.sh | sudo sh";
    let docker = "docker compose pull && docker compose up -d";
    match method {
        "docker" => {
            json!({ "method": "docker", "command": docker, "note": "Run it in the folder with your docker-compose.yml." })
        }
        "script" => {
            json!({ "method": "script", "command": script, "note": "Your data and configuration are kept." })
        }
        _ => {
            json!({ "method": "unknown", "command": docker, "alternative": script, "note": "Use the first with Docker Compose, the second for a systemd install." })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("0.1"), Some((0, 1, 0)));
        assert_eq!(parse_version("2.0.0-rc.1"), Some((2, 0, 0)));
        assert_eq!(parse_version("1.2.3.4"), None);
        assert_eq!(parse_version("nightly"), None);
        assert!(is_newer("v0.2.0", "0.1.9"));
        assert!(is_newer("0.10.0", "0.9.0"), "numeric, not lexical");
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
        assert!(!is_newer("garbage", "0.1.0"));
    }

    #[test]
    fn upgrade_commands_fit_the_install() {
        assert!(upgrade_command("docker")["command"]
            .as_str()
            .unwrap()
            .starts_with("docker compose pull"));
        assert!(upgrade_command("script")["command"]
            .as_str()
            .unwrap()
            .contains("install.sh"));
        assert!(upgrade_command("unknown")["alternative"].is_string());
    }

    /// One tiny HTTP server answering canned bodies, counting requests.
    async fn serve(
        status: u16,
        body: &'static str,
    ) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let hits = std::sync::Arc::new(AtomicUsize::new(0));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/latest", listener.local_addr().unwrap());
        let h = hits.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else {
                    return;
                };
                h.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf).await;
                let res = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                let _ = s.write_all(res.as_bytes()).await;
            }
        });
        (url, hits)
    }

    #[tokio::test]
    async fn checks_once_then_uses_the_cache() {
        let (url, hits) = serve(200, r#"{"tag_name":"v9.9.9","html_url":"https://example.test/r","body":"- faster","draft":false,"prerelease":false}"#).await;
        let c = UpdateChecker::new(&url);
        let (latest, at, err) = c.status().await;
        let latest = latest.unwrap();
        assert_eq!(
            (
                latest.version.as_str(),
                latest.url.as_str(),
                latest.notes.as_str()
            ),
            ("9.9.9", "https://example.test/r", "- faster")
        );
        assert!(at.is_some() && err.is_none());
        for _ in 0..3 {
            c.status().await;
        }
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "at most one request per 12 hours"
        );
    }

    #[tokio::test]
    async fn a_failed_check_is_reported_and_not_hammered() {
        let (url, hits) = serve(403, "{}").await;
        let c = UpdateChecker::new(&url);
        let (latest, _, err) = c.status().await;
        assert!(latest.is_none());
        assert!(err.unwrap().contains("403"));
        c.status().await;
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn prereleases_are_ignored() {
        let (url, _) = serve(
            200,
            r#"{"tag_name":"v9.0.0-rc1","html_url":"x","draft":false,"prerelease":true}"#,
        )
        .await;
        let (latest, _, err) = UpdateChecker::new(&url).status().await;
        assert!(latest.is_none() && err.is_some());
    }
}
