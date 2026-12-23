//! Remote transcode workers: the server's side.
//!
//! A worker (`tachyon worker`, same binary) registers with its capabilities, long-polls for
//! jobs and heartbeats. A job is one ffmpeg run of one HLS session starting at one segment:
//! the server builds the exact arguments it would have run locally (see [`crate::ffmpeg`]),
//! with the input rewritten to an absolute URL of this server carrying a short-lived signed
//! stream token, and the output pattern relative (`raw_%05d.mp4`, in the worker's own scratch
//! folder). The worker uploads each raw segment once it is complete; the hub writes it into
//! the session folder under the same name a local ffmpeg would have used, so the manager's
//! finalising, the playlists and segment serving are untouched.
//!
//! The hub is plain state behind a mutex; the HTTP routes live in `tachyon-api`.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::Notify;

use crate::decision::{AudioPlan, Decision, VideoPlan};
use crate::ffmpeg::{effective_hw, FfmpegCaps, FfmpegConfig, Hwaccel};

/// How the hub is set up (`worker_key` and friends in the server config).
#[derive(Debug, Clone)]
pub struct WorkerSettings {
    /// Shared secret workers authenticate with.
    pub key: String,
    /// Use a worker whenever one can take the job; false: only when the local limit is reached.
    pub prefer: bool,
    /// A worker unheard of for this long is dead, and its jobs are taken back.
    pub dead_after: Duration,
    /// A job with no uploaded segment for this long (twice as long before its first) is lost.
    pub stall_after: Duration,
}

impl WorkerSettings {
    pub fn new(key: &str) -> Self {
        Self {
            key: key.to_string(),
            prefer: true,
            dead_after: Duration::from_secs(15),
            stall_after: Duration::from_secs(15),
        }
    }
}

// ---- wire types (JSON, camelCase) ---------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterRequest {
    /// Shown in the admin panel; registering again under the same name replaces the old entry.
    pub name: String,
    /// The server URL the worker reaches us at; job inputs are built from it.
    pub server_url: String,
    /// `none`, `vaapi`, `qsv` or `nvenc`.
    #[serde(default)]
    pub hwaccel: String,
    #[serde(default)]
    pub device: Option<String>,
    /// Encoder names from `ffmpeg -encoders`.
    #[serde(default)]
    pub encoders: Vec<String>,
    /// Filter names from `ffmpeg -filters`.
    #[serde(default)]
    pub filters: Vec<String>,
    /// Transcodes the worker runs at once.
    pub slots: usize,
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterResponse {
    pub worker_id: String,
    pub heartbeat_secs: u64,
    pub poll_secs: u64,
}

/// What the server tells a worker (the result of a poll).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WorkerMsg {
    /// Run ffmpeg with `args` in a scratch folder; upload `raw_*.mp4` files as they complete.
    #[serde(rename_all = "camelCase")]
    Job {
        job_id: String,
        session: String,
        first_segment: usize,
        args: Vec<String>,
    },
    /// Kill the job's ffmpeg: the client seeked, stopped, or the job was given to someone else.
    #[serde(rename_all = "camelCase")]
    Cancel { job_id: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinishRequest {
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobInfo {
    pub id: String,
    pub session: String,
    pub first_segment: usize,
    pub segments_uploaded: usize,
    pub running_secs: u64,
}

/// A worker as the admin panel shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerInfo {
    pub id: String,
    pub name: String,
    pub hwaccel: String,
    pub encoders: Vec<String>,
    pub slots: usize,
    pub slots_in_use: usize,
    pub online: bool,
    pub last_heartbeat_ago_secs: f64,
    pub connected_secs: u64,
    pub version: Option<String>,
    pub jobs: Vec<JobInfo>,
}

// ---- scheduling ---------------------------------------------------------------------------

/// Whether a worker with this ffmpeg could run the decision's encode.
pub fn suitable(cfg: &FfmpegConfig, d: &Decision) -> bool {
    let VideoPlan::Encode { codec, .. } = &d.video else {
        return false;
    };
    let hw = effective_hw(cfg, *codec) != Hwaccel::None;
    let software = match codec {
        crate::decision::VideoCodecOut::H264 => cfg.caps.has_encoder("libx264"),
        crate::decision::VideoCodecOut::Hevc => cfg.caps.has_encoder("libx265"),
    };
    if !hw && !software {
        return false;
    }
    let audio = match &d.audio {
        AudioPlan::Aac { .. } => cfg.caps.has_encoder("aac"),
        AudioPlan::Ac3 { .. } => cfg.caps.has_encoder("ac3"),
        AudioPlan::None | AudioPlan::Copy => true,
    };
    let tonemap = !d.tonemap
        || (cfg.caps.has_filter("zscale") && cfg.caps.has_filter("tonemap"))
        || cfg.caps.has_filter("tonemap_cuda")
        || cfg.caps.has_filter("tonemap_vaapi")
        || cfg.caps.has_filter("vpp_qsv");
    audio && tonemap
}

/// A worker that could take a job, as far as choosing between workers cares.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Candidate {
    pub free_slots: usize,
    /// Its hardware encoder would be used (not the software fallback).
    pub hardware: bool,
    /// Seconds since it registered (older = steadier).
    pub age_secs: u64,
}

