//! Live playback: one ffmpeg per channel (and client class) remuxes the tuner's MPEG-TS into a
//! sliding-window HLS fMP4 playlist on disk; every viewer of the channel gets a session on the
//! same run. Runs are killed and their files removed when nobody has fetched for a while.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use bytes::Bytes;
use tachyon_playback::ffmpeg::FfmpegConfig;
use tachyon_playback::live::{decide_live, live_hls_args, LiveDecision, LiveJob, LiveVideo};
use tachyon_playback::probe::run_ffprobe;
use tachyon_playback::{ClientProfile, FetchError};
use tokio::process::{Child, Command};
use tokio::sync::OnceCell;

use crate::slots::Slots;

#[derive(Debug, Clone)]
pub struct LiveConfig {
    pub ffmpeg: FfmpegConfig,
    pub ffprobe: String,
    pub work_dir: PathBuf,
    pub segment_secs: u32,
    pub list_size: u32,
    /// How long `play` waits for the first segments.
    pub start_timeout: Duration,
    /// A viewer that has fetched nothing for this long is gone.
    pub session_idle: Duration,
    /// A run nobody watches is stopped after this long.
    pub run_grace: Duration,
}

impl LiveConfig {
    pub fn new(ffmpeg: FfmpegConfig, ffprobe: String, work_dir: PathBuf) -> Self {
        Self { ffmpeg, ffprobe, work_dir, segment_secs: 2, list_size: 8, start_timeout: Duration::from_secs(45), session_idle: Duration::from_secs(30), run_grace: Duration::from_secs(10) }
    }
}

/// What `play` needs to know about the channel.
#[derive(Debug, Clone)]
pub struct ChannelRef {
    pub id: i64,
    pub name: String,
    pub tuner_id: i64,
    pub tuner_name: String,
    pub tuner_count: usize,
    pub url: String,
}

#[derive(Debug)]
pub enum LiveError {
    /// Every tuner slot is in use by other channels.
    Busy { tuner: String, in_use: usize, count: usize },
    Failed(String),
}

