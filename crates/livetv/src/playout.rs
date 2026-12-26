//! Playout of the built-in channels: one continuous HLS stream per channel, shared by every
//! viewer, recording and HDHomeRun client.
//!
//! A *run* is a task that follows the schedule. For each airing it starts an ffmpeg that reads
//! the media file through Tachyon's own source layer (the loopback `/stream` URL, so the
//! read-ahead and the index cache apply), seeks to the right position and writes paced HLS
//! fMP4 segments. A [`Stitcher`] appends those segments to the channel's one playlist; at every
//! boundary the next ffmpeg starts and its first segment carries `#EXT-X-DISCONTINUITY`.
//! Gaps and failures play a slate generated with ffmpeg's lavfi, so there is never dead air.
//! Output is normalised per channel to H.264 + AAC stereo at a fixed size and frame rate; a
//! source that already matches is copied.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use tachyon_playback::decision::VideoCodecOut;
use tachyon_playback::ffmpeg::{effective_hw, FfmpegConfig, Hwaccel};
use tachyon_playback::{ClientProfile, FetchError};
use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};
use tokio::sync::watch;

use crate::live::{LiveError, LiveSession};
use crate::stitch::{parse_media_playlist, Stitcher};
use crate::virt::{plan_next, Airing, Plan, Schedule, SlateReason};

// ---- format ------------------------------------------------------------------------------

/// The picture every item of a channel is normalised to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelFormat {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

impl Default for ChannelFormat {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            fps: 25,
        }
    }
}

impl ChannelFormat {
    /// The format for a client that wants at most `max_height` lines (never upscaled).
    pub fn capped(self, max_height: Option<i32>) -> Self {
        match max_height.filter(|h| *h > 0 && (*h as u32) < self.height) {
            Some(h) => {
                let h = (h as u32) & !1;
                Self {
                    width: ((h * self.width / self.height) & !1).max(2),
                    height: h.max(2),
                    fps: self.fps,
                }
            }
            None => self,
        }
    }

    fn bitrate_kbps(&self) -> u32 {
        match self.height {
            ..=480 => 1_800,
            481..=720 => 3_500,
            _ => 6_000,
        }
    }
}

/// What ffprobe says about a source file.
#[derive(Debug, Clone, PartialEq)]
pub struct SourceProbe {
    pub vcodec: String,
    pub width: i32,
    pub height: i32,
    pub fps: f64,
    pub pix_fmt: Option<String>,
    pub interlaced: bool,
    pub has_audio: bool,
    pub duration_ms: Option<i64>,
    /// The audio tracks in order: their language tag and whether the file marks it default.
    pub audio_tracks: Vec<AudioTrack>,
    /// Which audio track plays (`0:a:N`), picked by `pick_audio`.
    pub audio: usize,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AudioTrack {
    pub language: Option<String>,
    pub default: bool,
}

/// The audio track to play: the first in a wanted language (`wanted` holds every name the
/// wanted languages go by, lower case: "en", "eng", "english"), else the file's default, else
/// one with no language tag (usually the original), else the first.
pub fn pick_audio(tracks: &[AudioTrack], wanted: &[String]) -> usize {
    let lang = |t: &AudioTrack| {
        t.language
            .as_deref()
            .map(|l| l.trim().to_lowercase())
            .filter(|l| !l.is_empty() && l != "und")
    };
    let is_wanted = |t: &AudioTrack| lang(t).is_some_and(|l| wanted.contains(&l));
    tracks
        .iter()
        .position(is_wanted)
        .or_else(|| tracks.iter().position(|t| t.default))
        .or_else(|| tracks.iter().position(|t| lang(t).is_none()))
        .unwrap_or(0)
}

fn parse_rate(s: &str) -> Option<f64> {
    let (n, d) = s.split_once('/')?;
    let (n, d): (f64, f64) = (n.parse().ok()?, d.parse().ok()?);
    (d > 0.0 && n > 0.0).then_some(n / d)
}

/// The first video stream, whether there is audio, and the duration, from `ffprobe -print_format json -show_streams -show_format`.
pub fn parse_source_probe(json: &str) -> Option<SourceProbe> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let streams = v.get("streams")?.as_array()?;
    let video = streams
        .iter()
        .find(|s| s.get("codec_type").and_then(|c| c.as_str()) == Some("video"))?;
    let text =
        |s: &serde_json::Value, k: &str| s.get(k).and_then(|x| x.as_str()).map(str::to_string);
    let fps = text(video, "avg_frame_rate")
        .as_deref()
        .and_then(parse_rate)
        .or_else(|| text(video, "r_frame_rate").as_deref().and_then(parse_rate))
        .unwrap_or(0.0);
    let duration_ms = v
        .get("format")
        .and_then(|f| f.get("duration"))
        .and_then(|d| {
            d.as_str()
                .and_then(|s| s.parse::<f64>().ok())
                .or_else(|| d.as_f64())
        })
        .filter(|d| *d > 0.0)
        .map(|d| (d * 1000.0) as i64);
    Some(SourceProbe {
        vcodec: tachyon_playback::profile::norm_codec(
            &text(video, "codec_name").unwrap_or_default(),
        ),
        width: video.get("width").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
        height: video.get("height").and_then(|x| x.as_i64()).unwrap_or(0) as i32,
        fps,
        pix_fmt: text(video, "pix_fmt"),
        interlaced: text(video, "field_order")
            .is_some_and(|f| !matches!(f.as_str(), "progressive" | "unknown")),
        has_audio: streams
            .iter()
            .any(|s| s.get("codec_type").and_then(|c| c.as_str()) == Some("audio")),
        duration_ms,
        audio_tracks: streams
            .iter()
            .filter(|s| s.get("codec_type").and_then(|c| c.as_str()) == Some("audio"))
            .map(|s| AudioTrack {
                language: s
                    .get("tags")
                    .and_then(|t| t.get("language").or_else(|| t.get("LANGUAGE")))
                    .and_then(|l| l.as_str())
                    .map(str::to_string),
                default: s
                    .get("disposition")
                    .and_then(|d| d.get("default"))
                    .and_then(|d| d.as_i64())
                    == Some(1),
            })
            .collect(),
        audio: 0,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoMode {
    /// The source already is what the channel carries.
    Copy,
    Encode,
}

/// Copy only a progressive 8-bit H.264 source that has exactly the channel's size and rate.
pub fn decide_video(p: &SourceProbe, f: &ChannelFormat) -> VideoMode {
    let same = p.vcodec == "h264"
        && p.width == f.width as i32
        && p.height == f.height as i32
        && (p.fps - f.fps as f64).abs() < 0.05
        && !p.interlaced
        && p.pix_fmt.as_deref().is_none_or(|x| x == "yuv420p");
    if same {
        VideoMode::Copy
    } else {
        VideoMode::Encode
    }
}

// ---- ffmpeg arguments ----------------------------------------------------------------------

/// How an input is paced to real time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    /// `-re`.
    Realtime,
    /// `-readrate 1 -readrate_initial_burst N` (ffmpeg 7+): the first seconds arrive at once.
    Burst(u32),
}

fn pace_args(p: Pace) -> Vec<String> {
    match p {
        Pace::Realtime => vec!["-re".into()],
        Pace::Burst(n) => vec![
            "-readrate".into(),
            "1".into(),
            "-readrate_initial_burst".into(),
            n.to_string(),
        ],
    }
}

/// The HLS fMP4 output of one item: `<prefix>.m3u8`, `<prefix>_init.mp4`, `<prefix>_seg_%05d.m4s`.
fn hls_out_args(dir: &Path, prefix: &str, segment_secs: u32) -> Vec<String> {
    let seg = dir.join(format!("{prefix}_seg_%05d.m4s"));
    let list = dir.join(format!("{prefix}.m3u8"));
    let mut a: Vec<String> = vec![];
    let mut push = |items: &[&str]| a.extend(items.iter().map(|s| s.to_string()));
    push(&[
        "-max_muxing_queue_size",
        "2048",
        "-video_track_timescale",
        "90000",
        "-f",
        "hls",
        "-hls_time",
        &segment_secs.to_string(),
        "-hls_list_size",
        "12",
    ]);
    push(&[
        "-hls_flags",
        "independent_segments+temp_file",
        "-hls_segment_type",
        "fmp4",
        "-hls_fmp4_init_filename",
        &format!("{prefix}_init.mp4"),
    ]);
    push(&[
        "-hls_segment_filename",
        &seg.to_string_lossy(),
        &list.to_string_lossy(),
    ]);
    a
}

fn audio_args() -> Vec<String> {
    [
        "-c:a",
        "aac",
        "-ac",
        "2",
        "-ar",
        "48000",
        "-b:a",
        "160k",
        "-af",
        "aresample=async=1000",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// The picture filter and encoder for a re-encode (software, or the configured hardware path).
fn encode_args(
    cfg: &FfmpegConfig,
    f: &ChannelFormat,
    interlaced: bool,
    segment_secs: u32,
) -> (Vec<String>, Vec<String>) {
    let hw = effective_hw(cfg, VideoCodecOut::H264);
    let dev = cfg.device.as_deref().unwrap_or("/dev/dri/renderD128");
    let mut pre: Vec<String> = vec![];
    match hw {
        Hwaccel::Vaapi => pre.extend([
            "-init_hw_device".into(),
            format!("vaapi=hw:{dev}"),
            "-filter_hw_device".into(),
            "hw".into(),
        ]),
        Hwaccel::Qsv => pre.extend([
            "-init_hw_device".into(),
            format!("vaapi=va:{dev}"),
            "-init_hw_device".into(),
            "qsv=hw@va".into(),
            "-filter_hw_device".into(),
            "hw".into(),
        ]),
        _ => {}
    }
    let (w, h) = (f.width, f.height);
    let mut chain: Vec<String> = vec![];
    if interlaced {
        chain.push("yadif=deint=interlaced".into());
    }
    chain.push(format!(
        "scale={w}:{h}:force_original_aspect_ratio=decrease"
    ));
    chain.push(format!("pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=black"));
    chain.push("setsar=1".into());
    chain.push(format!("fps={}", f.fps));
    chain.push(match hw {
        Hwaccel::Vaapi | Hwaccel::Qsv => "format=nv12,hwupload".into(),
        _ => "format=yuv420p".into(),
    });
    let rate = format!("{}k", f.bitrate_kbps());
    let buf = format!("{}k", f.bitrate_kbps() * 2);
    let mut v: Vec<String> = vec!["-vf".into(), chain.join(",")];
    let enc: &[&str] = match hw {
        Hwaccel::None => &[
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-profile:v",
            "high",
            "-level",
            "4.1",
            "-crf",
            "23",
            "-maxrate",
            &rate,
            "-bufsize",
            &buf,
        ],
        Hwaccel::Vaapi => &["-c:v", "h264_vaapi", "-b:v", &rate, "-maxrate", &rate],
        Hwaccel::Qsv => &[
            "-c:v", "h264_qsv", "-preset", "veryfast", "-b:v", &rate, "-maxrate", &rate,
        ],
        Hwaccel::Nvenc => &[
            "-c:v",
            "h264_nvenc",
            "-preset",
            "p4",
            "-rc",
            "vbr",
            "-b:v",
            &rate,
            "-maxrate",
            &rate,
            "-bufsize",
            &buf,
        ],
    };
    v.extend(enc.iter().map(|s| s.to_string()));
    v.extend([
        "-force_key_frames".into(),
        format!("expr:gte(t,n_forced*{segment_secs})"),
        "-sc_threshold".into(),
        "0".into(),
    ]);
    (pre, v)
}

pub struct ProgrammeJob<'a> {
    pub input: &'a str,
    pub seek_ms: i64,
    pub dur_secs: f64,
    pub mode: VideoMode,
    pub probe: &'a SourceProbe,
    pub fmt: &'a ChannelFormat,
    /// Where the item starts on the stream's timeline (keeps timestamps rising across items).
    pub ts_offset: f64,
    pub prefix: &'a str,
    pub dir: &'a Path,
    pub segment_secs: u32,
    pub pace: Pace,
}

pub fn programme_args(cfg: &FfmpegConfig, j: &ProgrammeJob) -> Vec<String> {
    let mut a: Vec<String> = ["-hide_banner", "-loglevel", "warning", "-nostdin", "-y"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let (pre, venc) = match j.mode {
        VideoMode::Copy => (vec![], vec!["-c:v".to_string(), "copy".into()]),
        VideoMode::Encode => encode_args(cfg, j.fmt, j.probe.interlaced, j.segment_secs),
    };
    a.extend(pre);
    a.extend(pace_args(j.pace));
    if j.seek_ms > 0 {
        a.extend(["-ss".into(), format!("{:.3}", j.seek_ms as f64 / 1000.0)]);
    }
    a.extend([
        "-fflags".into(),
        "+genpts+discardcorrupt".into(),
        "-analyzeduration".into(),
        "3000000".into(),
        "-probesize".into(),
        "8000000".into(),
        "-protocol_whitelist".into(),
        "file,http,https,tcp,tls,crypto".into(),
        "-i".into(),
        j.input.into(),
    ]);
    if !j.probe.has_audio {
        a.extend([
            "-f".into(),
            "lavfi".into(),
            "-i".into(),
            "anullsrc=r=48000:cl=stereo".into(),
        ]);
    }
    a.extend([
        "-t".into(),
        format!("{:.3}", j.dur_secs.max(0.1)),
        "-map".into(),
        "0:v:0".into(),
        "-map".into(),
        if j.probe.has_audio {
            format!("0:a:{}", j.probe.audio)
        } else {
            "1:a:0".into()
        },
        "-sn".into(),
        "-dn".into(),
        "-map_metadata".into(),
        "-1".into(),
    ]);
    a.extend(venc);
    a.extend(audio_args());
    a.extend(["-output_ts_offset".into(), format!("{:.3}", j.ts_offset)]);
    a.extend(hls_out_args(j.dir, j.prefix, j.segment_secs));
    a
}

pub struct SlateJob<'a> {
    pub dur_secs: f64,
    pub fmt: &'a ChannelFormat,
    /// A text file with the lines to show and a font, when ffmpeg can draw text.
    pub text: Option<(&'a Path, &'a str)>,
    pub ts_offset: f64,
    pub prefix: &'a str,
    pub dir: &'a Path,
    pub segment_secs: u32,
    pub pace: Pace,
}

pub fn slate_args(cfg: &FfmpegConfig, j: &SlateJob) -> Vec<String> {
    let f = j.fmt;
    let mut a: Vec<String> = ["-hide_banner", "-loglevel", "warning", "-nostdin", "-y"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    // the slate is encoded exactly like an encoded programme: the same parameters in every init segment
    let (pre, venc) = encode_args(cfg, f, false, j.segment_secs);
    a.extend(pre);
    a.extend(pace_args(j.pace));
    a.extend([
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        format!("color=c=0x14202e:s={}x{}:r={}", f.width, f.height, f.fps),
    ]);
    a.extend([
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        "anullsrc=r=48000:cl=stereo".into(),
    ]);
    a.extend([
        "-t".into(),
        format!("{:.3}", j.dur_secs.max(0.1)),
        "-map".into(),
        "0:v:0".into(),
        "-map".into(),
        "1:a:0".into(),
        "-map_metadata".into(),
        "-1".into(),
    ]);
    // the text goes in front of encode_args' chain (`-vf` is its first option)
    let mut venc = venc;
    if let (Some((text, font)), Some(i)) = (j.text, venc.iter().position(|x| x == "-vf")) {
        venc[i + 1] = format!("drawtext=fontfile='{font}':textfile='{}':fontcolor=white:fontsize=h/12:line_spacing=18:x=(w-text_w)/2:y=(h-text_h)/2,{}", text.to_string_lossy(), venc[i + 1]);
    }
    a.extend(venc);
    a.extend(audio_args());
    a.extend(["-output_ts_offset".into(), format!("{:.3}", j.ts_offset)]);
    a.extend(hls_out_args(j.dir, j.prefix, j.segment_secs));
    a
}

/// A font ffmpeg's `drawtext` can use, if this machine has one.
pub fn find_font() -> Option<String> {
    [
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        "/usr/share/fonts/truetype/freefont/FreeSansBold.ttf",
        "/Library/Fonts/Arial.ttf",
        "/System/Library/Fonts/Supplemental/Arial.ttf",
    ]
    .iter()
    .find(|p| Path::new(p).exists())
    .map(|p| p.to_string())
}

// ---- backend and clock ----------------------------------------------------------------------

/// A media file ready to be read by ffmpeg.
#[derive(Debug, Clone)]
pub struct SourceMedia {
    /// Keeps whatever the file needs while it plays (a stream slot on a friend's Plex server is
    /// given back when the last clone is dropped).
    pub lease: Option<MediaLease>,
    pub file_id: i64,
    /// What ffmpeg opens: Tachyon's loopback `/stream` URL (or a local path in tests).
    pub input: String,
    pub source: String,
    pub path: String,
}

/// Something held for as long as a [`SourceMedia`] is in use.
#[derive(Clone)]
pub struct MediaLease(pub Arc<dyn std::any::Any + Send + Sync>);

impl std::fmt::Debug for MediaLease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MediaLease")
    }
}

/// What the channel's format asks of the file that is picked: a version that can be copied
/// (H.264) at or below this height wins when there is a choice.
#[derive(Debug, Clone, Copy)]
pub struct PickHint {
    pub height: u32,
}

/// The media layer as playout needs it. The server implements it with the catalog (best
/// version, source health) and the loopback stream (read-ahead and index cache).
#[async_trait]
pub trait PlayoutBackend: Send + Sync + 'static {
    /// The file to play for a title (`file_id` when the schedule pinned one and it is available).
    async fn resolve(
        &self,
        title_id: i64,
        file_id: Option<i64>,
        hint: PickHint,
    ) -> anyhow::Result<SourceMedia>;
    /// The file for a programme that lives on a friend's Plex server (`Airing::remote`), for the
    /// channel `vchannel`; only called for channels that allow friends' servers.
    async fn resolve_remote(
        &self,
        _remote: &tachyon_channels::model::RemoteRef,
        _vchannel: i64,
    ) -> anyhow::Result<SourceMedia> {
        anyhow::bail!("streaming from friends' Plex servers is not available")
    }
    /// Starts reading the file (from `offset_ms`) into the read-ahead before ffmpeg asks.
    async fn warm(&self, media: &SourceMedia, offset_ms: i64);
    /// What the catalog already knows about the file (codec, size, audio, duration), so playout
    /// does not have to ffprobe it: on a slow remote every probe request costs seconds. None when
    /// the catalog has nothing; ffprobe through `media.input` is the fallback.
    async fn stream_info(&self, _media: &SourceMedia) -> Option<SourceProbe> {
        None
    }
    /// Every name the server's audio languages go by, lower case ("en", "eng", "english"):
    /// a programme plays its track in one of them when it has one.
    async fn audio_languages(&self) -> Vec<String> {
        vec!["en".into(), "eng".into(), "english".into()]
    }
}

pub trait Clock: Send + Sync + 'static {
    fn now(&self) -> DateTime<Utc>;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

// ---- configuration and types ------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct PlayoutConfig {
    pub ffmpeg: FfmpegConfig,
    pub ffprobe: String,
    pub work_dir: PathBuf,
    pub format: ChannelFormat,
    pub segment_secs: u32,
    /// Segments in the playlist.
    pub list_size: usize,
    /// How long `play` waits for the first segment.
    pub start_timeout: Duration,
    pub session_idle: Duration,
    pub run_grace: Duration,
    /// The next programme is resolved and its file warmed this long before the boundary.
    pub warm_lead: Duration,
    /// A slate never plays longer than this at a time (the schedule is read again after it).
    pub max_slate: Duration,
    /// Copy a source that already matches the channel's format (else everything is re-encoded).
    pub allow_copy: bool,
    /// If playout falls this far behind the clock (a transcode slower than real time), it
    /// jumps to the present instead of airing old content.
    pub max_lag: Duration,
    /// A programme that is not on the air within this long (file lookup, probe, ffmpeg's first
    /// segment) is replaced by a "not available" slate for its slot.
    pub programme_deadline: Duration,
    /// A cold run (nothing on the air yet) waits this long for the programme before it airs the
    /// "Starting..." slate; a run that already has output waits twice that, at least 2 s.
    pub cover_grace: Duration,
}