/// The best candidate: hardware over software, then the most free slots, then the oldest.
pub fn pick(cands: &[Candidate]) -> Option<usize> {
    cands
        .iter()
        .enumerate()
        .filter(|(_, c)| c.free_slots > 0)
        .max_by_key(|(i, c)| (c.hardware, c.free_slots, c.age_secs, std::cmp::Reverse(*i)))
        .map(|(i, _)| i)
}

/// `http://127.0.0.1:8790/stream/src/a.mkv` as `<base>/stream/src/a.mkv?token=<token>`.
pub fn remote_input_url(loopback: &str, base: &str, token: Option<&str>) -> String {
    let path = match loopback.find("/stream/") {
        Some(i) => &loopback[i..],
        None => return loopback.to_string(),
    };
    let mut url = format!("{}{path}", base.trim_end_matches('/'));
    if let Some(t) = token {
        url.push(if url.contains('?') { '&' } else { '?' });
        url.push_str("token=");
        url.push_str(t);
    }
    url
}

/// The worker a job was given to, for building its arguments.
#[derive(Debug, Clone)]
pub struct Target {
    pub worker_id: String,
    pub server_url: String,
    /// The worker's own ffmpeg: its hardware path and the encoders it has.
    pub ffmpeg: FfmpegConfig,
}

// ---- the hub ------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum JobState {
    Running,
    Finished,
    Failed(String),
    Cancelled,
}

struct WorkerRec {
    id: String,
    name: String,
    server_url: String,
    ffmpeg: FfmpegConfig,
    slots: usize,
    version: Option<String>,
    registered: Instant,
    last_seen: Instant,
    outbox: VecDeque<WorkerMsg>,
}

struct JobRec {
    id: String,
    worker: String,
    session: String,
    dir: PathBuf,
    first_segment: usize,
    assigned: Instant,
    last_upload: Option<Instant>,
    uploaded: usize,
    state: JobState,
    ended: Option<Instant>,
}

#[derive(Default)]
struct Inner {
    workers: HashMap<String, WorkerRec>,
    jobs: HashMap<String, JobRec>,
}

/// What became of a job, as the manager sees it.
#[derive(Debug, Clone, PartialEq)]
pub enum JobStatus {
    Running,
    /// ffmpeg ended cleanly and every segment is uploaded.
    Finished,
    /// ffmpeg failed on the worker.
    Failed(String),
    /// The worker died, stalled or the job was cancelled: take it back.
    Lost,
}

#[derive(Debug, PartialEq)]
pub enum UploadError {
    UnknownJob,
    /// The job was cancelled, finished, or its session is gone: the worker should stop.
    Gone,
    BadName,
    Io(String),
}

