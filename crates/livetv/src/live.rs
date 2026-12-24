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
use tachyon_playback::live::{
    decide_live, interlaced_from_field_order, live_hls_args, LiveAudio, LiveDecision, LiveJob,
    LiveSource, LiveVideo,
};
use tachyon_playback::probe::{run_ffprobe, run_ffprobe_with};
use tachyon_playback::{ClientProfile, FetchError};
use tokio::process::{Child, Command};
use tokio::sync::OnceCell;

use crate::hdhr::{map_tuner_error, TunerError};
use crate::m3u::{ffmpeg_header_args, insert_input_args, split_stream_url};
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
        Self {
            ffmpeg,
            ffprobe,
            work_dir,
            segment_secs: 2,
            list_size: 8,
            start_timeout: Duration::from_secs(45),
            session_idle: Duration::from_secs(30),
            run_grace: Duration::from_secs(10),
        }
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
    /// What the tuner's lineup says the stream carries (ffprobe names), if it says.
    pub video_hint: Option<String>,
    pub audio_hint: Option<String>,
    /// A real HDHomeRun-style device: a failed start is diagnosed against its HTTP error headers.
    pub hdhr: bool,
    /// The server's audio languages (ISO 639-1): a channel with several audio tracks offers
    /// these first.
    pub audio_langs: Vec<String>,
}

#[derive(Debug)]
pub enum LiveError {
    /// Every tuner slot is in use by other channels.
    Busy {
        tuner: String,
        in_use: usize,
        count: usize,
    },
    /// The device itself says its tuners are taken (HTTP 503, `X-HDHomeRun-Error` 805, 806, 807).
    TunerBusy(String),
    Failed(String),
}

impl std::fmt::Display for LiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy {
                tuner,
                in_use,
                count,
            } => write!(
                f,
                "all {count} tuner slots of {tuner} are busy ({in_use} in use)"
            ),
            Self::TunerBusy(m) | Self::Failed(m) => write!(f, "{m}"),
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

/// One viewer of a live channel, for the admin's Now Playing.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewerInfo {
    pub session: String,
    pub channel_id: i64,
    pub tuner_id: i64,
    pub method: String,
    pub idle_secs: u64,
}

struct Run {
    key: String,
    channel_id: i64,
    tuner_id: i64,
    dir: PathBuf,
    started: Instant,
    child: Mutex<Option<Child>>,
    ready: OnceCell<Result<(), StartErr>>,
    decision: OnceLock<LiveDecision>,
    empty_since: Mutex<Option<Instant>>,
    /// Passed through as the channel sends it (see `hlsproxy`), instead of an ffmpeg run.
    proxy: OnceLock<Arc<crate::hlsproxy::Proxy>>,
}

impl Run {
    fn method(&self) -> &'static str {
        if self.proxy.get().is_some() {
            "direct"
        } else {
            self.decision
                .get()
                .map(|d| d.method())
                .unwrap_or("starting")
        }
    }
}

/// Why a run did not start.
#[derive(Debug, Clone)]
enum StartErr {
    Busy(String),
    Failed(String),
}

struct Sess {
    run: Arc<Run>,
    last_seen: Instant,
}

/// How long a probed codec/height is trusted.
const PROBE_TTL: Duration = Duration::from_secs(24 * 3600);

/// When a channel was probed, and what was found.
type ProbeEntry = (Instant, LiveSource);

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
    http: reqwest::Client,
}

fn profile_sig(p: Option<&ClientProfile>) -> String {
    match p {
        None => "default".into(),
        Some(p) => {
            let mut v: Vec<String> = p
                .video_codecs
                .iter()
                .map(|c| tachyon_playback::profile::norm_codec(c))
                .collect();
            v.sort();
            v.dedup();
            // only the audio codecs that change the decision (AC-3 and E-AC-3 are copied when listed)
            let mut a: Vec<String> = ["ac3", "eac3"]
                .into_iter()
                .filter(|c| p.lists_audio(c))
                .map(str::to_string)
                .collect();
            a.sort();
            format!(
                "{}|{:?}|{:?}|{}|{}",
                v.join(","),
                p.max_height,
                p.max_bitrate_kbps,
                p.hls,
                a.join(",")
            )
        }
    }
}