impl std::fmt::Display for LiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy { tuner, in_use, count } => write!(f, "all {count} tuner slots of {tuner} are busy ({in_use} in use)"),
            Self::Failed(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for LiveError {}

#[derive(Debug, Clone)]
pub struct LiveSession {
    pub id: String,
    pub channel_id: i64,
    pub method: &'static str,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunInfo {
    pub channel_id: String,
    pub tuner_id: String,
    pub viewers: usize,
    pub method: String,
    pub started_secs_ago: u64,
}

struct Run {
    key: String,
    channel_id: i64,
    tuner_id: i64,
    dir: PathBuf,
    started: Instant,
    child: Mutex<Option<Child>>,
    ready: OnceCell<Result<(), String>>,
    decision: OnceLock<LiveDecision>,
    empty_since: Mutex<Option<Instant>>,
}

struct Sess {
    run: Arc<Run>,
    last_seen: Instant,
}

/// How long a probed codec/height is trusted.
const PROBE_TTL: Duration = Duration::from_secs(24 * 3600);

/// When a channel was probed, and the video codec and height found.
type ProbeEntry = (Instant, Option<String>, Option<i32>);

#[derive(Default)]
struct State {
    sessions: HashMap<String, Sess>,
    runs: HashMap<String, Arc<Run>>,
}

pub struct LiveManager {
    cfg: LiveConfig,
    slots: Arc<Slots>,
    state: Mutex<State>,
    probes: Mutex<HashMap<i64, ProbeEntry>>,
}

fn profile_sig(p: Option<&ClientProfile>) -> String {
    match p {
        None => "default".into(),
        Some(p) => {
            let mut v: Vec<String> = p.video_codecs.iter().map(|c| tachyon_playback::profile::norm_codec(c)).collect();
            v.sort();
            v.dedup();
            format!("{}|{:?}|{:?}|{}", v.join(","), p.max_height, p.max_bitrate_kbps, p.hls)
        }
    }
}

fn valid_file(name: &str) -> bool {
    name == "index.m3u8"
        || name == "init.mp4"
        || name.strip_prefix("seg_").and_then(|n| n.strip_suffix(".m4s")).is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

async fn kill_child(child: Option<Child>) {
    if let Some(mut c) = child {
        let _ = c.kill().await;
    }
}

impl LiveManager {
    pub fn new(cfg: LiveConfig, slots: Arc<Slots>) -> Arc<Self> {
        Arc::new(Self { cfg, slots, state: Mutex::new(State::default()), probes: Mutex::new(HashMap::new()) })
    }

    pub fn config(&self) -> &LiveConfig {
        &self.cfg
    }

    /// Channels with a live run on this tuner.
    pub fn live_channels(&self, tuner: i64) -> HashSet<i64> {
        self.state.lock().unwrap().runs.values().filter(|r| r.tuner_id == tuner).map(|r| r.channel_id).collect()
    }

    pub fn viewers(&self, tuner: i64) -> usize {
        let st = self.state.lock().unwrap();
        st.sessions.values().filter(|s| s.run.tuner_id == tuner).count()
    }

    pub fn runs(&self) -> Vec<RunInfo> {
        let st = self.state.lock().unwrap();
        st.runs
            .values()
            .map(|r| RunInfo {
                channel_id: r.channel_id.to_string(),
                tuner_id: r.tuner_id.to_string(),
                viewers: st.sessions.values().filter(|s| Arc::ptr_eq(&s.run, r)).count(),
                method: r.decision.get().map(|d| d.method().to_string()).unwrap_or_else(|| "starting".into()),
                started_secs_ago: r.started.elapsed().as_secs(),
            })
            .collect()
    }

    pub async fn play(self: &Arc<Self>, ch: &ChannelRef, profile: Option<&ClientProfile>) -> Result<LiveSession, LiveError> {
        let key = format!("{}:{}", ch.id, profile_sig(profile));
        let run = {
            let mut st = self.state.lock().unwrap();
            match st.runs.get(&key) {
                Some(r) => r.clone(),
                None => {
                    // a new ffmpeg needs a slot, unless this channel already holds one on the tuner
                    let mut used: HashSet<i64> = st.runs.values().filter(|r| r.tuner_id == ch.tuner_id).map(|r| r.channel_id).collect();
                    used.extend(self.slots.channels(ch.tuner_id));
                    if !used.contains(&ch.id) && used.len() >= ch.tuner_count {
                        return Err(LiveError::Busy { tuner: ch.tuner_name.clone(), in_use: used.len(), count: ch.tuner_count });
                    }
                    let id = hex::encode(rand::random::<[u8; 8]>());
                    let run = Arc::new(Run {
                        key: key.clone(),
                        channel_id: ch.id,
                        tuner_id: ch.tuner_id,
                        dir: self.cfg.work_dir.join(format!("live-{}-{id}", ch.id)),
                        started: Instant::now(),
                        child: Mutex::new(None),
                        ready: OnceCell::new(),
                        decision: OnceLock::new(),
                        empty_since: Mutex::new(None),
                    });
                    st.runs.insert(key.clone(), run.clone());
                    run
                }
            }
        };
        let sid = hex::encode(rand::random::<[u8; 12]>());
        {
            let mut st = self.state.lock().unwrap();
            st.sessions.insert(sid.clone(), Sess { run: run.clone(), last_seen: Instant::now() });
            *run.empty_since.lock().unwrap() = None;
        }
        let me = self.clone();
        let (r2, ch2, p2) = (run.clone(), ch.clone(), profile.cloned());
        let res = run.ready.get_or_init(|| async move { me.start_run(&r2, &ch2, p2.as_ref()).await }).await;
        match res {
            Ok(()) => {
                let d = run.decision.get().expect("decision set when the run started");
                Ok(LiveSession { id: sid, channel_id: ch.id, method: d.method(), reasons: d.reasons.clone() })
            }
            Err(e) => {
                self.stop(&sid).await;
                self.remove_run(&run).await;
                Err(LiveError::Failed(e.clone()))
            }
        }
    }

    fn cached_probe(&self, ch: &ChannelRef) -> Option<(Option<String>, Option<i32>)> {
        let probes = self.probes.lock().unwrap();
        probes.get(&ch.id).filter(|(at, _, _)| at.elapsed() < PROBE_TTL).map(|(_, c, h)| (c.clone(), *h))
    }

    /// Probes the first local output (fast, no tuner connection) to learn the source's codec and height.
    /// Only meaningful when the video is copied, so the output carries the source's codec.
    async fn probe_local(&self, run: &Run) -> Option<(String, Option<i32>)> {
        let init = run.dir.join("init.mp4");
        let res = run_ffprobe(&self.cfg.ffprobe, &init.to_string_lossy(), Duration::from_secs(5)).await;
        match res {
            Ok(p) => p.streams.iter().find(|s| s.kind == "video").map(|s| (s.codec.clone(), s.height)),
            Err(e) => {
                tracing::warn!(channel = run.channel_id, "probing the first segment failed ({e}); keeping the assumed H.264 decision");
                None
            }
        }
    }

    async fn spawn(&self, run: &Run, ch: &ChannelRef, decision: &LiveDecision) -> Result<(), String> {
        let _ = tokio::fs::remove_dir_all(&run.dir).await;
        tokio::fs::create_dir_all(&run.dir).await.map_err(|e| format!("creating {}: {e}", run.dir.display()))?;
        let args = live_hls_args(&self.cfg.ffmpeg, &LiveJob { input_url: &ch.url, out_dir: &run.dir, video: &decision.video, segment_secs: self.cfg.segment_secs, list_size: self.cfg.list_size });
        let log = std::fs::File::create(run.dir.join("ffmpeg.log")).map_err(|e| e.to_string())?;
        let child = Command::new(&self.cfg.ffmpeg.path)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("cannot run {}: {e}", self.cfg.ffmpeg.path))?;
        tracing::info!(channel = ch.id, method = decision.method(), "live run started");
        *run.child.lock().unwrap() = Some(child);
        Ok(())
    }

    /// Waits until the playlist has a segment, ffmpeg dies, or the start timeout passes.
    async fn wait_ready(&self, run: &Run, ch: &ChannelRef) -> Result<(), String> {
        let deadline = Instant::now() + self.cfg.start_timeout;
        loop {
            let exited = run.child.lock().unwrap().as_mut().and_then(|c| c.try_wait().ok().flatten());
            let playlist = tokio::fs::read_to_string(run.dir.join("index.m3u8")).await.unwrap_or_default();
            if playlist.matches("#EXTINF").count() >= READY_SEGMENTS {
                return Ok(());
            }
            if let Some(status) = exited {
                return Err(format!("{} ({}): ffmpeg exited ({status}) before the stream started: {}", ch.name, ch.tuner_name, tail_log(&run.dir).await));
            }
            if Instant::now() > deadline {
                return Err(format!("{} ({}) didn't send any video within {} s: {}", ch.name, ch.tuner_name, self.cfg.start_timeout.as_secs(), tail_log(&run.dir).await));
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    async fn start_run(&self, run: &Arc<Run>, ch: &ChannelRef, profile: Option<&ClientProfile>) -> Result<(), String> {
        // With a cached probe the decision is final. Without one nothing touches the tuner but
        // ffmpeg: assume H.264, and check the real codec on the first local segment.
        let cached = self.cached_probe(ch);
        let (codec, height) = cached.clone().unwrap_or((None, None));
        let mut decision = decide_live(profile, codec.as_deref(), height);
        self.spawn(run, ch, &decision).await?;
        self.wait_ready(run, ch).await?;
        if cached.is_none() && matches!(decision.video, LiveVideo::Copy { .. }) {
            if let Some((codec, height)) = self.probe_local(run).await {
                self.probes.lock().unwrap().insert(ch.id, (Instant::now(), Some(codec.clone()), height));
                if let Some(better) = restart_with(&decision, profile, Some(&codec), height) {
                    tracing::info!(channel = ch.id, codec, "restarting the live run: the stream is not what was assumed");
                    let old = run.child.lock().unwrap().take();
                    kill_child(old).await;
                    decision = better;
                    self.spawn(run, ch, &decision).await?;
                    self.wait_ready(run, ch).await?;
                }
            }
        }
        let _ = run.decision.set(decision);
        Ok(())
    }

    async fn remove_run(&self, run: &Arc<Run>) {
        {
            let mut st = self.state.lock().unwrap();
            if st.runs.get(&run.key).is_some_and(|r| Arc::ptr_eq(r, run)) {
                st.runs.remove(&run.key);
            }
            st.sessions.retain(|_, s| !Arc::ptr_eq(&s.run, run));
        }
        let child = run.child.lock().unwrap().take();
        kill_child(child).await;
        let _ = tokio::fs::remove_dir_all(&run.dir).await;
    }

    /// A viewer left. The run stops a few seconds later if nobody else is watching.
    pub async fn stop(&self, session: &str) {
        let mut st = self.state.lock().unwrap();
        if let Some(s) = st.sessions.remove(session) {
            let run = s.run;
            if !st.sessions.values().any(|o| Arc::ptr_eq(&o.run, &run)) {
                *run.empty_since.lock().unwrap() = Some(Instant::now());
            }
        }
    }

    pub fn has_session(&self, session: &str) -> bool {
        self.state.lock().unwrap().sessions.contains_key(session)
    }

    /// A playlist, init segment or media segment of a session's run.
    pub async fn file(&self, session: &str, name: &str) -> Result<(Bytes, &'static str), FetchError> {
        if !valid_file(name) {
            return Err(FetchError::NotFound);
        }
        let dir = {
            let mut st = self.state.lock().unwrap();
            let s = st.sessions.get_mut(session).ok_or(FetchError::NotFound)?;
            s.last_seen = Instant::now();
            s.run.dir.clone()
        };
        let bytes = tokio::fs::read(dir.join(name)).await.map_err(|_| FetchError::NotFound)?;
        let ct = if name.ends_with(".m3u8") { "application/vnd.apple.mpegurl" } else { "video/mp4" };
        Ok((Bytes::from(bytes), ct))
    }

    /// Stops runs on `tuner` that are not on `keep_channel` (oldest first) until a slot is free.
    /// Used when a recording starts on a tuner that live viewers fill.
    pub async fn make_room(&self, tuner: i64, count: usize, keep_channel: i64) {
        loop {
            let victim = {
                let st = self.state.lock().unwrap();
                let mut used: HashSet<i64> = st.runs.values().filter(|r| r.tuner_id == tuner).map(|r| r.channel_id).collect();
                used.extend(self.slots.channels(tuner));
                if used.contains(&keep_channel) || used.len() < count {
                    return;
                }
                st.runs.values().filter(|r| r.tuner_id == tuner && r.channel_id != keep_channel).min_by_key(|r| r.started).cloned()
            };
            match victim {
                Some(r) => {
                    tracing::info!(channel = r.channel_id, "stopping live viewers: a recording needs the tuner");
                    self.remove_run(&r).await;
                }
                None => return,
            }
        }
    }

    /// Drops idle viewers, stops runs nobody watches, and cleans up runs whose ffmpeg died.
    pub async fn sweep(&self) {
        let mut dead = vec![];
        {
            let mut st = self.state.lock().unwrap();
            let idle = self.cfg.session_idle;
            st.sessions.retain(|_, s| s.last_seen.elapsed() < idle);
            let runs: Vec<Arc<Run>> = st.runs.values().cloned().collect();
            for r in runs {
                let viewers = st.sessions.values().any(|s| Arc::ptr_eq(&s.run, &r));
                let exited = r.ready.get().is_some_and(|ok| ok.is_ok()) && r.child.lock().unwrap().as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(Some(_))));
                let mut empty = r.empty_since.lock().unwrap();
                if viewers {
                    *empty = None;
                } else if empty.is_none() {
                    *empty = Some(Instant::now());
                }
                if exited || empty.is_some_and(|t| t.elapsed() >= self.cfg.run_grace) {
                    dead.push(r.clone());
                }
            }
        }
        for r in dead {
            tracing::info!(channel = r.channel_id, "live run stopped");
            self.remove_run(&r).await;
        }
    }

    /// Stops everything (shutdown).
    pub async fn stop_all(&self) {
        let runs: Vec<Arc<Run>> = self.state.lock().unwrap().runs.values().cloned().collect();
        for r in runs {
            self.remove_run(&r).await;
        }
    }
}

/// Segments in the playlist before `play` returns.
const READY_SEGMENTS: usize = 1;

/// Given what the first segment revealed about the source, `Some(decision)` when the run must
/// restart with it, `None` when the current decision still holds.
fn restart_with(current: &LiveDecision, profile: Option<&ClientProfile>, codec: Option<&str>, height: Option<i32>) -> Option<LiveDecision> {
    let better = decide_live(profile, codec, height);
    (&better != current).then_some(better)
}

async fn tail_log(dir: &std::path::Path) -> String {
    let log = tokio::fs::read_to_string(dir.join("ffmpeg.log")).await.unwrap_or_default();
    let lines: Vec<&str> = log.lines().rev().take(3).collect();
    lines.into_iter().rev().collect::<Vec<_>>().join(" | ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_are_checked() {
        assert!(valid_file("index.m3u8") && valid_file("init.mp4") && valid_file("seg_00012.m4s"));
        assert!(!valid_file("../index.m3u8") && !valid_file("seg_.m4s") && !valid_file("seg_1a.m4s") && !valid_file("ffmpeg.log") && !valid_file("a/b.m4s"));
    }

    #[test]
    fn profiles_share_a_run_when_equivalent() {
        let a = ClientProfile { video_codecs: vec!["H264".into(), "avc".into()], hls: true, ..Default::default() };
        let b = ClientProfile { video_codecs: vec!["h264".into()], hls: true, ..Default::default() };
        assert_eq!(profile_sig(Some(&a)), profile_sig(Some(&b)));
        assert_ne!(profile_sig(Some(&a)), profile_sig(None));
    }

    #[test]
    fn restart_only_when_the_decision_changes() {
        let p = ClientProfile { video_codecs: vec!["h264".into()], hls: true, max_height: Some(720), ..Default::default() };
        let current = decide_live(Some(&p), None, None);
        assert_eq!(current.method(), "remux");
        assert!(restart_with(&current, Some(&p), Some("h264"), Some(576)).is_none());
        assert_eq!(restart_with(&current, Some(&p), Some("h264"), Some(1080)).unwrap().method(), "transcode");
        assert_eq!(restart_with(&current, Some(&p), Some("hevc"), Some(720)).unwrap().method(), "transcode");
        let any = ClientProfile { video_codecs: vec!["h264".into(), "hevc".into()], hls: true, ..Default::default() };
        let cur = decide_live(Some(&any), None, None);
        assert_eq!(restart_with(&cur, Some(&any), Some("hevc"), None).unwrap().video, LiveVideo::Copy { hevc: true });
        assert!(restart_with(&cur, Some(&any), Some("h264"), Some(1080)).is_none());
    }
}
