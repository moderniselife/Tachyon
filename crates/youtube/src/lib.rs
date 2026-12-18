//! YouTube through Tachyon. yt-dlp (kept up to date in Tachyon's tools folder) lists feeds,
//! search results and channels and finds each video's stream addresses; ffmpeg copies the
//! picture and sound into HLS, read through a loopback server that fetches from YouTube in pieces
//! (a plain request is slowed to playback speed). Sign-ins are browser cookies, given per call:
//! the API layer decides whose (the profile's own, or the server's).

pub mod cookies;
pub mod model;
mod proxy;
mod session;
pub mod tools;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use rand::Rng;
use serde_json::Value;
use tokio::process::Command;
use tokio::sync::Semaphore;

pub use model::{ChannelInfo, Chapter, Entry, Listing, Video};
use model::{Stream, Streams};
use session::Session;
pub use tools::ToolStatus;

#[derive(Debug, Clone)]
pub struct YouTubeConfig {
    pub ffmpeg: String,
    /// Session folders and yt-dlp's cache.
    pub work_dir: PathBuf,
    /// Where yt-dlp is downloaded to.
    pub tools_dir: PathBuf,
    /// H.264 encoder for the rare video that can't be copied (`h264_nvenc`, `libx264`, …).
    pub encoder: String,
    /// Videos playing at once.
    pub max_sessions: usize,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum YtError {
    #[error("{0}")]
    NotReady(String),
    #[error(
        "YouTube wants a signed-in account for this. Sign in to YouTube in Tachyon's settings."
    )]
    SignIn,
    #[error("The YouTube sign-in has expired or was signed out. Add your YouTube cookies again.")]
    CookiesExpired,
    #[error("This video isn't available: {0}")]
    Unavailable(String),
    #[error("{0}")]
    BadRequest(String),
    #[error(
        "Too many YouTube videos are playing on this server right now. Try again in a minute."
    )]
    Busy,
    #[error("YouTube didn't answer in time. Try again.")]
    Timeout,
    #[error("{0}")]
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Feed {
    Subscriptions,
    Recommended,
    WatchLater,
    Liked,
    History,
}

impl Feed {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "subscriptions" => Self::Subscriptions,
            "recommended" | "home" => Self::Recommended,
            "watch-later" | "watchlater" => Self::WatchLater,
            "liked" => Self::Liked,
            "history" => Self::History,
            _ => return None,
        })
    }
    fn url(self) -> &'static str {
        match self {
            Self::Subscriptions => "https://www.youtube.com/feed/subscriptions",
            Self::Recommended => "https://www.youtube.com/",
            Self::WatchLater => "https://www.youtube.com/playlist?list=WL",
            Self::Liked => "https://www.youtube.com/playlist?list=LL",
            Self::History => "https://www.youtube.com/feed/history",
        }
    }
    pub fn needs_sign_in(self) -> bool {
        !matches!(self, Self::Recommended)
    }
}

/// What yt-dlp hands back, with the cookies when it changed them (YouTube refreshes them now and
/// then; saving the new ones keeps the sign-in working longer).
pub struct Fetched<T> {
    pub value: T,
    pub cookies: Option<String>,
}

#[derive(Debug, Clone)]
pub struct PlayOpts {
    pub max_height: i64,
    pub start_s: f64,
    /// Add the video to the account's YouTube watch history.
    pub mark_watched: bool,
    /// Tachyon profile, for the list of what's playing.
    pub profile: i64,
}