fn valid_file(name: &str) -> bool {
    name == "index.m3u8"
        || name == "init.mp4"
        || name
            .strip_prefix("seg_")
            .and_then(|n| n.strip_suffix(".m4s"))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

async fn kill_child(child: Option<Child>) {
    if let Some(mut c) = child {
        let _ = c.kill().await;
    }
}

impl LiveManager {
    pub fn new(cfg: LiveConfig, slots: Arc<Slots>) -> Arc<Self> {
        Arc::new(Self {
            cfg,
            slots,
            state: Mutex::new(State::default()),
            probes: Mutex::new(HashMap::new()),
            http: reqwest::Client::new(),
        })
    }

    pub fn config(&self) -> &LiveConfig {
        &self.cfg
    }

    /// Channels with a live run on this tuner.
    pub fn live_channels(&self, tuner: i64) -> HashSet<i64> {
        self.state
            .lock()
            .unwrap()
            .runs
            .values()
            .filter(|r| r.tuner_id == tuner)
            .map(|r| r.channel_id)
            .collect()
    }

    pub fn viewers(&self, tuner: i64) -> usize {
        let st = self.state.lock().unwrap();
        st.sessions
            .values()
            .filter(|s| s.run.tuner_id == tuner)
            .count()
    }

    pub fn runs(&self) -> Vec<RunInfo> {
        let st = self.state.lock().unwrap();
        st.runs
            .values()
            .map(|r| RunInfo {
                channel_id: r.channel_id.to_string(),
                tuner_id: r.tuner_id.to_string(),
                viewers: st
                    .sessions
                    .values()
                    .filter(|s| Arc::ptr_eq(&s.run, r))
                    .count(),
                method: r.method().to_string(),
                started_secs_ago: r.started.elapsed().as_secs(),
            })
            .collect()
    }

    pub async fn play(
        self: &Arc<Self>,
        ch: &ChannelRef,
        profile: Option<&ClientProfile>,
    ) -> Result<LiveSession, LiveError> {
        let key = format!("{}:{}", ch.id, profile_sig(profile));
        let run = {
            let mut st = self.state.lock().unwrap();
            match st.runs.get(&key) {
                Some(r) => r.clone(),
                None => {
                    // a new ffmpeg needs a slot, unless this channel already holds one on the tuner
                    let mut used: HashSet<i64> = st
                        .runs
                        .values()
                        .filter(|r| r.tuner_id == ch.tuner_id)
                        .map(|r| r.channel_id)
                        .collect();
                    used.extend(self.slots.channels(ch.tuner_id));
                    if !used.contains(&ch.id) && used.len() >= ch.tuner_count {
                        return Err(LiveError::Busy {
                            tuner: ch.tuner_name.clone(),
                            in_use: used.len(),
                            count: ch.tuner_count,
                        });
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
                        proxy: OnceLock::new(),
                    });
                    st.runs.insert(key.clone(), run.clone());
                    run
                }
            }
        };
        let sid = hex::encode(rand::random::<[u8; 12]>());
        {
            let mut st = self.state.lock().unwrap();
            st.sessions.insert(
                sid.clone(),
                Sess {
                    run: run.clone(),
                    last_seen: Instant::now(),
                },
            );
            *run.empty_since.lock().unwrap() = None;
        }
        let me = self.clone();
        let (r2, ch2, p2) = (run.clone(), ch.clone(), profile.cloned());
        let res = run
            .ready
            .get_or_init(|| async move { me.start_run(&r2, &ch2, p2.as_ref()).await })
            .await;
        match res {
            Ok(()) => {
                let d = run
                    .decision
                    .get()
                    .expect("decision set when the run started");
                Ok(LiveSession {
                    id: sid,
                    channel_id: ch.id,
                    method: run.method(),
                    reasons: d.reasons.clone(),
                })
            }
            Err(e) => {
                self.stop(&sid).await;
                self.remove_run(&run).await;
                Err(match e {
                    StartErr::Busy(m) => LiveError::TunerBusy(m.clone()),
                    StartErr::Failed(m) => LiveError::Failed(m.clone()),
                })
            }
        }
    }

    fn cached_probe(&self, ch: &ChannelRef) -> Option<LiveSource> {
        let probes = self.probes.lock().unwrap();
        probes
            .get(&ch.id)
            .filter(|(at, _)| at.elapsed() < PROBE_TTL)
            .map(|(_, s)| s.clone())
    }

    /// Probes the first local output (fast, no tuner connection): the playlist, whose frames
    /// reveal the field order, or the init segment. Only meaningful when the video is copied, so
    /// the output carries the source's picture.
    async fn probe_local(&self, run: &Run) -> Option<LiveSource> {
        for name in ["index.m3u8", "init.mp4"] {
            let path = run.dir.join(name);
            match run_ffprobe(
                &self.cfg.ffprobe,
                &path.to_string_lossy(),
                Duration::from_secs(5),
            )
            .await
            {
                Ok(p) => return source_from_probe(&p),
                Err(e) => tracing::debug!(channel = run.channel_id, "probing {name} failed: {e}"),
            }
        }
        tracing::warn!(
            channel = run.channel_id,
            "probing the first segment failed; keeping the decision made from the lineup"
        );
        None
    }

    /// Probes the tuner's own stream (used only after a start failed, when ffmpeg no longer holds a tuner).
    async fn probe_input(&self, ch: &ChannelRef) -> Option<LiveSource> {
        let (url, headers) = split_stream_url(&ch.url);
        match run_ffprobe_with(
            &self.cfg.ffprobe,
            &url,
            &ffmpeg_header_args(&headers),
            Duration::from_secs(12),
        )
        .await
        {
            Ok(p) => source_from_probe(&p),
            Err(e) => {
                tracing::debug!(channel = ch.id, "probing the stream failed: {e}");
                None
            }
        }
    }

    /// After a failed start on a real tuner: asks it again, to learn why (all tuners in use,
    /// no signal, ...). `None` when it streams happily now or the channel is not on such a device.
    async fn diagnose(&self, ch: &ChannelRef) -> Option<StartErr> {
        if !ch.hdhr {
            return None;
        }
        let (url, headers) = split_stream_url(&ch.url);
        let mut req = self.http.get(&url).timeout(Duration::from_secs(6));
        for (k, v) in &headers {
            req = req.header(k.as_str(), v.as_str());
        }
        let res = req.send().await.ok()?;
        let status = res.status().as_u16();
        let header = res
            .headers()
            .get("x-hdhomerun-error")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let body = if status >= 400 {
            res.text().await.unwrap_or_default()
        } else {
            String::new()
        };
        match map_tuner_error(status, header.as_deref(), &body)? {
            TunerError::Busy(m) => Some(StartErr::Busy(format!("{}: {m}", ch.tuner_name))),
            TunerError::Failed(m) => Some(StartErr::Failed(format!(
                "{} ({}): {m}",
                ch.name, ch.tuner_name
            ))),
        }
    }

    async fn spawn(
        &self,
        run: &Run,
        ch: &ChannelRef,
        decision: &LiveDecision,
    ) -> Result<(), String> {
        self.spawn_with(run, ch, decision, false, false).await
    }

    /// `patient`: give ffmpeg ten seconds and 20 MB to learn what the stream carries, for one that
    /// opened on an ad break or a slow segment. `compat`: the plainest arguments (ffmpeg picks
    /// the streams itself, no audio filter), for a stream whose layout the usual ones choke on.
    async fn spawn_with(
        &self,
        run: &Run,
        ch: &ChannelRef,
        decision: &LiveDecision,
        patient: bool,
        compat: bool,
    ) -> Result<(), String> {
        let _ = tokio::fs::remove_dir_all(&run.dir).await;
        tokio::fs::create_dir_all(&run.dir)
            .await
            .map_err(|e| format!("creating {}: {e}", run.dir.display()))?;
        // playlist-specified request headers (user agent, referer, cookie) go in front of the input
        let (input_url, headers) = split_stream_url(&ch.url);
        let mut args = live_hls_args(
            &self.cfg.ffmpeg,
            &LiveJob {
                input_url: &input_url,
                out_dir: &run.dir,
                video: &decision.video,
                audio: &decision.audio,
                segment_secs: self.cfg.segment_secs,
                list_size: self.cfg.list_size,
            },
        );
        insert_input_args(&mut args, ffmpeg_header_args(&headers));
        if patient {
            patient_probe(&mut args);
        }
        if compat {
            compat_args(&mut args);
        }
        let log = std::fs::File::create(run.dir.join("ffmpeg.log")).map_err(|e| e.to_string())?;
        let child = Command::new(&self.cfg.ffmpeg.path)
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| format!("cannot run {}: {e}", self.cfg.ffmpeg.path))?;
        tracing::info!(
            channel = ch.id,
            method = decision.method(),
            "live run started"
        );
        *run.child.lock().unwrap() = Some(child);
        Ok(())
    }

    /// Waits until the playlist has a segment, ffmpeg dies, or the start timeout passes.
    async fn wait_ready(&self, run: &Run, ch: &ChannelRef) -> Result<(), String> {
        let deadline = Instant::now() + self.cfg.start_timeout;
        loop {
            let exited = run
                .child
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|c| c.try_wait().ok().flatten());
            let playlist = tokio::fs::read_to_string(run.dir.join("index.m3u8"))
                .await
                .unwrap_or_default();
            if playlist.matches("#EXTINF").count() >= READY_SEGMENTS {
                return Ok(());
            }
            if let Some(status) = exited {
                let log = tail_log(&run.dir).await;
                if log.contains("Invalid data found when processing input") {
                    return Err(format!("{} ({}) answered but sent nothing playable; the channel may be off air right now. ({log})", ch.name, ch.tuner_name));
                }
                return Err(format!(
                    "{} ({}): ffmpeg exited ({status}) before the stream started: {log}",
                    ch.name, ch.tuner_name
                ));
            }
            if Instant::now() > deadline {
                return Err(format!(
                    "{} ({}) didn't send any video within {} s: {}",
                    ch.name,
                    ch.tuner_name,
                    self.cfg.start_timeout.as_secs(),
                    tail_log(&run.dir).await
                ));
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    async fn start_run(
        &self,
        run: &Arc<Run>,
        ch: &ChannelRef,
        profile: Option<&ClientProfile>,
    ) -> Result<(), StartErr> {
        // What is known up front: a probe from an earlier run, else the lineup's hints, else
        // nothing (H.264 is assumed and checked on the first local segment).
        let hinted = LiveSource {
            video_codec: ch.video_hint.clone(),
            audio_codec: ch.audio_hint.clone(),
            ..Default::default()
        };
        // FAST channels with separate audio or ad breaks: the player gets the channel's own HLS
        if !ch.hdhr && profile.is_none_or(|p| p.hls) {
            if let Some(proxy) = self.pass_through(ch).await {
                tracing::info!(channel = ch.id, "live channel passed through as it is sent");
                let _ = run.proxy.set(Arc::new(proxy));
                let _ = run.decision.set(LiveDecision {
                    video: LiveVideo::Copy { hevc: false },
                    audio: LiveAudio::Copy { codec: "aac".into() },
                    reasons: vec![
                        "played as the channel sends it (its adverts and audio tracks play best untouched)".into(),
                    ],
                });
                return Ok(());
            }
        }
        let cached = self.cached_probe(ch);
        let mut decision = decide(profile, cached.as_ref().unwrap_or(&hinted));
        self.spawn(run, ch, &decision)
            .await
            .map_err(StartErr::Failed)?;
        if let Err(first) = self.wait_ready(run, ch).await {
            let old = run.child.lock().unwrap().take();
            kill_child(old).await;
            if let Some(why) = self.diagnose(ch).await {
                return Err(why);
            }
            // It opened on something ffmpeg couldn't size up in two seconds (an ad break, a slow
            // first segment): the same again, with time to look. VLC and Kodi just keep going.
            let mut first = first;
            if undetermined(&first) {
                tracing::info!(channel = ch.id, "retrying the live run with a longer probe");
                self.spawn_with(run, ch, &decision, true, false)
                    .await
                    .map_err(StartErr::Failed)?;
                match self.wait_ready(run, ch).await {
                    Ok(()) => return Ok(()),
                    Err(e) => {
                        let old = run.child.lock().unwrap().take();
                        kill_child(old).await;
                        if !undetermined(&e) {
                            first = e;
                        }
                    }
                }
            }
            // "Output file does not contain any stream" or a filter that would not start: once
            // more with ffmpeg's own choice of streams and no audio filter, and time to look.
            if layout_trouble(&first) {
                tracing::info!(
                    channel = ch.id,
                    "retrying the live run with the plainest arguments"
                );
                self.spawn_with(run, ch, &decision, true, true)
                    .await
                    .map_err(StartErr::Failed)?;
                match self.wait_ready(run, ch).await {
                    Ok(()) => {
                        let _ = run.decision.set(decision);
                        return Ok(());
                    }
                    Err(e) => {
                        let old = run.child.lock().unwrap().take();
                        kill_child(old).await;
                        first = e;
                    }
                }
            }
            // ffmpeg may have choked on something the fMP4 muxer can't carry: look at the stream itself
            let better = match (&cached, self.probe_input(ch).await) {
                (None, Some(src)) => {
                    self.probes
                        .lock()
                        .unwrap()
                        .insert(ch.id, (Instant::now(), src.clone()));
                    Some(decide(profile, &src)).filter(|d| *d != decision)
                }
                _ => None,
            };
            let Some(better) = better else {
                return Err(StartErr::Failed(first));
            };
            tracing::info!(
                channel = ch.id,
                "restarting the live run: the stream is not what was assumed"
            );
            decision = better;
            self.spawn(run, ch, &decision)
                .await
                .map_err(StartErr::Failed)?;
            self.wait_ready(run, ch).await.map_err(StartErr::Failed)?;
        } else if cached.is_none() && matches!(decision.video, LiveVideo::Copy { .. }) {
            if let Some(mut probed) = self.probe_local(run).await {
                // the output only shows the source's audio when it was copied
                probed.audio_codec = ch.audio_hint.clone().or(match &decision.audio {
                    LiveAudio::Copy { codec } => Some(codec.clone()),
                    LiveAudio::Aac => None,
                });
                self.probes
                    .lock()
                    .unwrap()
                    .insert(ch.id, (Instant::now(), probed.clone()));
                if let Some(better) = restart_with(&decision, profile, &probed) {
                    tracing::info!(channel = ch.id, codec = ?probed.video_codec, interlaced = ?probed.interlaced, "restarting the live run: the stream is not what was assumed");
                    let old = run.child.lock().unwrap().take();
                    kill_child(old).await;
                    decision = better;
                    self.spawn(run, ch, &decision)
                        .await
                        .map_err(StartErr::Failed)?;
                    self.wait_ready(run, ch).await.map_err(StartErr::Failed)?;
                }
            }
        }
        let _ = run.decision.set(decision);
        Ok(())
    }

    /// Fetches `url` with the channel's request headers; the final address (after redirects),
    /// its content type and its bytes.
    async fn fetch_upstream(
        &self,
        url: &str,
        headers: &[(String, String)],
        timeout: Duration,
    ) -> Result<(reqwest::Url, Option<String>, Bytes), String> {
        let mut req = self.http.get(url).timeout(timeout);
        // some providers refuse a request with no user agent (Pluto TV answers 400)
        if !headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("user-agent"))
        {
            req = req.header(
                reqwest::header::USER_AGENT,
                concat!("Tachyon/", env!("CARGO_PKG_VERSION")),
            );
        }
        for (k, v) in headers {
            req = req.header(k.as_str(), v.as_str());
        }
        let r = req.send().await.map_err(|e| e.to_string())?;
        if !r.status().is_success() {
            return Err(format!("the channel answered {}", r.status()));
        }
        let final_url = r.url().clone();
        let ct = r
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let b = r.bytes().await.map_err(|e| e.to_string())?;
        Ok((final_url, ct, b))
    }

    /// A pass-through for an HLS channel that ffmpeg would repackage badly (see `hlsproxy`).
    async fn pass_through(&self, ch: &ChannelRef) -> Option<crate::hlsproxy::Proxy> {
        let (url, headers) = split_stream_url(&ch.url);
        let path = url.split(['?', '#']).next().unwrap_or("");
        if !(url.starts_with("http://") || url.starts_with("https://")) || !path.ends_with(".m3u8")
        {
            return None;
        }
        let (base, _, body) = self
            .fetch_upstream(&url, &headers, Duration::from_secs(8))
            .await
            .ok()?;
        let master = String::from_utf8_lossy(&body).into_owned();
        if !master.starts_with("#EXTM3U") {
            return None;
        }
        let media = match crate::hlsproxy::first_variant(&master, &base) {
            Some(v) => self
                .fetch_upstream(v.as_str(), &headers, Duration::from_secs(8))
                .await
                .ok()
                .map(|(_, _, b)| String::from_utf8_lossy(&b).into_owned()),
            // a media playlist itself
            None => Some(master.clone()),
        };
        crate::hlsproxy::wants_pass_through(&master, media.as_deref())
            .then(|| crate::hlsproxy::Proxy::new(url, headers, ch.audio_langs.clone()))
    }

    /// A file of a passed-through session: the channel's playlist or anything it names.
    async fn proxied(
        &self,
        proxy: &crate::hlsproxy::Proxy,
        name: &str,
    ) -> Result<(Bytes, &'static str), FetchError> {
        let url = if name == "index.m3u8" {
            proxy.master.clone()
        } else {
            proxy.url_for(name).ok_or(FetchError::NotFound)?
        };
        let (base, ct, body) = self
            .fetch_upstream(&url, &proxy.headers, Duration::from_secs(20))
            .await
            .map_err(FetchError::Failed)?;
        let is_playlist = name.ends_with(".m3u8")
            || ct.as_deref().is_some_and(|c| c.contains("mpegurl"))
            || body.starts_with(b"#EXTM3U");
        if is_playlist {
            let text = String::from_utf8_lossy(&body);
            return Ok((
                Bytes::from(proxy.rewrite(&text, &base)),
                "application/vnd.apple.mpegurl",
            ));
        }
        Ok((body, crate::hlsproxy::content_type(name, ct.as_deref())))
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

    /// Ends a viewer's session by an admin's order: unlike [`Self::stop`], the run (ffmpeg and
    /// the tuner slot it holds) goes at once when nobody else is watching it, instead of after
    /// the grace period. Whether the session existed.
    pub async fn stop_now(&self, session: &str) -> bool {
        let empty_run = {
            let mut st = self.state.lock().unwrap();
            let Some(s) = st.sessions.remove(session) else {
                return false;
            };
            let run = s.run;
            (!st.sessions.values().any(|o| Arc::ptr_eq(&o.run, &run))).then_some(run)
        };
        if let Some(run) = empty_run {
            tracing::info!(channel = run.channel_id, "live run stopped by an admin");
            self.remove_run(&run).await;
        }
        true
    }

    /// Everyone watching a live channel through ffmpeg or a pass-through right now.
    pub fn viewers_list(&self) -> Vec<ViewerInfo> {
        let st = self.state.lock().unwrap();
        st.sessions
            .iter()
            .map(|(id, s)| ViewerInfo {
                session: id.clone(),
                channel_id: s.run.channel_id,
                tuner_id: s.run.tuner_id,
                method: s.run.method().to_string(),
                idle_secs: s.last_seen.elapsed().as_secs(),
            })
            .collect()
    }

    /// A playlist, init segment or media segment of a session's run.
    pub async fn file(
        &self,
        session: &str,
        name: &str,
    ) -> Result<(Bytes, &'static str), FetchError> {
        let (dir, proxy) = {
            let mut st = self.state.lock().unwrap();
            let s = st.sessions.get_mut(session).ok_or(FetchError::NotFound)?;
            s.last_seen = Instant::now();
            (s.run.dir.clone(), s.run.proxy.get().cloned())
        };
        if let Some(p) = proxy {
            if name != "index.m3u8" && !crate::hlsproxy::is_proxy_name(name) {
                return Err(FetchError::NotFound);
            }
            return self.proxied(&p, name).await;
        }
        if !valid_file(name) {
            return Err(FetchError::NotFound);
        }
        let bytes = tokio::fs::read(dir.join(name))
            .await
            .map_err(|_| FetchError::NotFound)?;
        let ct = if name.ends_with(".m3u8") {
            "application/vnd.apple.mpegurl"
        } else {
            "video/mp4"
        };
        Ok((Bytes::from(bytes), ct))
    }

    /// Stops runs on `tuner` that are not on `keep_channel` (oldest first) until a slot is free.
    /// Used when a recording starts on a tuner that live viewers fill.
    pub async fn make_room(&self, tuner: i64, count: usize, keep_channel: i64) {
        loop {
            let victim = {
                let st = self.state.lock().unwrap();
                let mut used: HashSet<i64> = st
                    .runs
                    .values()
                    .filter(|r| r.tuner_id == tuner)
                    .map(|r| r.channel_id)
                    .collect();
                used.extend(self.slots.channels(tuner));
                if used.contains(&keep_channel) || used.len() < count {
                    return;
                }
                st.runs
                    .values()
                    .filter(|r| r.tuner_id == tuner && r.channel_id != keep_channel)
                    .min_by_key(|r| r.started)
                    .cloned()
            };
            match victim {
                Some(r) => {
                    tracing::info!(
                        channel = r.channel_id,
                        "stopping live viewers: a recording needs the tuner"
                    );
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
                let exited = r.ready.get().is_some_and(|ok| ok.is_ok())
                    && r.child
                        .lock()
                        .unwrap()
                        .as_mut()
                        .is_some_and(|c| matches!(c.try_wait(), Ok(Some(_))));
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
fn restart_with(
    current: &LiveDecision,
    profile: Option<&ClientProfile>,
    src: &LiveSource,
) -> Option<LiveDecision> {
    let better = decide(profile, src);
    let mut current = current.clone();
    resync_audio(&mut current);
    (better != current).then_some(better)
}

/// The decision for a live run that goes through ffmpeg: the audio is always re-timed.
fn decide(profile: Option<&ClientProfile>, src: &LiveSource) -> LiveDecision {
    let mut d = decide_live(profile, src);
    resync_audio(&mut d);
    d
}

/// Copied audio keeps the source's timestamps, and broadcast and internet streams jump (ad
/// breaks, splices, a dropped packet): the sound drifts away from the picture and stays there.
/// Re-encoding it to AAC with `aresample=async` stretches it back onto the clock; it costs
/// little and every player takes AAC.
fn resync_audio(d: &mut LiveDecision) {
    if matches!(d.audio, LiveAudio::Copy { .. }) {
        d.audio = LiveAudio::Aac;
        d.reasons
            .push("audio re-timed to stay in sync with the picture".into());
    }
}

/// The first video and audio stream of a probe as a source description.
fn source_from_probe(p: &tachyon_playback::probe::ProbeResult) -> Option<LiveSource> {
    let v = p.streams.iter().find(|s| s.kind == "video")?;
    Some(LiveSource {
        video_codec: Some(v.codec.clone()),
        height: v.height,
        interlaced: interlaced_from_field_order(v.field_order.as_deref()),
        audio_codec: p
            .streams
            .iter()
            .find(|s| s.kind == "audio")
            .map(|s| s.codec.clone()),
    })
}

async fn tail_log(dir: &std::path::Path) -> String {
    let log = tokio::fs::read_to_string(dir.join("ffmpeg.log"))
        .await
        .unwrap_or_default();
    let lines: Vec<&str> = log.lines().rev().take(3).collect();
    lines.into_iter().rev().collect::<Vec<_>>().join(" | ")
}

/// ffmpeg gave up before it knew the stream's picture size or sound rate.
fn undetermined(err: &str) -> bool {
    [
        "dimensions not set",
        "sample rate not set",
        "Could not find codec parameters",
        "unspecified size",
        "Could not write header",
        // the probe window saw no picture and no sound yet (an ad break, a slow start)
        "does not contain any stream",
    ]
    .iter()
    .any(|m| err.contains(m))
}

/// ffmpeg could not build its output from what the stream carries: nothing was mapped, or a
/// filter would not take the stream's channel layout.
fn layout_trouble(err: &str) -> bool {
    [
        "does not contain any stream",
        "Error initializing filter",
        "Error reinitializing filters",
        "Error while filtering",
        "Impossible to convert between the formats",
        "Cannot find a matching stream for unlabeled input pad",
    ]
    .iter()
    .any(|m| err.contains(m))
}

/// The plainest arguments: no `-map` (ffmpeg picks the best picture and sound itself) and no
/// audio filter (the AAC encoder still makes stereo).
fn compat_args(args: &mut Vec<String>) {
    let mut out = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        let drop_pair = (args[i] == "-map" && args.get(i + 1).is_some_and(|v| v.ends_with('?')))
            || args[i] == "-af";
        if drop_pair {
            i += 2;
        } else {
            out.push(std::mem::take(&mut args[i]));
            i += 1;
        }
    }
    *args = out;
}

/// Ten seconds and 20 MB to learn the stream, in place of the quick look.
fn patient_probe(args: &mut [String]) {
    for i in 0..args.len().saturating_sub(1) {
        match args[i].as_str() {
            "-analyzeduration" => args[i + 1] = "10000000".into(),
            "-probesize" => args[i + 1] = "20000000".into(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_stream_with_no_usable_streams_is_retried_plainly() {
        let e = "Sky News Now (x): ffmpeg exited (exit status: 234) before the stream started: [out#0/hls @ 0x1] Output file does not contain any stream | Error opening output files: Invalid argument";
        assert!(super::undetermined(e));
        assert!(super::layout_trouble(e));
        assert!(super::layout_trouble(
            "Error initializing filter 'aresample'"
        ));
        assert!(!super::layout_trouble("Server returned 403 Forbidden"));
        let mut a: Vec<String> = [
            "-i",
            "u",
            "-map",
            "0:v:0?",
            "-map",
            "0:a:0?",
            "-sn",
            "-c:a",
            "aac",
            "-ac",
            "2",
            "-af",
            "aresample=async=1000",
            "-f",
            "hls",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        super::compat_args(&mut a);
        assert_eq!(a.join(" "), "-i u -sn -c:a aac -ac 2 -f hls");
    }

    #[test]
    fn a_stream_that_opened_on_an_ad_gets_a_longer_look() {
        assert!(super::undetermined("Pluto TV (PlutoTV): ffmpeg exited (exit status: 1) before the stream started: [null @ 0x1] dimensions not set"));
        assert!(super::undetermined("x: sample rate not set"));
        assert!(!super::undetermined("Server returned 403 Forbidden"));
        let mut a: Vec<String> = [
            "-fflags",
            "+genpts",
            "-analyzeduration",
            "2000000",
            "-probesize",
            "4000000",
            "-i",
            "u",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        super::patient_probe(&mut a);
        assert_eq!(a[3], "10000000");
        assert_eq!(a[5], "20000000");
        assert_eq!(a[7], "u");
    }

    use super::*;

    #[test]
    fn live_audio_is_always_retimed() {
        let p = ClientProfile {
            video_codecs: vec!["h264".into()],
            audio_codecs: vec!["aac".into()],
            hls: true,
            ..Default::default()
        };
        let s = LiveSource {
            video_codec: Some("h264".into()),
            audio_codec: Some("aac".into()),
            ..Default::default()
        };
        assert!(matches!(
            decide_live(Some(&p), &s).audio,
            LiveAudio::Copy { .. }
        ));
        let d = decide(Some(&p), &s);
        assert_eq!(d.audio, LiveAudio::Aac);
        assert_eq!(d.method(), "remux", "the picture is still copied");
    }

    #[test]
    fn file_names_are_checked() {
        assert!(valid_file("index.m3u8") && valid_file("init.mp4") && valid_file("seg_00012.m4s"));
        assert!(
            !valid_file("../index.m3u8")
                && !valid_file("seg_.m4s")
                && !valid_file("seg_1a.m4s")
                && !valid_file("ffmpeg.log")
                && !valid_file("a/b.m4s")
        );
    }

    #[test]
    fn profiles_share_a_run_when_equivalent() {
        let a = ClientProfile {
            video_codecs: vec!["H264".into(), "avc".into()],
            hls: true,
            ..Default::default()
        };
        let b = ClientProfile {
            video_codecs: vec!["h264".into()],
            hls: true,
            ..Default::default()
        };
        assert_eq!(profile_sig(Some(&a)), profile_sig(Some(&b)));
        assert_ne!(profile_sig(Some(&a)), profile_sig(None));
    }

    fn src(v: Option<&str>, h: Option<i32>, interlaced: Option<bool>) -> LiveSource {
        LiveSource {
            video_codec: v.map(str::to_string),
            height: h,
            interlaced,
            audio_codec: None,
        }
    }

    #[test]
    fn restart_only_when_the_decision_changes() {
        let p = ClientProfile {
            video_codecs: vec!["h264".into()],
            hls: true,
            max_height: Some(720),
            ..Default::default()
        };
        let current = decide_live(Some(&p), &LiveSource::default());
        assert_eq!(current.method(), "remux");
        assert!(restart_with(
            &current,
            Some(&p),
            &src(Some("h264"), Some(576), Some(false))
        )
        .is_none());
        assert_eq!(
            restart_with(&current, Some(&p), &src(Some("h264"), Some(1080), None))
                .unwrap()
                .method(),
            "transcode"
        );
        assert_eq!(
            restart_with(&current, Some(&p), &src(Some("hevc"), Some(720), None))
                .unwrap()
                .method(),
            "transcode"
        );
        // interlaced H.264 that was assumed progressive: restart with deinterlacing
        let d = restart_with(
            &current,
            Some(&p),
            &src(Some("h264"), Some(576), Some(true)),
        )
        .unwrap();
        assert!(matches!(
            d.video,
            LiveVideo::Encode {
                deinterlace: true,
                ..
            }
        ));
        let any = ClientProfile {
            video_codecs: vec!["h264".into(), "hevc".into()],
            hls: true,
            ..Default::default()
        };
        let cur = decide_live(Some(&any), &LiveSource::default());
        assert_eq!(
            restart_with(&cur, Some(&any), &src(Some("hevc"), None, None))
                .unwrap()
                .video,
            LiveVideo::Copy { hevc: true }
        );
        assert!(restart_with(
            &cur,
            Some(&any),
            &src(Some("h264"), Some(1080), Some(false))
        )
        .is_none());
    }

    #[test]
    fn probe_becomes_a_source() {
        let p = tachyon_playback::probe::parse_ffprobe(
            r#"{"format":{"format_name":"hls"},"streams":[
                {"index":0,"codec_type":"video","codec_name":"h264","height":1080,"field_order":"tt"},
                {"index":1,"codec_type":"audio","codec_name":"ac3","channels":6}]}"#,
        )
        .unwrap();
        let s = source_from_probe(&p).unwrap();
        assert_eq!(
            (
                s.video_codec.as_deref(),
                s.height,
                s.interlaced,
                s.audio_codec.as_deref()
            ),
            (Some("h264"), Some(1080), Some(true), Some("ac3"))
        );
    }

    #[test]
    fn audio_codecs_split_runs() {
        let a = ClientProfile {
            video_codecs: vec!["h264".into()],
            hls: true,
            ..Default::default()
        };
        let b = ClientProfile {
            audio_codecs: vec!["aac".into(), "ac3".into()],
            ..a.clone()
        };
        let c = ClientProfile {
            audio_codecs: vec!["aac".into(), "opus".into()],
            ..a.clone()
        };
        assert_ne!(profile_sig(Some(&a)), profile_sig(Some(&b)));
        assert_eq!(profile_sig(Some(&a)), profile_sig(Some(&c)));
    }
}