pub struct WorkerHub {
    cfg: WorkerSettings,
    inner: Mutex<Inner>,
    notify: Notify,
    seq: AtomicU64,
    epoch: u64,
}

impl WorkerHub {
    pub fn new(cfg: WorkerSettings) -> Arc<Self> {
        let epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Arc::new(Self {
            cfg,
            inner: Default::default(),
            notify: Notify::new(),
            seq: AtomicU64::new(1),
            epoch,
        })
    }

    pub fn settings(&self) -> &WorkerSettings {
        &self.cfg
    }

    pub fn prefer(&self) -> bool {
        self.cfg.prefer
    }

    /// Constant-time check of a presented worker key.
    pub fn key_matches(&self, presented: &str) -> bool {
        let a = Sha256::digest(self.cfg.key.as_bytes());
        let b = Sha256::digest(presented.as_bytes());
        a.iter()
            .zip(b.iter())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
    }

    fn next_id(&self, prefix: &str) -> String {
        format!(
            "{prefix}{:x}-{}",
            self.epoch,
            self.seq.fetch_add(1, Ordering::Relaxed)
        )
    }

    pub fn register(&self, req: RegisterRequest) -> RegisterResponse {
        let hwaccel: Hwaccel = req.hwaccel.parse().unwrap_or_default();
        let ffmpeg = FfmpegConfig {
            path: "ffmpeg".into(),
            hwaccel,
            device: req.device.clone().filter(|d| !d.is_empty()),
            caps: FfmpegCaps::from_names(req.filters.clone(), req.encoders.clone()),
        };
        let id = self.next_id("w");
        let now = Instant::now();
        let name: String = req.name.chars().take(64).collect();
        {
            let mut g = self.inner.lock().unwrap();
            // a worker that restarts replaces its old self; the old one's jobs are taken back
            let old: Vec<String> = g
                .workers
                .values()
                .filter(|w| w.name == name)
                .map(|w| w.id.clone())
                .collect();
            for o in old {
                g.workers.remove(&o);
                for j in g
                    .jobs
                    .values_mut()
                    .filter(|j| j.worker == o && j.state == JobState::Running)
                {
                    j.state = JobState::Cancelled;
                    j.ended = Some(now);
                }
            }
            // forget workers gone for a long while
            let gone = self.cfg.dead_after * 40;
            let stale: Vec<String> = g
                .workers
                .values()
                .filter(|w| now.duration_since(w.last_seen) > gone)
                .map(|w| w.id.clone())
                .collect();
            for s in stale {
                g.workers.remove(&s);
            }
            g.workers.insert(
                id.clone(),
                WorkerRec {
                    id: id.clone(),
                    name,
                    server_url: req.server_url,
                    ffmpeg,
                    slots: req.slots.clamp(1, 64),
                    version: req.version,
                    registered: now,
                    last_seen: now,
                    outbox: VecDeque::new(),
                },
            );
        }
        // several heartbeats and polls fit in the time before a worker counts as dead
        let dead = self.cfg.dead_after.as_secs();
        RegisterResponse {
            worker_id: id,
            heartbeat_secs: (dead / 3).clamp(1, 5),
            poll_secs: (dead / 2).clamp(1, 10),
        }
    }

    /// False when the worker is unknown (the server restarted): it should register again.
    pub fn heartbeat(&self, id: &str) -> bool {
        match self.inner.lock().unwrap().workers.get_mut(id) {
            Some(w) => {
                w.last_seen = Instant::now();
                true
            }
            None => false,
        }
    }