impl PlayoutConfig {
    pub fn new(ffmpeg: FfmpegConfig, ffprobe: String, work_dir: PathBuf) -> Self {
        Self {
            ffmpeg,
            ffprobe,
            work_dir,
            format: ChannelFormat::default(),
            segment_secs: 2,
            list_size: 8,
            start_timeout: Duration::from_secs(30),
            session_idle: Duration::from_secs(30),
            run_grace: Duration::from_secs(10),
            warm_lead: Duration::from_secs(75),
            max_slate: Duration::from_secs(300),
            allow_copy: true,
            max_lag: Duration::from_secs(20),
            programme_deadline: Duration::from_secs(45),
            cover_grace: Duration::from_millis(800),
        }
    }
}

/// The channel to play, as `LiveTv::play` knows it.
#[derive(Debug, Clone)]
pub struct PlayoutChannel {
    /// The Live TV channel row.
    pub id: i64,
    /// The virtual channel behind it (the schedule's id).
    pub vchannel: i64,
    pub name: String,
    pub tuner_id: i64,
    pub tuner_name: String,
    pub tuner_count: usize,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayoutRunInfo {
    pub channel_id: String,
    pub tuner_id: String,
    pub viewers: usize,
    pub method: String,
    pub started_secs_ago: u64,
    pub now_playing: String,
}

#[derive(Debug, Default, Clone)]
struct RunStatus {
    ready: bool,
    error: Option<String>,
    method: &'static str,
    now_playing: String,
    items: u32,
}

pub struct Run {
    key: String,
    /// Every item is re-encoded with the same parameters, so one decoder (ffmpeg remuxing to TS,
    /// the recorder) can follow the stream across items. Runs made for recordings and TS streams are.
    uniform: bool,
    ch: PlayoutChannel,
    fmt: ChannelFormat,
    dir: PathBuf,
    started: Instant,
    holds: AtomicUsize,
    empty_since: Mutex<Option<Instant>>,
    status: Mutex<RunStatus>,
    stop: watch::Sender<bool>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// The next programme's file, resolved ahead of the boundary.
    prefetched: Mutex<Option<(DateTime<Utc>, SourceMedia)>>,
}

impl Run {
    pub fn playlist_path(&self) -> PathBuf {
        self.dir.join("index.m3u8")
    }
}

/// Keeps a run alive (a recording, an HDHomeRun stream) until dropped.
pub struct Hold {
    run: Arc<Run>,
}

impl Hold {
    pub fn playlist_path(&self) -> PathBuf {
        self.run.playlist_path()
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.run.holds.fetch_sub(1, Ordering::SeqCst);
    }
}

/// An MPEG-TS stream of a channel (for HDHomeRun clients): ffmpeg remuxes the run's playlist.
pub struct TsStream {
    child: Child,
    _hold: Hold,
}

impl TsStream {
    /// The next chunk of the stream; None when it ended.
    pub async fn next_chunk(&mut self) -> std::io::Result<Option<Bytes>> {
        let Some(out) = self.child.stdout.as_mut() else {
            return Ok(None);
        };
        let mut buf = vec![0u8; 64 * 1024];
        let n = out.read(&mut buf).await?;
        if n == 0 {
            return Ok(None);
        }
        buf.truncate(n);
        Ok(Some(Bytes::from(buf)))
    }
}

struct Sess {
    run: Arc<Run>,
    last_seen: Instant,
}

#[derive(Default)]
struct State {
    sessions: HashMap<String, Sess>,
    runs: HashMap<String, Arc<Run>>,
}

struct Inner {
    cfg: PlayoutConfig,
    schedule: Arc<dyn Schedule>,
    backend: Arc<dyn PlayoutBackend>,
    clock: Arc<dyn Clock>,
    probes: Mutex<HashMap<i64, SourceProbe>>,
    pace: tokio::sync::OnceCell<Pace>,
    font: Option<String>,
}

pub struct PlayoutManager {
    d: Arc<Inner>,
    state: Mutex<State>,
}

/// Names a viewer may fetch: the playlist, and `a<N>_init.mp4` / `a<N>_seg_<N>.m4s`.
pub fn valid_file(name: &str) -> bool {
    if name == "index.m3u8" {
        return true;
    }
    let Some(rest) = name.strip_prefix('a') else {
        return false;
    };
    let Some((n, tail)) = rest.split_once('_') else {
        return false;
    };
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    tail == "init.mp4"
        || tail
            .strip_prefix("seg_")
            .and_then(|t| t.strip_suffix(".m4s"))
            .is_some_and(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
}

impl PlayoutManager {
    pub fn new(
        cfg: PlayoutConfig,
        schedule: Arc<dyn Schedule>,
        backend: Arc<dyn PlayoutBackend>,
        clock: Arc<dyn Clock>,
    ) -> Arc<Self> {
        let font = find_font().filter(|_| {
            cfg.ffmpeg.caps.has_filter("drawtext") || cfg.ffmpeg.caps.filter_names().is_empty()
        });
        Arc::new(Self {
            d: Arc::new(Inner {
                cfg,
                schedule,
                backend,
                clock,
                probes: Mutex::new(HashMap::new()),
                pace: tokio::sync::OnceCell::new(),
                font,
            }),
            state: Mutex::new(State::default()),
        })
    }

    pub fn config(&self) -> &PlayoutConfig {
        &self.d.cfg
    }

    pub fn schedule(&self) -> &Arc<dyn Schedule> {
        &self.d.schedule
    }

    pub fn live_channels(&self, tuner: i64) -> HashSet<i64> {
        self.state
            .lock()
            .unwrap()
            .runs
            .values()
            .filter(|r| r.ch.tuner_id == tuner)
            .map(|r| r.ch.id)
            .collect()
    }

    pub fn viewers(&self, tuner: i64) -> usize {
        let st = self.state.lock().unwrap();
        st.sessions
            .values()
            .filter(|s| s.run.ch.tuner_id == tuner)
            .count()
            + st.runs
                .values()
                .filter(|r| r.ch.tuner_id == tuner)
                .map(|r| r.holds.load(Ordering::SeqCst))
                .sum::<usize>()
    }

    pub fn runs(&self) -> Vec<PlayoutRunInfo> {
        let st = self.state.lock().unwrap();
        st.runs
            .values()
            .map(|r| {
                let s = r.status.lock().unwrap().clone();
                PlayoutRunInfo {
                    channel_id: r.ch.id.to_string(),
                    tuner_id: r.ch.tuner_id.to_string(),
                    viewers: st
                        .sessions
                        .values()
                        .filter(|x| Arc::ptr_eq(&x.run, r))
                        .count()
                        + r.holds.load(Ordering::SeqCst),
                    method: if s.method.is_empty() {
                        "starting".into()
                    } else {
                        s.method.to_string()
                    },
                    started_secs_ago: r.started.elapsed().as_secs(),
                    now_playing: s.now_playing,
                }
            })
            .collect()
    }

    /// The run of this channel (starting it when there is none) once it has its first segment.
    async fn acquire(
        self: &Arc<Self>,
        ch: &PlayoutChannel,
        profile: Option<&ClientProfile>,
        uniform: bool,
    ) -> Result<Arc<Run>, LiveError> {
        let fmt = self.d.cfg.format.capped(profile.and_then(|p| p.max_height));
        let base = format!("{}:{}x{}", ch.vchannel, fmt.width, fmt.height);
        let key = if uniform {
            format!("{base}:u")
        } else {
            base.clone()
        };
        let run = {
            let mut st = self.state.lock().unwrap();
            // a viewer joins the uniform run when there is one (a recording needs it anyway)
            let existing = if uniform {
                st.runs.get(&key)
            } else {
                st.runs
                    .get(&format!("{base}:u"))
                    .or_else(|| st.runs.get(&key))
            }
            .cloned();
            match existing {
                Some(r) => r.clone(),
                None => {
                    let used: HashSet<i64> = st
                        .runs
                        .values()
                        .filter(|r| r.ch.tuner_id == ch.tuner_id)
                        .map(|r| r.ch.id)
                        .collect();
                    if !used.contains(&ch.id) && used.len() >= ch.tuner_count {
                        return Err(LiveError::Busy {
                            tuner: ch.tuner_name.clone(),
                            in_use: used.len(),
                            count: ch.tuner_count,
                        });
                    }
                    let id = hex::encode(rand::random::<[u8; 6]>());
                    let (stop, rx) = watch::channel(false);
                    let run = Arc::new(Run {
                        key: key.clone(),
                        uniform,
                        ch: ch.clone(),
                        fmt,
                        dir: self
                            .d
                            .cfg
                            .work_dir
                            .join(format!("playout-{}-{id}", ch.vchannel)),
                        started: Instant::now(),
                        holds: AtomicUsize::new(0),
                        empty_since: Mutex::new(None),
                        status: Mutex::new(RunStatus::default()),
                        stop,
                        task: Mutex::new(None),
                        prefetched: Mutex::new(None),
                    });
                    st.runs.insert(key.clone(), run.clone());
                    let handle = tokio::spawn(drive(self.d.clone(), run.clone(), rx));
                    *run.task.lock().unwrap() = Some(handle);
                    run
                }
            }
        };
        Ok(run)
    }

    async fn wait_ready(&self, run: &Arc<Run>) -> Result<(), String> {
        let deadline = Instant::now() + self.d.cfg.start_timeout;
        loop {
            {
                let s = run.status.lock().unwrap();
                if s.ready {
                    return Ok(());
                }
                if let Some(e) = &s.error {
                    return Err(e.clone());
                }
            }
            if Instant::now() > deadline {
                return Err(format!(
                    "{} didn't produce a segment within {} s",
                    run.ch.name,
                    self.d.cfg.start_timeout.as_secs()
                ));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// A viewer tunes the channel.
    pub async fn play(
        self: &Arc<Self>,
        ch: &PlayoutChannel,
        profile: Option<&ClientProfile>,
    ) -> Result<LiveSession, LiveError> {
        let run = self.acquire(ch, profile, false).await?;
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
        if let Err(e) = self.wait_ready(&run).await {
            self.stop(&sid).await;
            self.remove_run(&run).await;
            return Err(LiveError::Failed(e));
        }
        let method = run.status.lock().unwrap().method;
        Ok(LiveSession {
            id: sid,
            channel_id: ch.id,
            method: if method == "transcode" {
                "transcode"
            } else {
                "remux"
            },
            reasons: vec!["playout: scheduled channel, normalised to H.264 + AAC".into()],
        })
    }

    /// Keeps the channel's run alive for a recording or a TS stream and returns when it has a segment.
    pub async fn hold(
        self: &Arc<Self>,
        ch: &PlayoutChannel,
        profile: Option<&ClientProfile>,
    ) -> Result<Hold, LiveError> {
        let run = self.acquire(ch, profile, true).await?;
        run.holds.fetch_add(1, Ordering::SeqCst);
        *run.empty_since.lock().unwrap() = None;
        let hold = Hold { run: run.clone() };
        if let Err(e) = self.wait_ready(&run).await {
            drop(hold);
            self.remove_run(&run).await;
            return Err(LiveError::Failed(e));
        }
        Ok(hold)
    }

    /// An MPEG-TS stream of the channel (HDHomeRun `/auto/v<number>`).
    pub async fn open_ts(self: &Arc<Self>, ch: &PlayoutChannel) -> Result<TsStream, LiveError> {
        let hold = self.hold(ch, None).await?;
        let child = Command::new(&self.d.cfg.ffmpeg.path)
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostdin",
                "-allowed_extensions",
                "ALL",
                "-i",
            ])
            .arg(hold.playlist_path())
            .args([
                "-map",
                "0:v:0",
                "-map",
                "0:a:0?",
                "-c",
                "copy",
                "-f",
                "mpegts",
                "-mpegts_flags",
                "+resend_headers",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| {
                LiveError::Failed(format!("cannot run {}: {e}", self.d.cfg.ffmpeg.path))
            })?;
        Ok(TsStream { child, _hold: hold })
    }

    async fn remove_run(&self, run: &Arc<Run>) {
        {
            let mut st = self.state.lock().unwrap();
            if st.runs.get(&run.key).is_some_and(|r| Arc::ptr_eq(r, run)) {
                st.runs.remove(&run.key);
            }
            st.sessions.retain(|_, s| !Arc::ptr_eq(&s.run, run));
        }
        let _ = run.stop.send(true);
        let task = run.task.lock().unwrap().take();
        if let Some(mut t) = task {
            if tokio::time::timeout(Duration::from_secs(5), &mut t)
                .await
                .is_err()
            {
                t.abort();
            }
        }
        let _ = tokio::fs::remove_dir_all(&run.dir).await;
    }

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

    /// Ends a viewer's session by an admin's order: the run (ffmpeg and the tuner slot) goes at
    /// once when nobody else watches or holds it. Whether the session existed.
    pub async fn stop_now(&self, session: &str) -> bool {
        let empty_run = {
            let mut st = self.state.lock().unwrap();
            let Some(s) = st.sessions.remove(session) else {
                return false;
            };
            let run = s.run;
            let watched = run.holds.load(Ordering::SeqCst) > 0
                || st.sessions.values().any(|o| Arc::ptr_eq(&o.run, &run));
            (!watched).then_some(run)
        };
        if let Some(run) = empty_run {
            tracing::info!(channel = run.ch.vchannel, "playout stopped by an admin");
            self.remove_run(&run).await;
        }
        true
    }

    /// Everyone watching a built-in channel right now.
    pub fn viewers_list(&self) -> Vec<crate::live::ViewerInfo> {
        let st = self.state.lock().unwrap();
        st.sessions
            .iter()
            .map(|(id, s)| {
                let status = s.run.status.lock().unwrap();
                crate::live::ViewerInfo {
                    session: id.clone(),
                    channel_id: s.run.ch.id,
                    tuner_id: s.run.ch.tuner_id,
                    method: if status.method.is_empty() {
                        "starting".into()
                    } else {
                        format!("playout ({})", status.method)
                    },
                    idle_secs: s.last_seen.elapsed().as_secs(),
                }
            })
            .collect()
    }

    /// The playlist or a segment of a session's run.
    pub async fn file(
        &self,
        session: &str,
        name: &str,
    ) -> Result<(Bytes, &'static str), FetchError> {
        if !valid_file(name) {
            return Err(FetchError::NotFound);
        }
        let dir = {
            let mut st = self.state.lock().unwrap();
            let s = st.sessions.get_mut(session).ok_or(FetchError::NotFound)?;
            s.last_seen = Instant::now();
            s.run.dir.clone()
        };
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

    /// Drops idle viewers and stops runs nobody watches (or whose task ended).
    pub async fn sweep(&self) {
        let mut dead = vec![];
        {
            let mut st = self.state.lock().unwrap();
            let idle = self.d.cfg.session_idle;
            st.sessions.retain(|_, s| s.last_seen.elapsed() < idle);
            let runs: Vec<Arc<Run>> = st.runs.values().cloned().collect();
            for r in runs {
                let watched = r.holds.load(Ordering::SeqCst) > 0
                    || st.sessions.values().any(|s| Arc::ptr_eq(&s.run, &r));
                let ended = r
                    .task
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|t| t.is_finished());
                let mut empty = r.empty_since.lock().unwrap();
                if watched {
                    *empty = None;
                } else if empty.is_none() {
                    *empty = Some(Instant::now());
                }
                if ended || empty.is_some_and(|t| t.elapsed() >= self.d.cfg.run_grace) {
                    dead.push(r.clone());
                }
            }
        }
        for r in dead {
            tracing::info!(channel = r.ch.vchannel, "playout stopped");
            self.remove_run(&r).await;
        }
    }

    pub async fn stop_all(&self) {
        let runs: Vec<Arc<Run>> = self.state.lock().unwrap().runs.values().cloned().collect();
        for r in runs {
            self.remove_run(&r).await;
        }
    }
}

// ---- the run ---------------------------------------------------------------------------------

fn secs_between(a: DateTime<Utc>, b: DateTime<Utc>) -> f64 {
    (b - a).num_milliseconds() as f64 / 1000.0
}

fn ms(secs: f64) -> chrono::Duration {
    chrono::Duration::milliseconds((secs * 1000.0).round() as i64)
}

/// Whether this ffmpeg can burst-read (version 7 and later), else `-re`.
async fn detect_pace(path: &str) -> Pace {
    let out = Command::new(path)
        .arg("-version")
        .stdin(Stdio::null())
        .output()
        .await
        .ok();
    let major = out
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|t| t.lines().next().map(str::to_string))
        .and_then(|l| l.split_whitespace().nth(2).map(str::to_string))
        .and_then(|v| {
            v.trim_start_matches(|c: char| !c.is_ascii_digit())
                .split(['.', '-'])
                .next()
                .and_then(|m| m.parse::<u32>().ok())
        });
    match major {
        Some(m) if m >= 7 => Pace::Burst(8),
        _ => Pace::Realtime,
    }
}

async fn probe_file(ffprobe: &str, input: &str) -> anyhow::Result<SourceProbe> {
    let out = tokio::time::timeout(
        Duration::from_secs(30),
        Command::new(ffprobe)
            .args([
                "-v",
                "error",
                "-print_format",
                "json",
                "-show_streams",
                "-show_format",
                "-analyzeduration",
                "5000000",
                "-probesize",
                "10000000",
                input,
            ])
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| anyhow::anyhow!("ffprobe timed out"))??;
    anyhow::ensure!(
        out.status.success(),
        "ffprobe failed: {}",
        String::from_utf8_lossy(&out.stderr)
            .lines()
            .last()
            .unwrap_or("")
    );
    parse_source_probe(&String::from_utf8_lossy(&out.stdout))
        .ok_or_else(|| anyhow::anyhow!("the file has no video"))
}

impl Inner {
    async fn probe(&self, m: &SourceMedia) -> anyhow::Result<SourceProbe> {
        if let Some(p) = self.probes.lock().unwrap().get(&m.file_id) {
            return Ok(p.clone());
        }
        let mut p = match self.backend.stream_info(m).await {
            Some(p) => p,
            None => probe_file(&self.cfg.ffprobe, &m.input).await?,
        };
        p.audio = pick_audio(&p.audio_tracks, &self.backend.audio_languages().await);
        self.probes.lock().unwrap().insert(m.file_id, p.clone());
        Ok(p)
    }

    /// The file for an airing and what it contains; the prefetched one when it is the same airing.
    async fn prepare(&self, run: &Run, a: &Airing) -> anyhow::Result<(SourceMedia, SourceProbe)> {
        let pre = run
            .prefetched
            .lock()
            .unwrap()
            .take()
            .filter(|(start, _)| *start == a.starts_at)
            .map(|(_, m)| m);
        let media = match pre {
            Some(m) => m,
            None => {
                resolve_airing(
                    &*self.backend,
                    a,
                    run.ch.vchannel,
                    PickHint {
                        height: run.fmt.height,
                    },
                )
                .await?
            }
        };
        let probe = self.probe(&media).await?;
        Ok((media, probe))
    }
}

struct ItemOutcome {
    produced: f64,
    exited_ok: bool,
    stopped: bool,
    /// The programme's ffmpeg gave no segment before the deadline.
    timed_out: bool,
}

/// Deletes retired segment files a few playlists after they left the window, so a player that
/// is a little late still finds them.
struct Retired {
    dir: PathBuf,
    queue: VecDeque<String>,
}

impl Retired {
    async fn add(&mut self, files: Vec<String>) {
        self.queue.extend(files);
        while self.queue.len() > 8 {
            if let Some(f) = self.queue.pop_front() {
                let _ = tokio::fs::remove_file(self.dir.join(f)).await;
            }
        }
    }
}

async fn write_playlist(dir: &Path, st: &Stitcher) {
    let tmp = dir.join("index.m3u8.tmp");
    if tokio::fs::write(&tmp, st.render()).await.is_ok() {
        let _ = tokio::fs::rename(&tmp, dir.join("index.m3u8")).await;
    }
}

async fn tail_log(path: &Path) -> String {
    let log = tokio::fs::read_to_string(path).await.unwrap_or_default();
    log.lines()
        .rev()
        .take(3)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" | ")
}

#[allow(clippy::large_enum_variant)]
enum ItemKind {
    Programme {
        airing: Airing,
        media: SourceMedia,
        probe: SourceProbe,
        mode: VideoMode,
        seek_ms: i64,
    },
    Slate,
}

/// Everything one run needs while it follows the schedule.
struct Driver {
    d: Arc<Inner>,
    run: Arc<Run>,
    stitcher: Stitcher,
    retired: Retired,
    /// Seconds of media on the playlist so far.
    timeline: f64,
    seen_items: u32,
    pace: Pace,
}

/// The slate that plays while a programme is made ready (its file looked up, ffmpeg opening it
/// on a slow source), so a viewer sees a picture within seconds instead of a failed tune.
struct Cover {
    started: Instant,
    /// Seconds of slate played so far.
    secs: f64,
    text: Option<PathBuf>,
    deadline: Duration,
    /// When the current wait began: the file being found and read, then (from when that is done)
    /// ffmpeg opening it. Each gets the whole deadline, because a programme given up on is a
    /// slate for its entire slot.
    waiting_since: Instant,
}

impl Cover {
    fn expired(&self) -> bool {
        self.waiting_since.elapsed() > self.deadline
    }
}

/// How long a run that already has output waits (at least) before it fills with a slate.
const COVER_GRACE: Duration = Duration::from_secs(2);
const COVER_CHUNK_SECS: f64 = 2.0;

enum Prep {
    Ready(Box<(SourceMedia, SourceProbe)>),
    Failed(String),
    TimedOut,
    Stopped,
}

impl Driver {
    fn set_status(&self, f: impl FnOnce(&mut RunStatus)) {
        f(&mut self.run.status.lock().unwrap());
    }

    /// Appends new segments of `<prefix>.m3u8`; returns the seconds added.
    async fn drain(&mut self, prefix: &str, seen: &mut HashSet<String>) -> f64 {
        let text = tokio::fs::read_to_string(self.run.dir.join(format!("{prefix}.m3u8")))
            .await
            .unwrap_or_default();
        let mut added = 0.0;
        let mut changed = false;
        for (uri, dur) in parse_media_playlist(&text) {
            if !seen.insert(uri.clone()) {
                continue;
            }
            let gone = self.stitcher.push(&uri, dur);
            self.retired.add(gone).await;
            added += dur;
            changed = true;
        }
        if changed {
            write_playlist(&self.run.dir, &self.stitcher).await;
            self.set_status(|s| s.ready = true);
        }
        added
    }

    fn spawn_ffmpeg(&self, args: &[String], prefix: &str) -> Option<Child> {
        let log = std::fs::File::create(self.run.dir.join(format!("{prefix}.log"))).ok();
        let mut cmd = Command::new(&self.d.cfg.ffmpeg.path);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .kill_on_drop(true);
        match log {
            Some(l) => cmd.stderr(l),
            None => cmd.stderr(Stdio::null()),
        };
        match cmd.spawn() {
            Ok(c) => Some(c),
            Err(e) => {
                tracing::warn!("cannot run {}: {e}", self.d.cfg.ffmpeg.path);
                None
            }
        }
    }

    /// Stitches the segments of a running ffmpeg until it ends: (seconds produced, exited fine, stopped).
    /// `warm` is (the instant the item's first segment covers, the item's end): the next
    /// programme is prepared shortly before that end.
    async fn pump(
        &mut self,
        child: &mut Child,
        prefix: &str,
        warm: Option<(DateTime<Utc>, DateTime<Utc>)>,
        stop: &mut watch::Receiver<bool>,
    ) -> (f64, bool, bool) {
        let mut seen = HashSet::new();
        let mut produced = 0.0;
        let mut warmed = false;
        let mut stopped = false;
        let mut exited_ok = false;
        loop {
            tokio::select! {
                _ = stop.changed() => {
                    stopped = true;
                    let _ = child.kill().await;
                    break;
                }
                status = child.wait() => {
                    exited_ok = status.map(|s| s.success()).unwrap_or(false);
                    break;
                }
                _ = tokio::time::sleep(Duration::from_millis(120)) => {}
            }
            produced += self.drain(prefix, &mut seen).await;
            if let Some((cursor, until)) = warm {
                if !warmed
                    && secs_between(cursor + ms(produced), until)
                        <= self.d.cfg.warm_lead.as_secs_f64()
                    && until > self.d.clock.now()
                {
                    warmed = true;
                    let (d, run) = (self.d.clone(), self.run.clone());
                    tokio::spawn(async move { prefetch(d, run, until).await });
                }
            }
        }
        produced += self.drain(prefix, &mut seen).await;
        let _ = tokio::fs::remove_file(self.run.dir.join(format!("{prefix}.m3u8"))).await;
        (produced, exited_ok, stopped)
    }

    /// Runs one ffmpeg and stitches its segments until it ends. With a `cover`, a slate plays
    /// until ffmpeg has written its first segment (a slow source can take a long while to open);
    /// if that takes longer than the cover's deadline ffmpeg is stopped and `timed_out` is set.
    async fn run_item(
        &mut self,
        args: Vec<String>,
        prefix: &str,
        cursor: DateTime<Utc>,
        until: DateTime<Utc>,
        cover: Option<&mut Cover>,
        stop: &mut watch::Receiver<bool>,
    ) -> ItemOutcome {
        let Some(mut child) = self.spawn_ffmpeg(&args, prefix) else {
            return ItemOutcome {
                produced: 0.0,
                exited_ok: false,
                stopped: false,
                timed_out: false,
            };
        };
        if let Some(cv) = cover {
            let list = self.run.dir.join(format!("{prefix}.m3u8"));
            loop {
                let text = tokio::fs::read_to_string(&list).await.unwrap_or_default();
                if !parse_media_playlist(&text).is_empty() {
                    break;
                }
                let gone = matches!(child.try_wait(), Ok(Some(_)) | Err(_));
                if gone || *stop.borrow() || cv.expired() {
                    let stopped = *stop.borrow();
                    let _ = child.kill().await;
                    return ItemOutcome {
                        produced: 0.0,
                        exited_ok: false,
                        stopped,
                        timed_out: !gone && !stopped,
                    };
                }
                if self.cover_open(cv) {
                    if self.cover_step(cv, stop).await {
                        let _ = child.kill().await;
                        return ItemOutcome {
                            produced: 0.0,
                            exited_ok: false,
                            stopped: true,
                            timed_out: false,
                        };
                    }
                } else {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
        self.stitcher.begin_item(&format!("{prefix}_init.mp4"));
        let (produced, exited_ok, stopped) = self
            .pump(&mut child, prefix, Some((cursor, until)), stop)
            .await;
        ItemOutcome {
            produced,
            exited_ok,
            stopped,
            timed_out: false,
        }
    }

    /// Whether the cover slate should play now (the wait has outlasted its grace).
    fn cover_open(&self, cv: &Cover) -> bool {
        let cold = !self.run.status.lock().unwrap().ready;
        let grace = self.d.cfg.cover_grace;
        cv.started.elapsed() > if cold { grace } else { grace.max(COVER_GRACE) }
    }

    /// Plays a short slate chunk, paced so the slate never runs far ahead of the clock. True when
    /// the run was stopped.
    async fn cover_step(&mut self, cv: &mut Cover, stop: &mut watch::Receiver<bool>) -> bool {
        if cv.secs - cv.started.elapsed().as_secs_f64() > 3.0 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            return *stop.borrow();
        }
        let (secs, stopped) = self
            .slate_chunk(COVER_CHUNK_SECS, cv.text.as_deref(), stop)
            .await;
        if secs <= 0.0 {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        cv.secs += secs;
        stopped
    }

    /// One slate of `secs` seconds as its own item; (seconds produced, stopped).
    async fn slate_chunk(
        &mut self,
        secs: f64,
        text: Option<&Path>,
        stop: &mut watch::Receiver<bool>,
    ) -> (f64, bool) {
        self.seen_items += 1;
        let prefix = format!("a{}", self.seen_items);
        let text = text.zip(self.d.font.as_deref());
        let job = SlateJob {
            dur_secs: secs,
            fmt: &self.run.fmt,
            text,
            ts_offset: self.timeline,
            prefix: &prefix,
            dir: &self.run.dir,
            segment_secs: self.d.cfg.segment_secs,
            pace: self.pace,
        };
        let args = slate_args(&self.d.cfg.ffmpeg, &job);
        let n = self.seen_items;
        self.set_status(|s| {
            s.method = "slate";
            s.items = n;
        });
        if self.seen_items > 3 {
            let _ =
                tokio::fs::remove_file(self.run.dir.join(format!("a{}.log", self.seen_items - 3)))
                    .await;
        }
        let Some(mut child) = self.spawn_ffmpeg(&args, &prefix) else {
            return (0.0, false);
        };
        self.stitcher.begin_item(&format!("{prefix}_init.mp4"));
        let (produced, _, stopped) = self.pump(&mut child, &prefix, None, stop).await;
        self.timeline += produced;
        (produced, stopped)
    }

    /// Looks the programme's file up and reads what it contains in the background while a slate
    /// plays (after a moment, or at once on a cold start).
    async fn wait_prepared(
        &mut self,
        airing: &Airing,
        cv: &mut Cover,
        stop: &mut watch::Receiver<bool>,
    ) -> Prep {
        let (d, run, a) = (self.d.clone(), self.run.clone(), airing.clone());
        let mut handle =
            tokio::spawn(async move { d.prepare(&run, &a).await.map_err(|e| e.to_string()) });
        loop {
            match tokio::time::timeout(Duration::from_millis(250), &mut handle).await {
                Ok(Ok(Ok(r))) => return Prep::Ready(Box::new(r)),
                Ok(Ok(Err(e))) => return Prep::Failed(e),
                Ok(Err(e)) => return Prep::Failed(e.to_string()),
                Err(_) => {}
            }
            if *stop.borrow() {
                handle.abort();
                return Prep::Stopped;
            }
            if cv.expired() {
                handle.abort();
                return Prep::TimedOut;
            }
            if self.cover_open(cv) && self.cover_step(cv, stop).await {
                handle.abort();
                return Prep::Stopped;
            }
        }
    }
}

/// Resolves, probes and warms the programme that follows a boundary.
/// The file of an airing: a library title, or a programme on a friend's server.
async fn resolve_airing(
    backend: &dyn PlayoutBackend,
    a: &Airing,
    vchannel: i64,
    hint: PickHint,
) -> anyhow::Result<SourceMedia> {
    match (&a.remote, a.title_id) {
        (Some(r), 0) => backend.resolve_remote(r, vchannel).await,
        _ => backend.resolve(a.title_id, a.file_id, hint).await,
    }
}

async fn prefetch(d: Arc<Inner>, run: Arc<Run>, boundary: DateTime<Utc>) {
    let none = HashSet::new();
    let Plan::Programme {
        airing, seek_ms, ..
    } = plan_next(
        &*d.schedule,
        run.ch.vchannel,
        boundary,
        &none,
        d.cfg.max_slate,
    )
    .await
    else {
        return;
    };
    // A friend's server is asked only when the programme starts: no slot is held ahead of time.
    if airing.remote.is_some() && airing.title_id == 0 {
        return;
    }
    match resolve_airing(
        &*d.backend,
        &airing,
        run.ch.vchannel,
        PickHint {
            height: run.fmt.height,
        },
    )
    .await
    {
        Ok(media) => {
            let _ = d.probe(&media).await;
            d.backend.warm(&media, seek_ms).await;
            *run.prefetched.lock().unwrap() = Some((airing.starts_at, media));
        }
        Err(e) => tracing::debug!(
            channel = run.ch.vchannel,
            "preparing the next programme: {e}"
        ),
    }
}

/// The "Starting..." slate of a programme: channel, what is coming, and a note.
async fn write_cover_text(d: &Inner, run: &Run, airing: &Airing) -> Option<PathBuf> {
    d.font.as_ref()?;
    let title = match d
        .schedule
        .titles(&[airing.title_id])
        .await
        .ok()
        .and_then(|mut m| m.remove(&airing.title_id))
    {
        Some(t) => match (t.subtitle, t.season, t.episode) {
            (Some(sub), Some(s), Some(e)) => format!("{} - S{s:02}E{e:02} {sub}", t.title),
            (Some(sub), _, _) => format!("{} - {sub}", t.title),
            _ => t.title,
        },
        None => String::new(),
    };
    let path = run.dir.join("starting.txt");
    let body = if title.is_empty() {
        format!("{}\nStarting...", run.ch.name)
    } else {
        format!("{}\n{title}\nStarting...", run.ch.name)
    };
    tokio::fs::write(&path, body).await.ok().map(|_| path)
}

async fn drive(d: Arc<Inner>, run: Arc<Run>, mut stop: watch::Receiver<bool>) {
    if let Err(e) = tokio::fs::create_dir_all(&run.dir).await {
        run.status.lock().unwrap().error = Some(format!("creating {}: {e}", run.dir.display()));
        return;
    }
    let pace = *d.pace.get_or_init(|| detect_pace(&d.cfg.ffmpeg.path)).await;
    let slate_text = run.dir.join("slate.txt");
    let have_text = d.font.is_some()
        && tokio::fs::write(&slate_text, format!("{}\nBack soon", run.ch.name))
            .await
            .is_ok();
    let missing_text = run.dir.join("missing.txt");
    let have_missing = d.font.is_some()
        && tokio::fs::write(
            &missing_text,
            format!("{}\nThis programme isn't available right now", run.ch.name),
        )
        .await
        .is_ok();
    let mut dr = Driver {
        stitcher: Stitcher::new(d.cfg.list_size, d.cfg.segment_secs),
        retired: Retired {
            dir: run.dir.clone(),
            queue: VecDeque::new(),
        },
        timeline: 0.0,
        seen_items: 0,
        pace,
        d: d.clone(),
        run: run.clone(),
    };
    let mut cursor = d.clock.now();
    let mut consumed: HashSet<DateTime<Utc>> = HashSet::new();
    let mut forced_slate: Option<DateTime<Utc>> = None;
    let mut slate_failures = 0;
    // programmes that could not start in time: their slot shows "not available"
    let mut unavailable_until: Option<DateTime<Utc>> = None;
    // the cover of the programme being started, and what was prepared while it played
    let mut cover: Option<(DateTime<Utc>, Cover)> = None;
    let mut staged: Option<(DateTime<Utc>, SourceMedia, SourceProbe)> = None;
    tracing::info!(channel = run.ch.vchannel, name = %run.ch.name, w = run.fmt.width, h = run.fmt.height, "playout started");
    loop {
        if *stop.borrow() {
            break;
        }
        let now = d.clock.now();
        if now - cursor
            > chrono::Duration::from_std(d.cfg.max_lag)
                .unwrap_or_else(|_| chrono::Duration::seconds(20))
        {
            tracing::warn!(
                channel = run.ch.vchannel,
                "playout fell behind the clock; skipping to the present"
            );
            cursor = now;
        }
        let mut plan = plan_next(
            &*d.schedule,
            run.ch.vchannel,
            cursor,
            &consumed,
            d.cfg.max_slate,
        )
        .await;
        if let Some(f) = forced_slate {
            if cursor < f {
                plan = Plan::Slate {
                    until: f.min(plan.until()),
                    reason: SlateReason::Unknown,
                };
            } else {
                forced_slate = None;
            }
        }
        let until = plan.until();
        let mut slate_is_missing = false;
        let kind = match plan {
            Plan::Programme {
                airing, seek_ms, ..
            } => {
                if cover.as_ref().is_none_or(|(s, _)| *s != airing.starts_at) {
                    let text = write_cover_text(&d, &run, &airing).await;
                    cover = Some((
                        airing.starts_at,
                        Cover {
                            started: Instant::now(),
                            secs: 0.0,
                            text,
                            deadline: d.cfg.programme_deadline,
                            waiting_since: Instant::now(),
                        },
                    ));
                }
                let cv = &mut cover.as_mut().expect("set above").1;
                let ready = match staged.take().filter(|s| s.0 == airing.starts_at) {
                    Some((_, m, p)) => Ok((m, p)),
                    None => {
                        let before = cv.secs;
                        match dr.wait_prepared(&airing, cv, &mut stop).await {
                            Prep::Stopped => break,
                            Prep::TimedOut => {
                                tracing::warn!(channel = run.ch.vchannel, title = airing.title_id, "the programme could not be prepared in time; slate for its slot");
                                consumed.insert(airing.starts_at);
                                unavailable_until = Some(airing.ends_at);
                                cover = None;
                                continue;
                            }
                            Prep::Failed(e) => Err(e),
                            Prep::Ready(r) => {
                                let (m, p) = *r;
                                // the file is found: ffmpeg opening it gets a deadline of its own
                                cv.waiting_since = Instant::now();
                                if cv.secs > before {
                                    // a slate played meanwhile: plan again from where it ended
                                    cursor += ms(cv.secs - before);
                                    staged = Some((airing.starts_at, m, p));
                                    continue;
                                }
                                Ok((m, p))
                            }
                        }
                    }
                };
                match ready {
                    Ok((media, probe))
                        if probe.duration_ms.is_some_and(|dur| seek_ms + 1500 >= dur) =>
                    {
                        tracing::info!(channel = run.ch.vchannel, file = %media.path, "the file is shorter than its slot; slate for the rest");
                        consumed.insert(airing.starts_at);
                        cover = None;
                        continue;
                    }
                    Ok((media, probe)) => {
                        let mode = if run.uniform || !d.cfg.allow_copy {
                            VideoMode::Encode
                        } else {
                            decide_video(&probe, &run.fmt)
                        };
                        ItemKind::Programme {
                            airing,
                            media,
                            probe,
                            mode,
                            seek_ms,
                        }
                    }
                    Err(e) if airing.remote.is_some() || gone(&e.to_string()) => {
                        // a friend's server that can't give us this programme, or a file that is no
                        // longer there, won't play for the rest of its slot either: "not available"
                        // until it ends, asked once
                        tracing::warn!(
                            channel = run.ch.vchannel,
                            title = airing.title_id,
                            "cannot play this programme: {e}"
                        );
                        consumed.insert(airing.starts_at);
                        unavailable_until = Some(airing.ends_at);
                        cover = None;
                        continue;
                    }
                    Err(e) => {
                        tracing::warn!(
                            channel = run.ch.vchannel,
                            title = airing.title_id,
                            "cannot play: {e}"
                        );
                        forced_slate = Some((cursor + chrono::Duration::seconds(15)).min(until));
                        cover = None;
                        continue;
                    }
                }
            }
            Plan::Slate { reason, .. } => {
                slate_is_missing = reason == SlateReason::Exhausted
                    && unavailable_until.is_some_and(|u| cursor < u);
                ItemKind::Slate
            }
        };
        dr.seen_items += 1;
        let prefix = format!("a{}", dr.seen_items);
        let dur = secs_between(cursor, until).max(0.5);
        let (args, label, method) = match &kind {
            ItemKind::Programme {
                media,
                probe,
                mode,
                seek_ms,
                airing,
            } => {
                let job = ProgrammeJob {
                    input: &media.input,
                    seek_ms: *seek_ms,
                    dur_secs: dur,
                    mode: *mode,
                    probe,
                    fmt: &run.fmt,
                    ts_offset: dr.timeline,
                    prefix: &prefix,
                    dir: &run.dir,
                    segment_secs: d.cfg.segment_secs,
                    pace,
                };
                (
                    programme_args(&d.cfg.ffmpeg, &job),
                    format!("title {} ({})", airing.title_id, media.path),
                    if *mode == VideoMode::Copy {
                        "remux"
                    } else {
                        "transcode"
                    },
                )
            }
            ItemKind::Slate => {
                let (have, path) = if slate_is_missing {
                    (have_missing, &missing_text)
                } else {
                    (have_text, &slate_text)
                };
                let text = have.then(|| (path.as_path(), d.font.as_deref().unwrap_or_default()));
                let job = SlateJob {
                    dur_secs: dur,
                    fmt: &run.fmt,
                    text,
                    ts_offset: dr.timeline,
                    prefix: &prefix,
                    dir: &run.dir,
                    segment_secs: d.cfg.segment_secs,
                    pace,
                };
                (
                    slate_args(&d.cfg.ffmpeg, &job),
                    "slate".to_string(),
                    "slate",
                )
            }
        };
        tracing::info!(channel = run.ch.vchannel, item = %label, secs = dur, method, "playout item");
        dr.set_status(|s| {
            s.method = method;
            s.now_playing = label.clone();
            s.items = dr.seen_items;
        });
        // old logs are not kept
        if dr.seen_items > 3 {
            let _ =
                tokio::fs::remove_file(run.dir.join(format!("a{}.log", dr.seen_items - 3))).await;
        }
        let spawn_ts = dr.timeline;
        let cv = if matches!(kind, ItemKind::Programme { .. }) {
            cover.as_mut().map(|c| &mut c.1)
        } else {
            None
        };
        let out = dr
            .run_item(args, &prefix, cursor, until, cv, &mut stop)
            .await;
        // slate chunks that covered the start may have used the programme's first timestamps
        dr.timeline = dr.timeline.max(spawn_ts + out.produced);
        if out.stopped {
            break;
        }
        if matches!(kind, ItemKind::Programme { .. }) {
            cover = None;
        }
        if out.timed_out {
            if let ItemKind::Programme { airing, .. } = &kind {
                tracing::warn!(
                    channel = run.ch.vchannel,
                    title = airing.title_id,
                    "the programme did not start in time; slate for its slot"
                );
                consumed.insert(airing.starts_at);
                unavailable_until = Some(airing.ends_at);
            }
            continue;
        }
        if out.produced >= dur - 1.5 {
            cursor = until;
            slate_failures = 0;
            continue;
        }
        cursor += ms(out.produced);
        match &kind {
            ItemKind::Programme { airing, .. } if out.exited_ok && out.produced > 0.0 => {
                // the file ended before its slot: the rest of the slot is a slate
                consumed.insert(airing.starts_at);
            }
            ItemKind::Programme { .. } => {
                tracing::warn!(
                    channel = run.ch.vchannel,
                    "playback failed: {}",
                    tail_log(&run.dir.join(format!("{prefix}.log"))).await
                );
                forced_slate = Some((cursor + chrono::Duration::seconds(10)).min(until));
            }
            ItemKind::Slate => {
                if out.produced == 0.0 {
                    slate_failures += 1;
                    tracing::warn!(
                        channel = run.ch.vchannel,
                        "the slate failed: {}",
                        tail_log(&run.dir.join(format!("{prefix}.log"))).await
                    );
                    if slate_failures >= 3 {
                        dr.set_status(|s| s.error = Some("ffmpeg cannot produce the slate".into()));
                        break;
                    }
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    cursor = cursor.max(d.clock.now() - chrono::Duration::seconds(1));
                }
            }
        }
    }
    tracing::info!(channel = run.ch.vchannel, "playout run ended");
}

/// An error that says the file itself is gone (its source answered 404 or 410).
fn gone(e: &str) -> bool {
    e.contains("404 Not Found") || e.contains("410 Gone") || e.contains("not found: ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(codec: &str, w: i32, h: i32, fps: f64) -> SourceProbe {
        SourceProbe {
            vcodec: codec.into(),
            width: w,
            height: h,
            fps,
            pix_fmt: Some("yuv420p".into()),
            interlaced: false,
            has_audio: true,
            duration_ms: Some(60_000),
            audio_tracks: vec![],
            audio: 0,
        }
    }

    #[test]
    fn copy_only_when_the_source_is_what_the_channel_carries() {
        let f = ChannelFormat::default();
        assert_eq!(
            decide_video(&probe("h264", 1280, 720, 25.0), &f),
            VideoMode::Copy
        );
        assert_eq!(
            decide_video(&probe("h264", 1920, 1080, 25.0), &f),
            VideoMode::Encode
        );
        assert_eq!(
            decide_video(&probe("h264", 1280, 720, 23.976), &f),
            VideoMode::Encode
        );
        assert_eq!(
            decide_video(&probe("hevc", 1280, 720, 25.0), &f),
            VideoMode::Encode
        );
        let mut p = probe("h264", 1280, 720, 25.0);
        p.interlaced = true;
        assert_eq!(decide_video(&p, &f), VideoMode::Encode);
        p.interlaced = false;
        p.pix_fmt = Some("yuv420p10le".into());
        assert_eq!(decide_video(&p, &f), VideoMode::Encode);
    }

    #[test]
    fn a_client_height_caps_the_format() {
        let f = ChannelFormat {
            width: 1920,
            height: 1080,
            fps: 25,
        };
        assert_eq!(
            f.capped(Some(720)),
            ChannelFormat {
                width: 1280,
                height: 720,
                fps: 25
            }
        );
        assert_eq!(f.capped(Some(2160)), f);
        assert_eq!(f.capped(None), f);
        assert_eq!(f.capped(Some(0)), f);
    }

    #[test]
    fn probe_json_is_read() {
        let j = r#"{"streams":[{"codec_type":"video","codec_name":"h264","width":1920,"height":1080,"avg_frame_rate":"24000/1001","pix_fmt":"yuv420p","field_order":"progressive"},{"codec_type":"audio","codec_name":"ac3"}],"format":{"duration":"61.5"}}"#;
        let p = parse_source_probe(j).unwrap();
        assert_eq!(
            (
                p.vcodec.as_str(),
                p.width,
                p.height,
                p.has_audio,
                p.interlaced
            ),
            ("h264", 1920, 1080, true, false)
        );
        assert!((p.fps - 23.976).abs() < 0.001);
        assert_eq!(p.duration_ms, Some(61_500));
        assert!(parse_source_probe(r#"{"streams":[{"codec_type":"audio"}]}"#).is_none());
    }

    #[test]
    fn the_wanted_language_plays() {
        let j = r#"{"streams":[{"codec_type":"video","codec_name":"h264","width":1920,"height":1080},
            {"codec_type":"audio","tags":{"language":"ger"},"disposition":{"default":1}},
            {"codec_type":"audio","tags":{"language":"eng"},"disposition":{"default":0}}]}"#;
        let p = parse_source_probe(j).unwrap();
        assert_eq!(p.audio_tracks.len(), 2);
        assert_eq!(p.audio_tracks[0].language.as_deref(), Some("ger"));
        assert!(p.audio_tracks[0].default);
        let en = vec!["en".to_string(), "eng".into(), "english".into()];
        assert_eq!(
            pick_audio(&p.audio_tracks, &en),
            1,
            "English, though German is default"
        );
        assert_eq!(
            pick_audio(&p.audio_tracks, &["fr".into(), "fre".into()]),
            0,
            "else the default"
        );
        let t = |l: Option<&str>| AudioTrack {
            language: l.map(str::to_string),
            default: false,
        };
        assert_eq!(
            pick_audio(&[t(Some("spa")), t(None)], &en),
            1,
            "else the untagged one"
        );
        assert_eq!(pick_audio(&[t(Some("spa")), t(Some("ita"))], &en), 0);
        assert_eq!(pick_audio(&[], &en), 0);
    }

    #[test]
    fn viewer_file_names_are_checked() {
        for ok in ["index.m3u8", "a1_init.mp4", "a12_seg_00007.m4s"] {
            assert!(valid_file(ok), "{ok}");
        }
        for bad in [
            "../index.m3u8",
            "a_init.mp4",
            "a1_seg_.m4s",
            "a1_seg_x.m4s",
            "a1.m3u8",
            "a1.log",
            "slate.txt",
            "a1/seg_1.m4s",
            "a1_init.mp4/x",
        ] {
            assert!(!valid_file(bad), "{bad}");
        }
    }

    #[test]
    fn programme_args_copy_and_encode() {
        let cfg = FfmpegConfig::software("ffmpeg");
        let f = ChannelFormat::default();
        let dir = Path::new("/tmp/p");
        let p = probe("h264", 1280, 720, 25.0);
        let job = |mode, p: &SourceProbe| {
            programme_args(
                &cfg,
                &ProgrammeJob {
                    input: "http://127.0.0.1:1/stream/s/a.mkv",
                    seek_ms: 90_500,
                    dur_secs: 1200.0,
                    mode,
                    probe: p,
                    fmt: &f,
                    ts_offset: 33.0,
                    prefix: "a3",
                    dir,
                    segment_secs: 2,
                    pace: Pace::Realtime,
                },
            )
            .join(" ")
        };
        let copy = job(VideoMode::Copy, &p);
        assert!(
            copy.contains("-re ")
                && copy.contains("-ss 90.500 -fflags")
                && copy.contains("-t 1200.000")
        );
        assert!(copy.contains("-c:v copy") && !copy.contains("libx264"));
        assert!(
            copy.contains("-c:a aac -ac 2 -ar 48000") && copy.contains("-output_ts_offset 33.000")
        );
        assert!(
            copy.contains("a3_init.mp4")
                && copy.contains("/tmp/p/a3_seg_%05d.m4s")
                && copy.ends_with("/tmp/p/a3.m3u8")
        );
        let enc = job(VideoMode::Encode, &probe("hevc", 1920, 1080, 23.976));
        assert!(
            enc.contains("libx264")
                && enc.contains("scale=1280:720:force_original_aspect_ratio=decrease")
                && enc.contains("pad=1280:720")
                && enc.contains("fps=25")
                && enc.contains("format=yuv420p")
        );
        assert!(!enc.contains("yadif"));
        let mut inter = probe("mpeg2video", 720, 576, 25.0);
        inter.interlaced = true;
        assert!(job(VideoMode::Encode, &inter).contains("yadif"));
        // no audio: a silent track is mapped from a second input
        let mut silent = probe("h264", 1280, 720, 25.0);
        silent.has_audio = false;
        let s = job(VideoMode::Copy, &silent);
        assert!(s.contains("anullsrc") && s.contains("-map 1:a:0"));
        // from the start there is no -ss
        let start = programme_args(
            &cfg,
            &ProgrammeJob {
                input: "x",
                seek_ms: 0,
                dur_secs: 5.0,
                mode: VideoMode::Copy,
                probe: &p,
                fmt: &f,
                ts_offset: 0.0,
                prefix: "a1",
                dir,
                segment_secs: 2,
                pace: Pace::Burst(8),
            },
        )
        .join(" ");
        assert!(!start.contains("-ss ") && start.contains("-readrate 1 -readrate_initial_burst 8"));
    }

    #[test]
    fn hardware_encode_uses_the_configured_path() {
        let mut cfg = FfmpegConfig::software("ffmpeg");
        cfg.hwaccel = Hwaccel::Nvenc;
        cfg.caps = tachyon_playback::ffmpeg::FfmpegCaps::all();
        let f = ChannelFormat {
            width: 1920,
            height: 1080,
            fps: 30,
        };
        let a = programme_args(
            &cfg,
            &ProgrammeJob {
                input: "x",
                seek_ms: 0,
                dur_secs: 5.0,
                mode: VideoMode::Encode,
                probe: &probe("hevc", 3840, 2160, 24.0),
                fmt: &f,
                ts_offset: 0.0,
                prefix: "a1",
                dir: Path::new("/t"),
                segment_secs: 2,
                pace: Pace::Realtime,
            },
        )
        .join(" ");
        assert!(a.contains("h264_nvenc") && a.contains("-b:v 6000k") && a.contains("fps=30"));
    }

    #[test]
    fn slate_args_have_text_when_a_font_is_given() {
        let f = ChannelFormat::default();
        let cfg = FfmpegConfig::software("ffmpeg");
        let with = slate_args(
            &cfg,
            &SlateJob {
                dur_secs: 30.0,
                fmt: &f,
                text: Some((Path::new("/t/slate.txt"), "/f.ttf")),
                ts_offset: 4.0,
                prefix: "a2",
                dir: Path::new("/t"),
                segment_secs: 2,
                pace: Pace::Realtime,
            },
        )
        .join(" ");
        assert!(
            with.contains("libx264")
                && with.contains("fps=25")
                && with.contains("color=c=0x14202e:s=1280x720:r=25")
                && with.contains("drawtext=fontfile='/f.ttf':textfile='/t/slate.txt'")
                && with.contains("anullsrc")
        );
        assert!(with.contains("-t 30.000") && with.contains("a2_init.mp4"));
        let without = slate_args(
            &cfg,
            &SlateJob {
                dur_secs: 30.0,
                fmt: &f,
                text: None,
                ts_offset: 0.0,
                prefix: "a2",
                dir: Path::new("/t"),
                segment_secs: 2,
                pace: Pace::Realtime,
            },
        )
        .join(" ");
        assert!(!without.contains("drawtext"));
    }
}

/// Integration test: real ffmpeg over tiny generated files, a fake schedule, the real run loop.
#[cfg(test)]
mod it {
    use super::*;
    use crate::virt::fake::{airing, FakeSchedule};
    use std::sync::atomic::AtomicUsize;

    fn have(tool: &str) -> bool {
        std::process::Command::new(tool)
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    fn make_file(path: &Path, size: &str, secs: u32) {
        let ok = std::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                &format!("testsrc=size={size}:rate=25"),
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=44100",
                "-t",
                &secs.to_string(),
            ])
            .args([
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                "-g",
                "50",
                "-keyint_min",
                "50",
                "-sc_threshold",
                "0",
                "-c:a",
                "aac",
                "-ac",
                "2",
            ])
            .arg(path)
            .status()
            .unwrap()
            .success();
        assert!(ok, "generating {}", path.display());
    }

    struct Files {
        map: HashMap<i64, PathBuf>,
        warmed: AtomicUsize,
    }

    #[async_trait]
    impl PlayoutBackend for Files {
        async fn resolve(
            &self,
            title_id: i64,
            _file_id: Option<i64>,
            _hint: PickHint,
        ) -> anyhow::Result<SourceMedia> {
            let p = self
                .map
                .get(&title_id)
                .ok_or_else(|| anyhow::anyhow!("no file for title {title_id}"))?;
            Ok(SourceMedia {
                lease: None,
                file_id: title_id,
                input: p.to_string_lossy().into_owned(),
                source: "test".into(),
                path: p.file_name().unwrap().to_string_lossy().into_owned(),
            })
        }
        async fn warm(&self, _media: &SourceMedia, _offset_ms: i64) {
            self.warmed.fetch_add(1, Ordering::SeqCst);
        }
    }

    async fn fetch(m: &Arc<PlayoutManager>, sid: &str, name: &str) -> Option<String> {
        m.file(sid, name)
            .await
            .ok()
            .map(|(b, _)| String::from_utf8_lossy(&b).into_owned())
    }

    /// Two files and a schedule: A (copyable) has 4 s left, B follows for 4 s, then nothing is scheduled.
    fn setup(dir: &Path) -> (Arc<PlayoutManager>, Arc<Files>, PlayoutChannel) {
        let (a, b) = (dir.join("a.mp4"), dir.join("b.mp4"));
        make_file(&a, "640x360", 9);
        make_file(&b, "320x240", 9);
        let files = Arc::new(Files {
            map: HashMap::from([(1, a), (2, b)]),
            warmed: AtomicUsize::new(0),
        });
        let now = Utc::now();
        let sched = Arc::new(FakeSchedule::with(vec![
            (
                1,
                airing(
                    1,
                    now - chrono::Duration::seconds(2),
                    now + chrono::Duration::seconds(4),
                ),
            ),
            (
                1,
                airing(
                    2,
                    now + chrono::Duration::seconds(4),
                    now + chrono::Duration::seconds(8),
                ),
            ),
        ]));
        let mut cfg = PlayoutConfig::new(
            FfmpegConfig::software("ffmpeg"),
            "ffprobe".into(),
            dir.join("work"),
        );
        cfg.format = ChannelFormat {
            width: 640,
            height: 360,
            fps: 25,
        };
        cfg.cover_grace = Duration::from_secs(10);
        std::fs::create_dir_all(&cfg.work_dir).unwrap();
        let m = PlayoutManager::new(cfg, sched, files.clone(), Arc::new(SystemClock));
        let ch = PlayoutChannel {
            id: 10,
            vchannel: 1,
            name: "Seven".into(),
            tuner_id: 1,
            tuner_name: "Tachyon channels".into(),
            tuner_count: 4,
        };
        (m, files, ch)
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn rolls_from_one_programme_to_the_next_and_then_a_slate() {
        if !have("ffmpeg") || !have("ffprobe") {
            eprintln!("skipping: ffmpeg/ffprobe not available");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (m, files, ch) = setup(dir.path());

        let t0 = Instant::now();
        let s1 = m.play(&ch, None).await.expect("tune");
        let first = t0.elapsed();
        eprintln!("first segment after {first:?}");
        assert!(
            first < Duration::from_secs(8),
            "first segment took {first:?}"
        );
        assert_eq!(s1.method, "remux", "A already is 640x360@25 H.264: copied");
        // a second viewer shares the run
        let s2 = m.play(&ch, None).await.expect("second viewer");
        assert_eq!(m.runs().len(), 1);
        assert_eq!(m.runs()[0].viewers, 2);
        assert_ne!(s1.id, s2.id);
        let first_list = fetch(&m, &s1.id, "index.m3u8").await.expect("playlist");
        assert!(
            first_list.contains("#EXT-X-MAP:URI=\"a1_init.mp4\"")
                && first_list.contains("a1_seg_00000.m4s"),
            "{first_list}"
        );
        assert!(m.file(&s1.id, "a1_init.mp4").await.unwrap().0.len() > 100);
        assert!(m.file(&s1.id, "../index.m3u8").await.is_err());

        // wait for the boundary and the slate: A, B, then nothing is scheduled
        let mut list = String::new();
        let deadline = Instant::now() + Duration::from_secs(40);
        while Instant::now() < deadline {
            list = fetch(&m, &s1.id, "index.m3u8").await.unwrap_or_default();
            if list.contains("a3_seg_") && m.runs()[0].now_playing == "slate" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        assert!(
            list.contains("#EXT-X-DISCONTINUITY\n"),
            "no discontinuity at the boundary:\n{list}"
        );
        assert!(
            list.contains("a2_init.mp4") && list.contains("a3_init.mp4"),
            "B and the slate were stitched in:\n{list}"
        );
        assert!(
            files.warmed.load(Ordering::SeqCst) >= 1,
            "the next programme was warmed before the boundary"
        );
        assert_eq!(m.runs()[0].now_playing, "slate");
        // media sequence only moves forward
        let seq = |t: &str| {
            t.lines()
                .find_map(|l| l.strip_prefix("#EXT-X-MEDIA-SEQUENCE:"))
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap()
        };
        let before = seq(&list);
        tokio::time::sleep(Duration::from_secs(3)).await;
        let after = fetch(&m, &s1.id, "index.m3u8").await.unwrap();
        assert!(seq(&after) >= before);
        // every segment of the window can be fetched
        for l in after.lines().filter(|l| l.ends_with(".m4s")) {
            assert!(m.file(&s1.id, l).await.is_ok(), "{l} missing");
        }
        let run_dir = m
            .state
            .lock()
            .unwrap()
            .runs
            .values()
            .next()
            .unwrap()
            .dir
            .clone();
        m.stop(&s1.id).await;
        m.stop(&s2.id).await;
        m.stop_all().await;
        assert!(m.runs().is_empty());
        assert!(!run_dir.exists(), "files are removed with the run");
    }

    /// The MPEG-TS stream (HDHomeRun) and a recording follow the run across the boundary: they
    /// share a run whose items are all encoded alike.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ts_and_recordings_follow_the_stream_across_items() {
        if !have("ffmpeg") || !have("ffprobe") {
            eprintln!("skipping: ffmpeg/ffprobe not available");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (m, _files, ch) = setup(dir.path());
        let mut ts = m.open_ts(&ch).await.expect("ts");
        // a viewer joins the same (uniform) run
        let s = m.play(&ch, None).await.expect("viewer");
        assert_eq!(m.runs().len(), 1);
        assert_eq!(
            s.method, "transcode",
            "a run kept for a TS stream or recording re-encodes even a source that matches"
        );
        let mut total = 0usize;
        let mut first_byte = None;
        let mut last = Instant::now();
        let mut longest_gap = Duration::ZERO;
        let read_until = Instant::now() + Duration::from_secs(11);
        while Instant::now() < read_until {
            match tokio::time::timeout(Duration::from_secs(6), ts.next_chunk()).await {
                Ok(Ok(Some(c))) => {
                    first_byte.get_or_insert(c[0]);
                    total += c.len();
                    longest_gap = longest_gap.max(last.elapsed());
                    last = Instant::now();
                }
                other => panic!("the TS stream stopped after {total} bytes: {other:?}"),
            }
        }
        eprintln!("TS: {total} bytes in 11 s, longest gap {longest_gap:?}");
        assert_eq!(first_byte, Some(0x47), "MPEG-TS sync byte");
        assert!(total > 188 * 100, "only {total} bytes of TS");
        assert!(
            longest_gap < Duration::from_secs(4),
            "the TS stream stalled for {longest_gap:?}"
        );
        drop(ts);

        // the stitched window (A, B and the slate) decodes without an error (checked on a finished copy)
        let list = fetch(&m, &s.id, "index.m3u8").await.unwrap();
        assert!(list.contains("#EXT-X-DISCONTINUITY\n"), "{list}");
        let run_dir = m
            .state
            .lock()
            .unwrap()
            .runs
            .values()
            .next()
            .unwrap()
            .dir
            .clone();
        let copy = dir.path().join("copy");
        std::fs::create_dir_all(&copy).unwrap();
        for l in list
            .lines()
            .filter(|l| l.ends_with(".m4s") || l.contains("URI="))
        {
            let name = l.split('"').nth(1).unwrap_or(l);
            std::fs::copy(run_dir.join(name), copy.join(name)).unwrap();
        }
        std::fs::write(copy.join("index.m3u8"), format!("{list}#EXT-X-ENDLIST\n")).unwrap();
        let out = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(copy.join("index.m3u8"))
            .args(["-f", "null", "-"])
            .output()
            .unwrap();
        assert!(
            out.status.success() && out.stderr.is_empty(),
            "decoding the stitched playlist: {}",
            String::from_utf8_lossy(&out.stderr)
        );

        // a recording: ffmpeg copies the live playlist (what the DVR does) across the boundary
        let hold = m.hold(&ch, None).await.expect("hold");
        let rec = dir.path().join("rec.mkv");
        let out = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-allowed_extensions", "ALL", "-i"])
            .arg(hold.playlist_path())
            .args([
                "-t", "6", "-map", "0:v:0", "-map", "0:a?", "-c", "copy", "-f", "matroska",
            ])
            .arg(&rec)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "recording: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(std::fs::metadata(&rec).unwrap().len() > 10_000);
        drop(hold);
        m.stop_all().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_gap_plays_a_slate_and_idle_runs_stop() {
        if !have("ffmpeg") {
            eprintln!("skipping: ffmpeg not available");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let sched = Arc::new(FakeSchedule::with(vec![]));
        let mut cfg = PlayoutConfig::new(
            FfmpegConfig::software("ffmpeg"),
            "ffprobe".into(),
            dir.path().to_path_buf(),
        );
        cfg.format = ChannelFormat {
            width: 320,
            height: 180,
            fps: 25,
        };
        cfg.session_idle = Duration::from_millis(300);
        cfg.run_grace = Duration::from_millis(300);
        let m = PlayoutManager::new(
            cfg,
            sched,
            Arc::new(Files {
                map: HashMap::new(),
                warmed: AtomicUsize::new(0),
            }),
            Arc::new(SystemClock),
        );
        let ch = PlayoutChannel {
            id: 1,
            vchannel: 5,
            name: "Empty".into(),
            tuner_id: 1,
            tuner_name: "t".into(),
            tuner_count: 1,
        };
        let s = m
            .play(&ch, None)
            .await
            .expect("a slate starts with nothing scheduled");
        assert_eq!(m.runs()[0].now_playing, "slate");
        let list = fetch(&m, &s.id, "index.m3u8").await.unwrap();
        assert!(list.contains("#EXTINF") && !list.contains("DISCONTINUITY"));
        // another channel on a one-slot tuner is refused
        let other = PlayoutChannel {
            id: 2,
            vchannel: 6,
            ..ch.clone()
        };
        assert!(matches!(
            m.play(&other, None).await,
            Err(LiveError::Busy { .. })
        ));
        // nobody fetches: the viewer times out, then the run stops
        tokio::time::sleep(Duration::from_millis(700)).await;
        m.sweep().await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        m.sweep().await;
        assert!(m.runs().is_empty(), "the idle run was stopped");
    }

    /// A backend whose lookups are slow (a remote that takes ages to answer), and that knows
    /// the file's streams from the catalog.
    struct Slow {
        files: HashMap<i64, PathBuf>,
        /// Title ids whose lookup never finishes.
        stuck: Vec<i64>,
        delay: Duration,
        resolved: AtomicUsize,
        catalog: Option<SourceProbe>,
    }

    #[async_trait]
    impl PlayoutBackend for Slow {
        async fn resolve(
            &self,
            title_id: i64,
            _file_id: Option<i64>,
            _hint: PickHint,
        ) -> anyhow::Result<SourceMedia> {
            if self.stuck.contains(&title_id) {
                std::future::pending::<()>().await;
            }
            tokio::time::sleep(self.delay).await;
            self.resolved.fetch_add(1, Ordering::SeqCst);
            let p = self
                .files
                .get(&title_id)
                .ok_or_else(|| anyhow::anyhow!("no file"))?;
            Ok(SourceMedia {
                lease: None,
                file_id: title_id,
                input: p.to_string_lossy().into_owned(),
                source: "test".into(),
                path: "f.mp4".into(),
            })
        }
        async fn warm(&self, _media: &SourceMedia, _offset_ms: i64) {}
        async fn stream_info(&self, _media: &SourceMedia) -> Option<SourceProbe> {
            self.catalog.clone()
        }
    }

    fn slow_manager(
        dir: &Path,
        backend: Arc<Slow>,
        sched: Arc<FakeSchedule>,
        ffprobe: &str,
        deadline: Duration,
    ) -> (Arc<PlayoutManager>, PlayoutChannel) {
        let mut cfg = PlayoutConfig::new(
            FfmpegConfig::software("ffmpeg"),
            ffprobe.into(),
            dir.join("work"),
        );
        cfg.format = ChannelFormat {
            width: 320,
            height: 180,
            fps: 25,
        };
        cfg.programme_deadline = deadline;
        cfg.start_timeout = Duration::from_secs(10);
        std::fs::create_dir_all(&cfg.work_dir).unwrap();
        let m = PlayoutManager::new(cfg, sched, backend, Arc::new(SystemClock));
        (
            m,
            PlayoutChannel {
                id: 3,
                vchannel: 7,
                name: "Slow TV".into(),
                tuner_id: 1,
                tuner_name: "t".into(),
                tuner_count: 2,
            },
        )
    }

    fn catalog_probe() -> SourceProbe {
        SourceProbe {
            vcodec: "h264".into(),
            width: 320,
            height: 240,
            fps: 0.0,
            pix_fmt: None,
            interlaced: false,
            has_audio: true,
            duration_ms: Some(30_000),
            audio_tracks: vec![],
            audio: 0,
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_slate_airs_first_and_the_programme_rolls_in_when_it_is_ready() {
        if !have("ffmpeg") {
            eprintln!("skipping: ffmpeg not available");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.mp4");
        make_file(&f, "320x240", 30);
        // ffprobe is not there: the catalog's stream info is all playout has
        let backend = Arc::new(Slow {
            files: HashMap::from([(1, f)]),
            stuck: vec![],
            delay: Duration::from_secs(6),
            resolved: AtomicUsize::new(0),
            catalog: Some(catalog_probe()),
        });
        let now = Utc::now();
        let sched = Arc::new(FakeSchedule::with(vec![(
            7,
            airing(
                1,
                now - chrono::Duration::seconds(1),
                now + chrono::Duration::seconds(40),
            ),
        )]));
        let (m, ch) = slow_manager(
            dir.path(),
            backend.clone(),
            sched,
            "/nonexistent/ffprobe",
            Duration::from_secs(45),
        );
        let t0 = Instant::now();
        let s = m
            .play(&ch, None)
            .await
            .expect("the tune succeeds with the slate");
        assert!(
            t0.elapsed() < Duration::from_secs(5),
            "first segment from the slate in {:?}",
            t0.elapsed()
        );
        assert_eq!(
            backend.resolved.load(Ordering::SeqCst),
            0,
            "the programme is not even resolved yet"
        );
        let list = fetch(&m, &s.id, "index.m3u8").await.unwrap();
        assert!(
            list.contains("#EXTINF") && !list.contains("DISCONTINUITY"),
            "only the slate so far"
        );
        // the programme follows (a discontinuity) once it is ready
        let mut rolled = false;
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let list = fetch(&m, &s.id, "index.m3u8").await.unwrap_or_default();
            if m.runs()[0].now_playing.starts_with("title 1")
                && list.contains("#EXT-X-DISCONTINUITY")
            {
                rolled = true;
                break;
            }
        }
        assert!(rolled, "the programme took over from the slate");
        assert_eq!(backend.resolved.load(Ordering::SeqCst), 1);
        m.stop_all().await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_programme_that_never_becomes_ready_gets_a_slot_slate_and_the_run_goes_on() {
        if !have("ffmpeg") {
            eprintln!("skipping: ffmpeg not available");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("b.mp4");
        make_file(&f, "320x240", 30);
        let backend = Arc::new(Slow {
            files: HashMap::from([(2, f)]),
            stuck: vec![1],
            delay: Duration::from_millis(10),
            resolved: AtomicUsize::new(0),
            catalog: Some(catalog_probe()),
        });
        let now = Utc::now();
        let sched = Arc::new(FakeSchedule::with(vec![
            (
                7,
                airing(
                    1,
                    now - chrono::Duration::seconds(1),
                    now + chrono::Duration::seconds(14),
                ),
            ),
            (
                7,
                airing(
                    2,
                    now + chrono::Duration::seconds(14),
                    now + chrono::Duration::seconds(60),
                ),
            ),
        ]));
        let (m, ch) = slow_manager(
            dir.path(),
            backend,
            sched,
            "/nonexistent/ffprobe",
            Duration::from_secs(4),
        );
        let s = m.play(&ch, None).await.expect("tune");
        // past the deadline the run is still there and still producing
        tokio::time::sleep(Duration::from_secs(7)).await;
        assert_eq!(m.runs().len(), 1, "the run did not end");
        assert!(fetch(&m, &s.id, "index.m3u8")
            .await
            .unwrap()
            .contains("#EXTINF"));
        assert!(!m.runs()[0].now_playing.starts_with("title 1"));
        // and moves on to the next programme at its boundary
        let mut next = false;
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let _ = fetch(&m, &s.id, "index.m3u8").await;
            if m.runs()
                .first()
                .is_some_and(|r| r.now_playing.starts_with("title 2"))
            {
                next = true;
                break;
            }
        }
        assert!(next, "the next programme aired");
        m.stop_all().await;
    }

    #[tokio::test]
    async fn catalog_stream_info_is_used_without_ffprobe() {
        let backend = Arc::new(Slow {
            files: HashMap::new(),
            stuck: vec![],
            delay: Duration::ZERO,
            resolved: AtomicUsize::new(0),
            catalog: Some(catalog_probe()),
        });
        let dir = tempfile::tempdir().unwrap();
        let (m, _) = slow_manager(
            dir.path(),
            backend,
            Arc::new(FakeSchedule::with(vec![])),
            "/nonexistent/ffprobe",
            Duration::from_secs(1),
        );
        let media = SourceMedia {
            lease: None,
            file_id: 9,
            input: "http://127.0.0.1:1/never".into(),
            source: "s".into(),
            path: "p".into(),
        };
        let p = m.d.probe(&media).await.expect("no ffprobe needed");
        assert_eq!((p.vcodec.as_str(), p.height), ("h264", 240));
        // without catalog info the fallback is ffprobe, which is missing here
        let backend = Arc::new(Slow {
            files: HashMap::new(),
            stuck: vec![],
            delay: Duration::ZERO,
            resolved: AtomicUsize::new(0),
            catalog: None,
        });
        let (m, _) = slow_manager(
            dir.path(),
            backend,
            Arc::new(FakeSchedule::with(vec![])),
            "/nonexistent/ffprobe",
            Duration::from_secs(1),
        );
        assert!(m.d.probe(&media).await.is_err());
    }

    struct Routing;
    #[async_trait]
    impl PlayoutBackend for Routing {
        async fn resolve(
            &self,
            title_id: i64,
            _file_id: Option<i64>,
            _hint: PickHint,
        ) -> anyhow::Result<SourceMedia> {
            Ok(SourceMedia {
                lease: None,
                file_id: title_id,
                input: format!("local:{title_id}"),
                source: "disk".into(),
                path: "x".into(),
            })
        }
        async fn resolve_remote(
            &self,
            r: &tachyon_channels::model::RemoteRef,
            vchannel: i64,
        ) -> anyhow::Result<SourceMedia> {
            Ok(SourceMedia {
                lease: None,
                file_id: -1,
                input: format!(
                    "friend:{}:{}:{vchannel}",
                    r.machine_identifier, r.rating_key
                ),
                source: "plex-x".into(),
                path: "y".into(),
            })
        }
        async fn warm(&self, _media: &SourceMedia, _offset_ms: i64) {}
    }

    fn remote_airing(title_id: i64, remote: Option<tachyon_channels::model::RemoteRef>) -> Airing {
        let t = Utc::now();
        Airing {
            title_id,
            file_id: None,
            starts_at: t,
            ends_at: t + chrono::Duration::minutes(30),
            offset_ms: 0,
            remote,
        }
    }

    #[tokio::test]
    async fn a_remote_airing_resolves_through_the_friend_path_and_a_library_one_does_not() {
        let hint = PickHint { height: 720 };
        let r = tachyon_channels::model::RemoteRef {
            machine_identifier: "m1".into(),
            rating_key: "42".into(),
            ..Default::default()
        };
        let m = resolve_airing(&Routing, &remote_airing(0, Some(r.clone())), 7, hint)
            .await
            .unwrap();
        assert_eq!(m.input, "friend:m1:42:7");
        // a title in the library plays locally even when it also carries a remote reference
        let m = resolve_airing(&Routing, &remote_airing(5, Some(r)), 7, hint)
            .await
            .unwrap();
        assert_eq!(m.input, "local:5");
        // and the default backend refuses remote programmes it was not built for
        struct Plain;
        #[async_trait]
        impl PlayoutBackend for Plain {
            async fn resolve(
                &self,
                _t: i64,
                _f: Option<i64>,
                _h: PickHint,
            ) -> anyhow::Result<SourceMedia> {
                anyhow::bail!("no")
            }
            async fn warm(&self, _m: &SourceMedia, _o: i64) {}
        }
        let r = tachyon_channels::model::RemoteRef {
            machine_identifier: "m".into(),
            rating_key: "1".into(),
            ..Default::default()
        };
        assert!(resolve_airing(&Plain, &remote_airing(0, Some(r)), 1, hint)
            .await
            .unwrap_err()
            .to_string()
            .contains("friends"));
    }
}
