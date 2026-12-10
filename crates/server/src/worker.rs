//! `tachyon worker`: a stateless transcode worker for a Tachyon server.
//!
//! It registers with the server (capabilities: hardware path, encoders, filters, slots),
//! long-polls for jobs while heartbeating, and runs each job's ffmpeg in a scratch folder.
//! Every raw segment ffmpeg completes is uploaded to the server at once; when the server
//! cancels a job (seek, stop, handover) the ffmpeg is killed. Nothing is kept on disk after a
//! job, and nothing needs configuring but the server URL and the shared key.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context};
use tachyon_playback::ffmpeg::{FfmpegCaps, Hwaccel};
use tachyon_playback::worker::{FinishRequest, RegisterRequest, RegisterResponse, WorkerMsg};
use tokio::process::Command;
use tokio::task::{AbortHandle, JoinSet};

#[derive(clap::Args, Debug, Clone)]
pub struct WorkerArgs {
    /// URL of the Tachyon server, as this machine reaches it (http://host:8790).
    #[arg(long, env = "TACHYON_SERVER")]
    pub server: String,
    /// The server's `worker_key`.
    #[arg(long, env = "TACHYON_WORKER_KEY", hide_env_values = true)]
    pub key: String,
    /// Hardware encoder to use: none, vaapi, qsv or nvenc.
    #[arg(long, env = "TACHYON_WORKER_HWACCEL", default_value = "none")]
    pub hwaccel: String,
    /// Render node for vaapi/qsv, or the GPU number for nvenc.
    #[arg(long)]
    pub device: Option<String>,
    /// Transcodes to run at once.
    #[arg(long, env = "TACHYON_WORKER_SLOTS", default_value_t = 2)]
    pub slots: usize,
    /// ffmpeg binary.
    #[arg(long, default_value = "ffmpeg")]
    pub ffmpeg: String,
    /// Name shown in the admin panel (default: the host name).
    #[arg(long)]
    pub name: Option<String>,
    /// Scratch folder for ffmpeg output (default: the system temp folder).
    #[arg(long)]
    pub work_dir: Option<PathBuf>,
}

/// The worker's own state for talking to the server.
#[derive(Clone)]
struct Link {
    http: reqwest::Client,
    base: String,
    key: String,
}

impl Link {
    fn url(&self, path: &str) -> String {
        format!("{}/api/v1/workers/{path}", self.base)
    }
}

enum Upload {
    Done,
    /// 410: the server no longer wants this job.
    Gone,
}

fn host_name() -> String {
    std::env::var("HOSTNAME")
        .ok()
        .filter(|h| !h.is_empty())
        .or_else(|| {
            std::fs::read_to_string("/etc/hostname")
                .ok()
                .map(|h| h.trim().to_string())
                .filter(|h| !h.is_empty())
        })
        .unwrap_or_else(|| "worker".into())
}

/// Runs until the process is stopped; returns an error only when the server refuses the key
/// or this machine's ffmpeg can't encode.
pub async fn run(args: WorkerArgs) -> anyhow::Result<()> {
    let hwaccel: Hwaccel = args
        .hwaccel
        .parse()
        .map_err(|e: String| anyhow::anyhow!(e))?;
    let caps = FfmpegCaps::detect(&args.ffmpeg).await;
    if caps.encoder_names().is_empty() {
        bail!(
            "cannot run {}: no encoders found (is ffmpeg installed?)",
            args.ffmpeg
        );
    }
    let req = RegisterRequest {
        name: args.name.clone().unwrap_or_else(host_name),
        server_url: args.server.trim_end_matches('/').to_string(),
        hwaccel: hwaccel.as_str().to_string(),
        device: args.device.clone(),
        encoders: caps.encoder_names(),
        filters: caps.filter_names(),
        slots: args.slots.max(1),
        version: Some(env!("CARGO_PKG_VERSION").to_string()),
    };
    let link = Link {
        http: reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .build()?,
        base: req.server_url.clone(),
        key: args.key.clone(),
    };
    let work = args
        .work_dir
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join("tachyon-worker"));
    // leftovers of a crashed run
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).with_context(|| format!("scratch folder {}", work.display()))?;
    tracing::info!(server = %req.server_url, name = %req.name, hwaccel = hwaccel.as_str(), slots = req.slots, "transcode worker starting");
    loop {
        match session(&link, &req, &args.ffmpeg, &work).await {
            Ok(()) => {}
            Err(SessionEnd::Fatal(e)) => return Err(e),
            Err(SessionEnd::Retry(e)) => tracing::warn!("{e:#}; retrying"),
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
    }
}