    /// Waits up to `wait` for messages for the worker. None: unknown worker.
    pub async fn poll(&self, id: &str, wait: Duration) -> Option<Vec<WorkerMsg>> {
        let deadline = Instant::now() + wait;
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            {
                let mut g = self.inner.lock().unwrap();
                let w = g.workers.get_mut(id)?;
                w.last_seen = Instant::now();
                if !w.outbox.is_empty() {
                    return Some(w.outbox.drain(..).collect());
                }
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Some(vec![]);
            }
            let _ = tokio::time::timeout(left, notified).await;
        }
    }

    fn alive(&self, w: &WorkerRec, now: Instant) -> bool {
        now.duration_since(w.last_seen) <= self.cfg.dead_after
    }

    fn in_use(g: &Inner, worker: &str) -> usize {
        g.jobs
            .values()
            .filter(|j| j.worker == worker && j.state == JobState::Running)
            .count()
    }

    /// Total slots of the workers that are alive.
    pub fn total_slots(&self) -> usize {
        let g = self.inner.lock().unwrap();
        let now = Instant::now();
        g.workers
            .values()
            .filter(|w| self.alive(w, now))
            .map(|w| w.slots)
            .sum()
    }

    /// Gives a job to the best worker that is alive, has a free slot and can run the encode.
    /// `build` makes the ffmpeg arguments for the chosen worker. Returns the job id.
    pub fn schedule(
        &self,
        d: &Decision,
        session: &str,
        dir: &Path,
        first_segment: usize,
        build: impl FnOnce(&Target) -> Vec<String>,
    ) -> Option<String> {
        let mut g = self.inner.lock().unwrap();
        let now = Instant::now();
        g.jobs.retain(|_, j| {
            j.ended
                .is_none_or(|e| now.duration_since(e) < Duration::from_secs(300))
        });
        let mut ids = vec![];
        let mut cands = vec![];
        for w in g
            .workers
            .values()
            .filter(|w| self.alive(w, now) && suitable(&w.ffmpeg, d))
        {
            let VideoPlan::Encode { codec, .. } = &d.video else {
                continue;
            };
            ids.push(w.id.clone());
            cands.push(Candidate {
                free_slots: w.slots.saturating_sub(Self::in_use(&g, &w.id)),
                hardware: effective_hw(&w.ffmpeg, *codec) != Hwaccel::None,
                age_secs: now.duration_since(w.registered).as_secs(),
            });
        }
        let worker_id = ids.get(pick(&cands)?)?.clone();
        let w = g.workers.get(&worker_id)?;
        let args = build(&Target {
            worker_id: worker_id.clone(),
            server_url: w.server_url.clone(),
            ffmpeg: w.ffmpeg.clone(),
        });
        let job_id = self.next_id("j");
        g.jobs.insert(
            job_id.clone(),
            JobRec {
                id: job_id.clone(),
                worker: worker_id.clone(),
                session: session.to_string(),
                dir: dir.to_path_buf(),
                first_segment,
                assigned: now,
                last_upload: None,
                uploaded: 0,
                state: JobState::Running,
                ended: None,
            },
        );
        g.workers
            .get_mut(&worker_id)?
            .outbox
            .push_back(WorkerMsg::Job {
                job_id: job_id.clone(),
                session: session.to_string(),
                first_segment,
                args,
            });
        drop(g);
        self.notify.notify_waiters();
        Some(job_id)
    }

    /// Tells the worker to stop the job (idempotent).
    pub fn cancel(&self, job: &str) {
        let mut g = self.inner.lock().unwrap();
        Self::cancel_locked(&mut g, job);
        drop(g);
        self.notify.notify_waiters();
    }

    fn cancel_locked(g: &mut Inner, job: &str) {
        let Some(j) = g.jobs.get_mut(job) else { return };
        if j.state != JobState::Running {
            return;
        }
        j.state = JobState::Cancelled;
        j.ended = Some(Instant::now());
        let worker = j.worker.clone();
        if let Some(w) = g.workers.get_mut(&worker) {
            w.outbox.push_back(WorkerMsg::Cancel {
                job_id: job.to_string(),
            });
        }
    }

    /// The state of a job. A running job whose worker went quiet or that stopped uploading is
    /// cancelled here and reported lost, once and for all.
    pub fn status(&self, job: &str) -> JobStatus {
        let mut g = self.inner.lock().unwrap();
        let now = Instant::now();
        let Some(j) = g.jobs.get(job) else {
            return JobStatus::Lost;
        };
        match &j.state {
            JobState::Finished => JobStatus::Finished,
            JobState::Failed(e) => JobStatus::Failed(e.clone()),
            JobState::Cancelled => JobStatus::Lost,
            JobState::Running => {
                let alive = g.workers.get(&j.worker).is_some_and(|w| self.alive(w, now));
                let limit = if j.last_upload.is_some() {
                    self.cfg.stall_after
                } else {
                    self.cfg.stall_after * 2
                };
                let stalled = now.duration_since(j.last_upload.unwrap_or(j.assigned)) > limit;
                if alive && !stalled {
                    return JobStatus::Running;
                }
                tracing::warn!(job, worker = %j.worker, alive, stalled, "transcode worker lost the job: taking it back");
                Self::cancel_locked(&mut g, job);
                drop(g);
                self.notify.notify_waiters();
                JobStatus::Lost
            }
        }
    }

    /// The manager is done with the job's record.
    pub fn forget(&self, job: &str) {
        self.inner.lock().unwrap().jobs.remove(job);
    }

    /// Stores an uploaded raw segment in the session folder, atomically.
    pub async fn upload(&self, job: &str, name: &str, data: Bytes) -> Result<(), UploadError> {
        let n: usize = name
            .strip_prefix("raw_")
            .and_then(|r| r.strip_suffix(".mp4"))
            .filter(|d| !d.is_empty() && d.len() <= 8 && d.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|d| d.parse().ok())
            .ok_or(UploadError::BadName)?;
        let dir = {
            let g = self.inner.lock().unwrap();
            let j = g.jobs.get(job).ok_or(UploadError::UnknownJob)?;
            if j.state != JobState::Running {
                return Err(UploadError::Gone);
            }
            if n < j.first_segment {
                return Err(UploadError::BadName);
            }
            j.dir.clone()
        };
        let tmp = dir.join(format!("raw_{n:05}.part"));
        let dest = dir.join(name);
        if let Err(e) = tokio::fs::write(&tmp, &data).await {
            return Err(if e.kind() == std::io::ErrorKind::NotFound {
                UploadError::Gone
            } else {
                UploadError::Io(e.to_string())
            });
        }
        let mut g = self.inner.lock().unwrap();
        let running = g
            .jobs
            .get(job)
            .is_some_and(|j| j.state == JobState::Running);
        if !running {
            let _ = std::fs::remove_file(&tmp);
            return Err(UploadError::Gone);
        }
        if let Err(e) = std::fs::rename(&tmp, &dest) {
            let _ = std::fs::remove_file(&tmp);
            return Err(if e.kind() == std::io::ErrorKind::NotFound {
                UploadError::Gone
            } else {
                UploadError::Io(e.to_string())
            });
        }
        if let Some(j) = g.jobs.get_mut(job) {
            j.last_upload = Some(Instant::now());
            j.uploaded += 1;
        }
        Ok(())
    }

    /// The worker's ffmpeg ended. Ignored once the job was cancelled. False: unknown job.
    pub fn finish(&self, job: &str, ok: bool, error: Option<String>) -> bool {
        let mut g = self.inner.lock().unwrap();
        let Some(j) = g.jobs.get_mut(job) else {
            return false;
        };
        if j.state == JobState::Running {
            j.state = if ok {
                JobState::Finished
            } else {
                JobState::Failed(error.unwrap_or_else(|| "ffmpeg failed on the worker".into()))
            };
            j.ended = Some(Instant::now());
        }
        true
    }

    /// Workers for the admin panel (and old finished jobs are dropped from memory).
    pub fn list(&self) -> Vec<WorkerInfo> {
        let mut g = self.inner.lock().unwrap();
        let now = Instant::now();
        g.jobs.retain(|_, j| {
            j.ended
                .is_none_or(|e| now.duration_since(e) < Duration::from_secs(300))
        });
        let mut out: Vec<WorkerInfo> = g
            .workers
            .values()
            .map(|w| {
                let jobs: Vec<JobInfo> = g
                    .jobs
                    .values()
                    .filter(|j| j.worker == w.id && j.state == JobState::Running)
                    .map(|j| JobInfo {
                        id: j.id.clone(),
                        session: j.session.clone(),
                        first_segment: j.first_segment,
                        segments_uploaded: j.uploaded,
                        running_secs: now.duration_since(j.assigned).as_secs(),
                    })
                    .collect();
                WorkerInfo {
                    id: w.id.clone(),
                    name: w.name.clone(),
                    hwaccel: w.ffmpeg.hwaccel.as_str().to_string(),
                    encoders: w.ffmpeg.caps.encoder_names(),
                    slots: w.slots,
                    slots_in_use: jobs.len(),
                    online: self.alive(w, now),
                    last_heartbeat_ago_secs: (now.duration_since(w.last_seen).as_secs_f64() * 10.0)
                        .round()
                        / 10.0,
                    connected_secs: now.duration_since(w.registered).as_secs(),
                    version: w.version.clone(),
                    jobs,
                }
            })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decision::{Method, VideoCodecOut};

    fn decision(codec: VideoCodecOut, audio: AudioPlan) -> Decision {
        Decision {
            method: Method::Transcode,
            reasons: vec![],
            video: VideoPlan::Encode {
                codec,
                max_height: Some(720),
                bitrate_kbps: 4000,
            },
            audio,
            audio_index: Some(1),
            burn_subtitle: None,
            tonemap: false,
            software_decode: false,
        }
    }

    fn cfg(hw: Hwaccel, encoders: &[&str]) -> FfmpegConfig {
        FfmpegConfig {
            path: "ffmpeg".into(),
            hwaccel: hw,
            device: None,
            caps: FfmpegCaps::new(&["scale_cuda"], encoders),
        }
    }

    fn reg(name: &str, hw: &str, enc: &[&str], slots: usize) -> RegisterRequest {
        RegisterRequest {
            name: name.into(),
            server_url: "http://srv:8790".into(),
            hwaccel: hw.into(),
            device: None,
            encoders: enc.iter().map(|s| s.to_string()).collect(),
            filters: vec!["scale_cuda".into()],
            slots,
            version: None,
        }
    }

    #[test]
    fn input_url_is_rewritten_to_the_server() {
        assert_eq!(
            remote_input_url(
                "http://127.0.0.1:8790/stream/local/a%20b/c.mkv",
                "http://nas:8790/",
                Some("tok")
            ),
            "http://nas:8790/stream/local/a%20b/c.mkv?token=tok"
        );
        assert_eq!(
            remote_input_url(
                "http://127.0.0.1:8790/stream/s/x.mkv?a=1",
                "https://t.example.com",
                Some("t")
            ),
            "https://t.example.com/stream/s/x.mkv?a=1&token=t"
        );
        assert_eq!(
            remote_input_url("http://127.0.0.1:8790/stream/s/x.mkv", "http://h", None),
            "http://h/stream/s/x.mkv"
        );
        assert_eq!(
            remote_input_url("file:///x.mkv", "http://h", Some("t")),
            "file:///x.mkv",
            "not a stream URL: unchanged"
        );
    }

    #[test]
    fn suitability_follows_the_workers_encoders() {
        let h264 = decision(
            VideoCodecOut::H264,
            AudioPlan::Aac {
                channels: 2,
                bitrate_kbps: 192,
            },
        );
        assert!(suitable(&cfg(Hwaccel::None, &["libx264", "aac"]), &h264));
        assert!(suitable(
            &cfg(Hwaccel::Nvenc, &["h264_nvenc", "aac"]),
            &h264
        ));
        assert!(
            !suitable(&cfg(Hwaccel::None, &["aac"]), &h264),
            "no video encoder"
        );
        assert!(
            !suitable(&cfg(Hwaccel::None, &["libx264"]), &h264),
            "no AAC encoder"
        );
        assert!(
            !suitable(&cfg(Hwaccel::Nvenc, &["hevc_nvenc", "aac"]), &h264),
            "nvenc but not h264"
        );
        let hevc = decision(VideoCodecOut::Hevc, AudioPlan::Copy);
        assert!(suitable(&cfg(Hwaccel::Nvenc, &["hevc_nvenc"]), &hevc));
        assert!(!suitable(&cfg(Hwaccel::None, &["libx264"]), &hevc));
        let mut copy = h264.clone();
        copy.video = VideoPlan::Copy;
        assert!(
            !suitable(&cfg(Hwaccel::None, &["libx264", "aac"]), &copy),
            "remuxes stay local"
        );
        let mut hdr = h264;
        hdr.tonemap = true;
        assert!(
            !suitable(&cfg(Hwaccel::None, &["libx264", "aac"]), &hdr),
            "no tone-mapping filter"
        );
    }

    #[test]
    fn picks_hardware_then_free_slots_then_age() {
        let c = |free, hardware, age| Candidate {
            free_slots: free,
            hardware,
            age_secs: age,
        };
        assert_eq!(pick(&[]), None);
        assert_eq!(pick(&[c(0, true, 5)]), None, "no free slot");
        assert_eq!(
            pick(&[c(3, false, 5), c(1, true, 5)]),
            Some(1),
            "hardware wins"
        );
        assert_eq!(
            pick(&[c(1, true, 5), c(2, true, 5)]),
            Some(1),
            "more free slots"
        );
        assert_eq!(pick(&[c(2, true, 5), c(2, true, 50)]), Some(1), "older");
        assert_eq!(
            pick(&[c(0, true, 99), c(1, false, 1)]),
            Some(1),
            "full workers are skipped"
        );
    }

    #[test]
    fn key_comparison() {
        let hub = WorkerHub::new(WorkerSettings::new("s3cret"));
        assert!(hub.key_matches("s3cret"));
        assert!(!hub.key_matches("s3cre"));
        assert!(!hub.key_matches(""));
        assert!(!hub.key_matches("s3cretx"));
    }

    #[tokio::test]
    async fn schedule_respects_slots_and_hands_over_jobs() {
        let hub = WorkerHub::new(WorkerSettings::new("k"));
        let d = decision(
            VideoCodecOut::H264,
            AudioPlan::Aac {
                channels: 2,
                bitrate_kbps: 192,
            },
        );
        let dir = std::env::temp_dir();
        assert!(
            hub.schedule(&d, "s1", &dir, 0, |_| vec![]).is_none(),
            "no workers"
        );
        let w = hub
            .register(reg("gpu", "nvenc", &["h264_nvenc", "aac"], 1))
            .worker_id;
        let job = hub
            .schedule(&d, "s1", &dir, 3, |t| {
                vec![format!("for {}", t.ffmpeg.hwaccel.as_str())]
            })
            .expect("scheduled");
        assert!(
            hub.schedule(&d, "s2", &dir, 0, |_| vec![]).is_none(),
            "the only slot is taken"
        );
        let msgs = hub.poll(&w, Duration::from_millis(50)).await.unwrap();
        assert_eq!(
            msgs,
            vec![WorkerMsg::Job {
                job_id: job.clone(),
                session: "s1".into(),
                first_segment: 3,
                args: vec!["for nvenc".into()]
            }]
        );
        assert!(hub
            .poll(&w, Duration::from_millis(20))
            .await
            .unwrap()
            .is_empty());
        assert_eq!(hub.list()[0].slots_in_use, 1);
        hub.cancel(&job);
        assert_eq!(
            hub.poll(&w, Duration::from_millis(50)).await.unwrap(),
            vec![WorkerMsg::Cancel {
                job_id: job.clone()
            }]
        );
        assert_eq!(hub.status(&job), JobStatus::Lost);
        assert!(
            hub.schedule(&d, "s2", &dir, 0, |_| vec![]).is_some(),
            "the slot is free again"
        );
        assert!(hub
            .poll("nobody", Duration::from_millis(10))
            .await
            .is_none());
        assert_eq!(hub.total_slots(), 1);
    }

    #[tokio::test]
    async fn a_silent_worker_loses_its_jobs() {
        let mut s = WorkerSettings::new("k");
        s.dead_after = Duration::from_millis(80);
        let hub = WorkerHub::new(s);
        let d = decision(VideoCodecOut::H264, AudioPlan::Copy);
        hub.register(reg("w", "none", &["libx264"], 2));
        let job = hub
            .schedule(&d, "s", &std::env::temp_dir(), 0, |_| vec![])
            .unwrap();
        assert_eq!(hub.status(&job), JobStatus::Running);
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(hub.status(&job), JobStatus::Lost);
        assert!(!hub.list()[0].online);
        assert_eq!(hub.total_slots(), 0);
        assert!(
            hub.schedule(&d, "s2", &std::env::temp_dir(), 0, |_| vec![])
                .is_none(),
            "dead workers get nothing"
        );
    }

    #[tokio::test]
    async fn a_stalled_upload_loses_the_job() {
        let mut s = WorkerSettings::new("k");
        s.stall_after = Duration::from_millis(60);
        let hub = WorkerHub::new(s);
        let d = decision(VideoCodecOut::H264, AudioPlan::Copy);
        let w = hub.register(reg("w", "none", &["libx264"], 2)).worker_id;
        let dir = std::env::temp_dir().join(format!("tachyon-hub-stall-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let job = hub.schedule(&d, "s", &dir, 0, |_| vec![]).unwrap();
        // the first segment gets twice the time
        tokio::time::sleep(Duration::from_millis(80)).await;
        hub.heartbeat(&w);
        assert_eq!(hub.status(&job), JobStatus::Running);
        hub.upload(&job, "raw_00000.mp4", Bytes::from_static(b"x"))
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(80)).await;
        hub.heartbeat(&w);
        assert_eq!(
            hub.status(&job),
            JobStatus::Lost,
            "heartbeats alone do not keep a job that stopped uploading"
        );
        assert_eq!(
            hub.upload(&job, "raw_00001.mp4", Bytes::from_static(b"x"))
                .await,
            Err(UploadError::Gone)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn uploads_land_atomically_and_are_validated() {
        let hub = WorkerHub::new(WorkerSettings::new("k"));
        let d = decision(VideoCodecOut::H264, AudioPlan::Copy);
        hub.register(reg("w", "none", &["libx264"], 2));
        let dir = std::env::temp_dir().join(format!("tachyon-hub-up-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let job = hub.schedule(&d, "s", &dir, 2, |_| vec![]).unwrap();
        hub.upload(&job, "raw_00002.mp4", Bytes::from_static(b"seg"))
            .await
            .unwrap();
        assert_eq!(std::fs::read(dir.join("raw_00002.mp4")).unwrap(), b"seg");
        assert!(!dir.join("raw_00002.part").exists());
        for bad in [
            "../raw_00003.mp4",
            "raw_.mp4",
            "raw_00003.m4s",
            "init.mp4",
            "raw_0000a.mp4",
            "raw_00001.mp4",
        ] {
            assert_eq!(
                hub.upload(&job, bad, Bytes::new()).await,
                Err(UploadError::BadName),
                "{bad}"
            );
        }
        assert_eq!(
            hub.upload("nope", "raw_00003.mp4", Bytes::new()).await,
            Err(UploadError::UnknownJob)
        );
        assert!(hub.finish(&job, true, None));
        assert_eq!(hub.status(&job), JobStatus::Finished);
        assert_eq!(
            hub.upload(&job, "raw_00003.mp4", Bytes::new()).await,
            Err(UploadError::Gone)
        );
        let _ = std::fs::remove_dir_all(&dir);
        let job2 = hub.schedule(&d, "s", &dir, 0, |_| vec![]).unwrap();
        assert_eq!(
            hub.upload(&job2, "raw_00000.mp4", Bytes::new()).await,
            Err(UploadError::Gone),
            "session folder removed"
        );
        hub.finish(&job2, false, Some("boom".into()));
        assert_eq!(hub.status(&job2), JobStatus::Failed("boom".into()));
    }
}