pub struct Played {
    pub session: String,
    pub video: Arc<Video>,
    pub start_s: f64,
    pub cookies: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SessionInfo {
    pub id: String,
    pub profile: i64,
    pub live: bool,
    #[serde(rename = "idleSecs")]
    pub idle_secs: i64,
}

pub enum FileError {
    NotFound,
    Failed(String),
}

type Cache<T> = Mutex<HashMap<String, (Instant, Arc<T>)>>;

pub struct YouTube {
    cfg: YouTubeConfig,
    tools: tools::Tools,
    port: u16,
    targets: Arc<proxy::Targets>,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    videos: Cache<Video>,
    listings: Cache<Listing>,
    runs: Semaphore,
    last_forced_update: AtomicI64,
}

fn random_id(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand::thread_rng().fill(&mut b[..]);
    hex::encode(b)
}

/// yt-dlp's message, sorted into what the person can do about it.
pub(crate) fn classify(stderr: &str, signed_in: bool) -> YtError {
    let msg = stderr
        .lines()
        .rev()
        .find_map(|l| l.trim().strip_prefix("ERROR:"))
        .unwrap_or_else(|| stderr.lines().last().unwrap_or("yt-dlp failed"))
        .trim()
        .trim_start_matches("[youtube]")
        .trim_start_matches("[youtube:tab]")
        .trim()
        .to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("sign in to confirm")
        || lower.contains("login required")
        || lower.contains("use --cookies")
        || lower.contains("this feed requires")
        || lower.contains("account cookies")
    {
        if signed_in {
            YtError::CookiesExpired
        } else {
            YtError::SignIn
        }
    } else if lower.contains("private video")
        || lower.contains("video unavailable")
        || lower.contains("has been removed")
        || lower.contains("not available in your country")
        || lower.contains("members-only")
        || lower.contains("join this channel")
        || lower.contains("premieres in")
        || lower.contains("this live event will begin")
    {
        // drop the "abc123: " id prefix
        let m = msg
            .split_once(": ")
            .map(|(id, rest)| if id.len() == 11 { rest } else { msg.as_str() })
            .unwrap_or(&msg);
        YtError::Unavailable(m.to_string())
    } else {
        YtError::Failed(format!("YouTube: {msg}"))
    }
}

impl YouTube {
    pub async fn new(cfg: YouTubeConfig) -> anyhow::Result<Arc<Self>> {
        let _ = std::fs::remove_dir_all(cfg.work_dir.join("sessions"));
        std::fs::create_dir_all(cfg.work_dir.join("sessions"))?;
        std::fs::create_dir_all(cfg.work_dir.join("cookies"))?;
        let _ = std::fs::remove_dir_all(cfg.work_dir.join("cookies"));
        std::fs::create_dir_all(cfg.work_dir.join("cookies"))?;
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .build()?;
        let targets = Arc::new(proxy::Targets::default());
        let port = proxy::start(targets.clone(), http.clone()).await?;
        let yt = Arc::new(Self {
            tools: tools::Tools::new(cfg.tools_dir.clone(), http),
            port,
            targets,
            sessions: Default::default(),
            videos: Default::default(),
            listings: Default::default(),
            runs: Semaphore::new(4),
            last_forced_update: AtomicI64::new(0),
            cfg,
        });
        let me = yt.clone();
        tokio::spawn(async move {
            // first download / update a little after start, then daily
            tokio::time::sleep(Duration::from_secs(20)).await;
            loop {
                me.tools.update(false).await;
                tokio::time::sleep(Duration::from_secs(3600)).await;
            }
        });
        let me = yt.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(20)).await;
                me.sweep().await;
            }
        });
        Ok(yt)
    }

    pub async fn status(&self) -> ToolStatus {
        self.tools.status().await
    }

    /// Downloads or updates yt-dlp now.
    pub async fn update_tools(&self) -> ToolStatus {
        self.tools.update(true).await;
        self.tools.status().await
    }

    /// Runs yt-dlp; stdout, and the cookies if yt-dlp changed them.
    async fn run(
        &self,
        args: Vec<String>,
        cookies: Option<&str>,
        timeout: Duration,
    ) -> Result<Fetched<Vec<u8>>, YtError> {
        let exe =
            self.tools.ensure().await.map_err(|e| {
                YtError::NotReady(format!("yt-dlp isn't ready on this server: {e}"))
            })?;
        let _permit = self.runs.acquire().await.map_err(|_| YtError::Busy)?;
        let jar = match cookies {
            Some(c) => {
                let p = self
                    .cfg
                    .work_dir
                    .join("cookies")
                    .join(format!("{}.txt", random_id(12)));
                write_private(&p, c)
                    .map_err(|e| YtError::Failed(format!("can't write cookies: {e}")))?;
                Some(p)
            }
            None => None,
        };
        let mut cmd = Command::new(&exe);
        cmd.args(["--ignore-config", "--no-colors", "--no-progress"])
            .arg("--cache-dir")
            .arg(self.cfg.work_dir.join("ytdlp-cache"));
        if let Some(js) = self.tools.js_arg().await {
            cmd.args(["--js-runtimes", &js]);
        }
        if let Some(p) = &jar {
            cmd.arg("--cookies").arg(p);
        }
        cmd.args(&args)
            .kill_on_drop(true)
            .stdin(std::process::Stdio::null());
        let out = tokio::time::timeout(timeout, cmd.output()).await;
        let after = jar.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        if let Some(p) = &jar {
            let _ = std::fs::remove_file(p);
        }
        let out = match out {
            Err(_) => return Err(YtError::Timeout),
            Ok(Err(e)) => return Err(YtError::Failed(format!("yt-dlp didn't run: {e}"))),
            Ok(Ok(o)) => o,
        };
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let err = classify(&stderr, cookies.is_some());
            tracing::warn!(error = %err, "youtube: yt-dlp failed");
            if matches!(err, YtError::Failed(_)) {
                self.update_soon();
            }
            return Err(err);
        }
        let changed = match (cookies, after) {
            (Some(before), Some(after))
                if cookies::signed_in(&after)
                    && cookies::canonical(before) != cookies::canonical(&after) =>
            {
                cookies::normalise(&after).ok()
            }
            _ => None,
        };
        Ok(Fetched {
            value: out.stdout,
            cookies: changed,
        })
    }

    /// A failure that isn't about the video may be yt-dlp falling behind YouTube: update it (at
    /// most hourly).
    fn update_soon(&self) {
        let now = session::now();
        if now - self.last_forced_update.load(Ordering::Relaxed) < 3600 {
            return;
        }
        self.last_forced_update.store(now, Ordering::Relaxed);
        // can't hold &self across a spawn; the daily loop picks up `force` through a fresh run
        let exe = self.cfg.tools_dir.join(if cfg!(windows) {
            "yt-dlp.exe"
        } else {
            "yt-dlp"
        });
        tokio::spawn(async move {
            if exe.is_file() {
                let _ = tokio::time::timeout(
                    Duration::from_secs(300),
                    Command::new(&exe)
                        .args(["-U", "--no-colors"])
                        .kill_on_drop(true)
                        .output(),
                )
                .await;
            }
        });
    }

    fn cached<T>(cache: &Cache<T>, key: &str, ttl: Duration) -> Option<Arc<T>> {
        let m = cache.lock().unwrap();
        m.get(key)
            .filter(|(at, _)| at.elapsed() < ttl)
            .map(|(_, v)| v.clone())
    }

    fn remember<T>(cache: &Cache<T>, key: String, v: Arc<T>) {
        let mut m = cache.lock().unwrap();
        if m.len() > 500 {
            let cutoff = Duration::from_secs(3600);
            m.retain(|_, (at, _)| at.elapsed() < cutoff);
        }
        m.insert(key, (Instant::now(), v));
    }

    async fn flat(
        &self,
        url: &str,
        limit: usize,
        cookies: Option<&str>,
        channel_page: bool,
        key: String,
        ttl: Duration,
    ) -> Result<Fetched<Arc<Listing>>, YtError> {
        if let Some(v) = Self::cached(&self.listings, &key, ttl) {
            return Ok(Fetched {
                value: v,
                cookies: None,
            });
        }
        let args = vec![
            "-J".into(),
            "--flat-playlist".into(),
            "--playlist-end".into(),
            limit.clamp(1, 10_000).to_string(),
            "--extractor-args".into(),
            "youtubetab:approximate_date".into(),
            url.to_string(),
        ];
        let got = self.run(args, cookies, Duration::from_secs(60)).await?;
        let v: Value = serde_json::from_slice(&got.value)
            .map_err(|e| YtError::Failed(format!("yt-dlp's answer didn't parse: {e}")))?;
        let listing = Arc::new(model::listing(&v, channel_page));
        Self::remember(&self.listings, key, listing.clone());
        Ok(Fetched {
            value: listing,
            cookies: got.cookies,
        })
    }

    pub async fn feed(
        &self,
        feed: Feed,
        cookies: Option<&str>,
        limit: usize,
    ) -> Result<Fetched<Arc<Listing>>, YtError> {
        if feed.needs_sign_in() && cookies.is_none() {
            return Err(YtError::SignIn);
        }
        let key = format!("feed:{feed:?}:{limit}:{}", cookies::fingerprint(cookies));
        self.flat(
            feed.url(),
            limit,
            cookies,
            false,
            key,
            Duration::from_secs(600),
        )
        .await
    }

    pub async fn search(
        &self,
        query: &str,
        cookies: Option<&str>,
        limit: usize,
    ) -> Result<Fetched<Arc<Listing>>, YtError> {
        let q: String = query
            .chars()
            .filter(|c| !c.is_control())
            .take(200)
            .collect();
        let q = q.trim();
        if q.is_empty() {
            return Err(YtError::BadRequest("Type something to search for.".into()));
        }
        let limit = limit.clamp(1, 60);
        let key = format!("search:{limit}:{}:{q}", cookies::fingerprint(cookies));
        self.flat(
            &format!("ytsearch{limit}:{q}"),
            limit,
            cookies,
            false,
            key,
            Duration::from_secs(1800),
        )
        .await
    }

    /// The videos of a public playlist, in order (`list` is its id, e.g. `PLxxxx` or `OLAK5uy_xxxx`).
    /// Only the address built here is fetched, never one a person typed. Needs no account.
    pub async fn playlist(
        &self,
        list: &str,
        limit: usize,
    ) -> Result<Fetched<Arc<Listing>>, YtError> {
        if !model::valid_playlist_id(list) {
            return Err(YtError::BadRequest("That isn't a YouTube playlist.".into()));
        }
        let key = format!("playlist:{list}:{limit}");
        self.flat(
            &format!("https://www.youtube.com/playlist?list={list}"),
            limit,
            None,
            false,
            key,
            Duration::from_secs(120),
        )
        .await
    }

    /// A channel's videos (newest first), with the channel's name and pictures.
    pub async fn channel(
        &self,
        id: &str,
        cookies: Option<&str>,
        limit: usize,
    ) -> Result<Fetched<Arc<Listing>>, YtError> {
        if !model::valid_channel(id) {
            return Err(YtError::BadRequest("That isn't a YouTube channel.".into()));
        }
        let url = if id.starts_with('@') {
            format!("https://www.youtube.com/{id}/videos")
        } else {
            format!("https://www.youtube.com/channel/{id}/videos")
        };
        let key = format!("channel:{id}:{limit}:{}", cookies::fingerprint(cookies));
        self.flat(&url, limit, cookies, true, key, Duration::from_secs(900))
            .await
    }

    /// A video's details and the streams to play it with (cached while the addresses are good).
    pub async fn video(
        &self,
        id: &str,
        cookies: Option<&str>,
        max_height: i64,
    ) -> Result<Fetched<Arc<Video>>, YtError> {
        if !model::valid_video_id(id) {
            return Err(YtError::BadRequest("That isn't a YouTube video.".into()));
        }
        let h = max_height.clamp(144, 2160);
        let key = format!("video:{id}:{h}:{}", cookies::fingerprint(cookies));
        if let Some(v) = Self::cached(
            &self.videos,
            &key,
            Duration::from_secs(if self.videos_live(&key) {
                300
            } else {
                3 * 3600
            }),
        ) {
            return Ok(Fetched {
                value: v,
                cookies: None,
            });
        }
        // H.264 + AAC copy straight into HLS; anything else (rare) is re-encoded
        let format = format!(
            "bv*[vcodec^=avc1][height<={h}][protocol=https]+ba[acodec^=mp4a][protocol=https]\
             /b[vcodec^=avc1][acodec^=mp4a][height<={h}][protocol=https]\
             /b[protocol^=m3u8][vcodec^=avc1][height<={h}]\
             /bv*[height<={h}]+ba/b[height<={h}]/b"
        );
        let args = vec![
            "-J".into(),
            "--no-playlist".into(),
            "-f".into(),
            format,
            format!("https://www.youtube.com/watch?v={id}"),
        ];
        let got = self.run(args, cookies, Duration::from_secs(90)).await?;
        let v: Value = serde_json::from_slice(&got.value)
            .map_err(|e| YtError::Failed(format!("yt-dlp's answer didn't parse: {e}")))?;
        let video = Arc::new(
            model::video(&v).ok_or_else(|| YtError::Failed("yt-dlp gave no video".into()))?,
        );
        Self::remember(&self.videos, key, video.clone());
        Ok(Fetched {
            value: video,
            cookies: got.cookies,
        })
    }

    fn videos_live(&self, key: &str) -> bool {
        self.videos
            .lock()
            .unwrap()
            .get(key)
            .is_some_and(|(_, v)| v.live)
    }

    /// Adds a video to the account's YouTube history (in the background).
    fn mark_watched(self: &Arc<Self>, id: &str, cookies: &str) {
        let me = self.clone();
        let (id, cookies) = (id.to_string(), cookies.to_string());
        tokio::spawn(async move {
            let args = vec![
                "--mark-watched".into(),
                "--skip-download".into(),
                "--no-playlist".into(),
                "-q".into(),
                "-f".into(),
                "b".into(),
                format!("https://www.youtube.com/watch?v={id}"),
            ];
            if let Err(e) = me.run(args, Some(&cookies), Duration::from_secs(90)).await {
                tracing::debug!(error = %e, "youtube: marking watched failed");
            }
        });
    }

    /// Starts playing a video: returns once the player has something to play.
    pub async fn play(
        self: &Arc<Self>,
        id: &str,
        cookies: Option<&str>,
        opts: PlayOpts,
    ) -> Result<Played, YtError> {
        let fetched = self.video(id, cookies, opts.max_height).await?;
        if opts.mark_watched {
            if let Some(c) = cookies {
                self.mark_watched(id, c);
            }
        }
        let mut played = match self.play_video(fetched.value, opts.clone()).await {
            Ok(p) => p,
            // YouTube's addresses go stale or get refused (they're tied to the address and time
            // they were made for): once more with fresh ones before giving up
            Err(YtError::Failed(_)) | Err(YtError::Timeout) => {
                tracing::info!(video = %id, "youtube: first try failed, fetching fresh addresses");
                let again = self.video(id, cookies, opts.max_height).await?;
                self.play_video(again.value, opts).await?
            }
            Err(e) => return Err(e),
        };
        played.cookies = fetched.cookies;
        Ok(played)
    }

    /// Plays a video whose streams are already known (`play` without yt-dlp; tests use it).
    #[doc(hidden)]
    pub async fn play_video(
        self: &Arc<Self>,
        video: Arc<Video>,
        opts: PlayOpts,
    ) -> Result<Played, YtError> {
        let id = video.id.clone();
        let streams = video
            .streams
            .clone()
            .ok_or_else(|| YtError::Unavailable("YouTube gave no stream for it".into()))?;
        self.make_room().await?;
        let sid = random_id(12);
        let dir = self.cfg.work_dir.join("sessions").join(&sid);
        std::fs::create_dir_all(&dir).map_err(|e| YtError::Failed(e.to_string()))?;
        let mut tokens = vec![];
        let mut add = |s: &Stream| -> String {
            let t = random_id(16);
            self.targets.add(t.clone(), s.clone());
            tokens.push(t.clone());
            format!("http://127.0.0.1:{}/s/{t}", self.port)
        };
        let (inputs, headers, copy_video, copy_audio) = match &streams {
            Streams::Split { video: v, audio: a } => {
                (vec![add(v), add(a)], vec![], v.h264(), a.aac())
            }
            Streams::Muxed(m) if m.is_hls() => {
                (vec![m.url.clone()], m.headers.clone(), m.h264(), m.aac())
            }
            Streams::Muxed(m) => (vec![add(m)], vec![], m.h264(), m.aac()),
        };
        let args = session::ffmpeg_args(&session::Job {
            inputs,
            headers: &headers,
            live: video.live,
            copy_video,
            copy_audio,
            encoder: &self.cfg.encoder,
            dir: &dir,
        });
        let log = std::fs::File::create(dir.join("ffmpeg.log"))
            .map_err(|e| YtError::Failed(e.to_string()))?;
        let child = Command::new(&self.cfg.ffmpeg)
            .args(&args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(log)
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| YtError::Failed(format!("ffmpeg didn't start: {e}")))?;
        let start_s = if video.live {
            0.0
        } else {
            opts.start_s.max(0.0)
        };
        let sess = Arc::new(Session {
            id: sid.clone(),
            dir: dir.clone(),
            live: video.live,
            start_s: Mutex::new(start_s),
            tokens,
            child: Mutex::new(Some(child)),
            last: AtomicI64::new(session::now()),
            profile: opts.profile,
        });
        self.sessions
            .lock()
            .unwrap()
            .insert(sid.clone(), sess.clone());
        match self.wait_ready(&sess, start_s, video.duration).await {
            Ok(start) => {
                *sess.start_s.lock().unwrap() = start;
                Ok(Played {
                    session: sess.id.clone(),
                    video,
                    start_s: start,
                    cookies: None,
                })
            }
            Err(e) => {
                self.stop(&sid).await;
                // stale addresses (cached hours ago) are the usual cause: forget them
                self.videos.lock().unwrap().retain(|_, (_, v)| v.id != id);
                let _ = &id;
                Err(e)
            }
        }
    }

    /// Waits until the playlist has a segment (and reaches `start_s`, up to a point); returns
    /// where to start.
    async fn wait_ready(
        &self,
        sess: &Session,
        start_s: f64,
        duration: Option<f64>,
    ) -> Result<f64, YtError> {
        let deadline = Instant::now() + Duration::from_secs(45);
        let want = duration
            .map(|d| start_s.min((d - 10.0).max(0.0)))
            .unwrap_or(start_s);
        loop {
            let pl = std::fs::read_to_string(sess.dir.join("index.m3u8")).unwrap_or_default();
            let (secs, ended) = session::produced(&pl);
            if secs > 0.0 && (ended || sess.live || secs >= want + 6.0) {
                return Ok(if ended {
                    want.min((secs - 2.0).max(0.0))
                } else {
                    want
                });
            }
            let exited = sess
                .child
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|c| c.try_wait().ok().flatten());
            if let Some(status) = exited {
                if !(status.success() && secs > 0.0) {
                    let log =
                        std::fs::read_to_string(sess.dir.join("ffmpeg.log")).unwrap_or_default();
                    let last = log
                        .lines()
                        .rev()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("no output")
                        .to_string();
                    tracing::warn!(session = %sess.id, log = %log.chars().take(2000).collect::<String>(), "youtube: ffmpeg stopped");
                    return Err(YtError::Failed(format!(
                        "The video couldn't be read from YouTube ({last}). Try again."
                    )));
                }
            }
            if Instant::now() > deadline {
                if secs > 0.0 {
                    return Ok((secs - 6.0).max(0.0).min(want));
                }
                return Err(YtError::Timeout);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// Stops the least recently used session when the limit is reached.
    async fn make_room(&self) -> Result<(), YtError> {
        let victim = {
            let m = self.sessions.lock().unwrap();
            if m.len() < self.cfg.max_sessions.max(1) {
                return Ok(());
            }
            m.values()
                .max_by_key(|s| s.idle_secs())
                .filter(|s| s.idle_secs() > 30)
                .map(|s| s.id.clone())
        };
        match victim {
            Some(id) => {
                self.stop(&id).await;
                Ok(())
            }
            None => Err(YtError::Busy),
        }
    }

    pub async fn file(
        &self,
        session: &str,
        name: &str,
    ) -> Result<(Bytes, &'static str), FileError> {
        if !session::valid_file(name) {
            return Err(FileError::NotFound);
        }
        let sess = self
            .sessions
            .lock()
            .unwrap()
            .get(session)
            .cloned()
            .ok_or(FileError::NotFound)?;
        sess.touch();
        let path = sess.dir.join(name);
        let ct = session::content_type(name);
        if name == "index.m3u8" {
            let pl = tokio::fs::read_to_string(&path)
                .await
                .map_err(|_| FileError::NotFound)?;
            return Ok((
                Bytes::from(session::served_playlist(
                    &pl,
                    sess.live,
                    *sess.start_s.lock().unwrap(),
                )),
                ct,
            ));
        }
        match tokio::fs::read(&path).await {
            Ok(b) => Ok((Bytes::from(b), ct)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(FileError::NotFound),
            Err(e) => Err(FileError::Failed(e.to_string())),
        }
    }

    pub fn has_session(&self, session: &str) -> bool {
        self.sessions.lock().unwrap().contains_key(session)
    }

    pub fn sessions(&self) -> Vec<SessionInfo> {
        self.sessions
            .lock()
            .unwrap()
            .values()
            .map(|s| SessionInfo {
                id: s.id.clone(),
                profile: s.profile,
                live: s.live,
                idle_secs: s.idle_secs(),
            })
            .collect()
    }

    pub async fn stop(&self, session: &str) {
        let Some(sess) = self.sessions.lock().unwrap().remove(session) else {
            return;
        };
        for t in &sess.tokens {
            self.targets.remove(t);
        }
        let child = sess.child.lock().unwrap().take();
        if let Some(mut c) = child {
            let _ = c.start_kill();
            let _ = c.wait().await;
        }
        let _ = tokio::fs::remove_dir_all(&sess.dir).await;
    }

    /// Ends sessions nobody is fetching from: live ones after a minute, others after 30 minutes
    /// (a paused player fetches nothing).
    async fn sweep(&self) {
        let idle: Vec<String> = self
            .sessions
            .lock()
            .unwrap()
            .values()
            .filter(|s| s.idle_secs() > if s.live { 60 } else { 1800 })
            .map(|s| s.id.clone())
            .collect();
        for id in idle {
            self.stop(&id).await;
        }
        // finished remuxes no longer need the loopback reader
        let done: Vec<Arc<Session>> = self.sessions.lock().unwrap().values().cloned().collect();
        for s in done {
            let finished = s
                .child
                .lock()
                .unwrap()
                .as_mut()
                .is_some_and(|c| matches!(c.try_wait(), Ok(Some(_))));
            if finished {
                for t in &s.tokens {
                    self.targets.remove(t);
                }
            }
        }
    }

    /// Checks a sign-in by reading one entry of the subscriptions feed.
    pub async fn check_account(&self, cookies: &str) -> Result<Option<String>, YtError> {
        let args = vec![
            "-J".into(),
            "--flat-playlist".into(),
            "--playlist-end".into(),
            "1".into(),
            Feed::Subscriptions.url().into(),
        ];
        let got = self
            .run(args, Some(cookies), Duration::from_secs(60))
            .await?;
        Ok(got.cookies)
    }
}

fn write_private(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(path)?.write_all(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_sorted() {
        let e = classify("WARNING: x\nERROR: [youtube] aqz-KE-bpKQ: Sign in to confirm you’re not a bot. Use --cookies-from-browser", false);
        assert!(matches!(e, YtError::SignIn));
        let e = classify(
            "ERROR: [youtube] aqz-KE-bpKQ: Sign in to confirm your age",
            true,
        );
        assert!(matches!(e, YtError::CookiesExpired));
        match classify(
            "ERROR: [youtube] aqz-KE-bpKQ: Private video. Sign in if you've been granted access",
            false,
        ) {
            YtError::Unavailable(m) => assert!(m.starts_with("Private video")),
            e => panic!("{e:?}"),
        }
        match classify("ERROR: [youtube] aqz-KE-bpKQ: Video unavailable. This video has been removed by the uploader", false) {
            YtError::Unavailable(m) => assert!(m.starts_with("Video unavailable")),
            e => panic!("{e:?}"),
        }
        assert!(matches!(
            classify("ERROR: Unable to extract nsig", false),
            YtError::Failed(_)
        ));
        assert!(Feed::Subscriptions.needs_sign_in() && !Feed::Recommended.needs_sign_in());
        assert_eq!(Feed::parse("watch-later"), Some(Feed::WatchLater));
    }
}