enum SessionEnd {
    Fatal(anyhow::Error),
    Retry(anyhow::Error),
}

impl From<anyhow::Error> for SessionEnd {
    fn from(e: anyhow::Error) -> Self {
        Self::Retry(e)
    }
}

/// Aborts a task when dropped.
struct AbortOnDrop(tokio::task::JoinHandle<()>);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// One registration: register, heartbeat, poll and run jobs until the server forgets us.
async fn session(
    link: &Link,
    req: &RegisterRequest,
    ffmpeg: &str,
    work: &Path,
) -> Result<(), SessionEnd> {
    let res = link
        .http
        .post(link.url("register"))
        .bearer_auth(&link.key)
        .header("content-type", "application/json")
        .body(serde_json::to_vec(req).context("encoding")?)
        .send()
        .await
        .context("cannot reach the server")?;
    match res.status() {
        s if s.is_success() => {}
        reqwest::StatusCode::UNAUTHORIZED => {
            return Err(SessionEnd::Fatal(anyhow::anyhow!(
                "the server refused the worker key (check worker_key in its config)"
            )))
        }
        s => {
            return Err(anyhow::anyhow!(
                "registering: HTTP {s}: {}",
                res.text().await.unwrap_or_default()
            )
            .into())
        }
    }
    let reg: RegisterResponse =
        serde_json::from_slice(&res.bytes().await.context("registration reply")?)
            .context("registration reply")?;
    tracing::info!(id = %reg.worker_id, "registered with the server");
    let lost = Arc::new(AtomicBool::new(false));
    let _heartbeat = AbortOnDrop(tokio::spawn({
        let (link, lost, id) = (link.clone(), lost.clone(), reg.worker_id.clone());
        let every = Duration::from_secs(reg.heartbeat_secs.max(1));
        async move {
            loop {
                tokio::time::sleep(every).await;
                match link
                    .http
                    .post(link.url(&format!("{id}/heartbeat")))
                    .bearer_auth(&link.key)
                    .timeout(Duration::from_secs(10))
                    .send()
                    .await
                {
                    Ok(r) if r.status() == reqwest::StatusCode::NOT_FOUND => {
                        lost.store(true, Ordering::Relaxed)
                    }
                    Ok(_) => {}
                    Err(e) => tracing::debug!("heartbeat: {e}"),
                }
            }
        }
    }));
    // dropping the set aborts every job (their ffmpeg processes are killed with them)
    let mut set: JoinSet<()> = JoinSet::new();
    let mut jobs: HashMap<String, AbortHandle> = HashMap::new();
    let wait = reg.poll_secs.clamp(1, 30);
    loop {
        if lost.load(Ordering::Relaxed) {
            return Err(anyhow::anyhow!("the server forgot this worker").into());
        }
        while set.try_join_next().is_some() {}
        jobs.retain(|_, h| !h.is_finished());
        let res = link
            .http
            .get(link.url(&format!("{}/poll?wait={wait}", reg.worker_id)))
            .bearer_auth(&link.key)
            .timeout(Duration::from_secs(wait + 15))
            .send()
            .await;
        let res = match res {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!("poll: {e}");
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
        };
        match res.status() {
            s if s.is_success() => {}
            reqwest::StatusCode::NOT_FOUND => {
                return Err(anyhow::anyhow!("the server forgot this worker").into())
            }
            reqwest::StatusCode::UNAUTHORIZED => {
                return Err(SessionEnd::Fatal(anyhow::anyhow!(
                    "the server no longer accepts the worker key"
                )))
            }
            s => {
                tracing::warn!("poll: HTTP {s}");
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
        }
        let msgs: Vec<WorkerMsg> =
            serde_json::from_slice(&res.bytes().await.context("poll reply")?)
                .context("poll reply")?;
        for m in msgs {
            match m {
                WorkerMsg::Job {
                    job_id,
                    session,
                    first_segment,
                    args,
                } => {
                    tracing::info!(job = %job_id, %session, first_segment, "job received");
                    let h = set.spawn(run_job(
                        link.clone(),
                        job_id.clone(),
                        first_segment,
                        args,
                        ffmpeg.to_string(),
                        work.to_path_buf(),
                    ));
                    jobs.insert(job_id, h);
                }
                WorkerMsg::Cancel { job_id } => {
                    if let Some(h) = jobs.remove(&job_id) {
                        tracing::info!(job = %job_id, "job cancelled by the server");
                        h.abort();
                    }
                }
            }
        }
    }
}

struct DirGuard(PathBuf);
impl Drop for DirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn raw_name(n: usize) -> String {
    format!("raw_{n:05}.mp4")
}

async fn run_job(
    link: Link,
    job: String,
    first: usize,
    args: Vec<String>,
    ffmpeg: String,
    work: PathBuf,
) {
    let dir = work.join(&job);
    let _guard = DirGuard(dir.clone());
    if let Err(e) = std::fs::create_dir_all(&dir) {
        finish(&link, &job, false, Some(format!("scratch folder: {e}"))).await;
        return;
    }
    let log = match std::fs::File::create(dir.join("ffmpeg.log")) {
        Ok(f) => f,
        Err(e) => return finish(&link, &job, false, Some(e.to_string())).await,
    };
    let mut child = match Command::new(&ffmpeg)
        .args(&args)
        .current_dir(&dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(log)
        .kill_on_drop(true)
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            return finish(
                &link,
                &job,
                false,
                Some(format!("cannot run {ffmpeg}: {e}")),
            )
            .await
        }
    };
    let mut next = first;
    let mut status = None;
    loop {
        if status.is_none() {
            status = child.try_wait().ok().flatten();
        }
        let exited_ok = status.is_some_and(|s| s.success());
        // a segment is complete once the next one has been started, or ffmpeg ended cleanly
        while dir.join(raw_name(next)).exists()
            && (dir.join(raw_name(next + 1)).exists() || exited_ok)
        {
            let path = dir.join(raw_name(next));
            let data = match tokio::fs::read(&path).await {
                Ok(d) => bytes::Bytes::from(d),
                Err(e) => {
                    return finish(
                        &link,
                        &job,
                        false,
                        Some(format!("reading {}: {e}", path.display())),
                    )
                    .await
                }
            };
            match upload(&link, &job, &raw_name(next), data).await {
                Ok(Upload::Done) => {}
                Ok(Upload::Gone) => {
                    tracing::info!(job = %job, "the server dropped the job: stopping ffmpeg");
                    return;
                }
                Err(e) => {
                    tracing::warn!(job = %job, "upload failed: {e:#}");
                    return finish(&link, &job, false, Some(format!("upload: {e:#}"))).await;
                }
            }
            let _ = tokio::fs::remove_file(&path).await;
            next += 1;
        }
        if let Some(st) = status {
            if st.success() {
                return finish(&link, &job, true, None).await;
            }
            let tail = std::fs::read_to_string(dir.join("ffmpeg.log"))
                .unwrap_or_default()
                .lines()
                .last()
                .unwrap_or("")
                .to_string();
            return finish(&link, &job, false, Some(format!("ffmpeg {st}: {tail}"))).await;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn upload(link: &Link, job: &str, name: &str, data: bytes::Bytes) -> anyhow::Result<Upload> {
    let mut last = None;
    for attempt in 0..3 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(500 * attempt)).await;
        }
        let res = link
            .http
            .put(link.url(&format!("jobs/{job}/segments/{name}")))
            .bearer_auth(&link.key)
            .timeout(Duration::from_secs(120))
            .body(data.clone())
            .send()
            .await;
        match res {
            Ok(r) if r.status().is_success() => return Ok(Upload::Done),
            Ok(r)
                if r.status() == reqwest::StatusCode::GONE
                    || r.status() == reqwest::StatusCode::NOT_FOUND =>
            {
                return Ok(Upload::Gone)
            }
            Ok(r) => last = Some(anyhow::anyhow!("HTTP {}", r.status())),
            Err(e) => last = Some(e.into()),
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("upload failed")))
}

async fn finish(link: &Link, job: &str, ok: bool, error: Option<String>) {
    let res = link
        .http
        .post(link.url(&format!("jobs/{job}/finish")))
        .bearer_auth(&link.key)
        .timeout(Duration::from_secs(15))
        .header("content-type", "application/json")
        .body(serde_json::to_vec(&FinishRequest { ok, error }).unwrap_or_default())
        .send()
        .await;
    if let Err(e) = res {
        tracing::debug!(job, "finish: {e}");
    }
}
