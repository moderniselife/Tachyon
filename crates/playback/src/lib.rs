//! Playback: what each client can play, and how to get the file to it.
//!
//! - [`decision`]: client capability profile + file facts → direct play, remux or transcode.
//! - [`plan`] and [`hls`]: segment plans and m3u8 text.
//! - [`download`]: offline downloads (quality ladder, one-MP4 ffmpeg arguments).
//! - [`ffmpeg`]: ffmpeg argument building (software, VAAPI, QSV, NVENC, tone mapping).
//! - [`fmp4`]: turns ffmpeg's segment files into HLS fMP4 segments with absolute timestamps.
//! - [`vtt`] and [`subs`]: subtitles to WebVTT; sidecar discovery.
//! - [`probe`]: ffprobe output → track info.
//! - [`live`]: ffmpeg arguments for live MPEG-TS to sliding-window HLS fMP4 (Live TV).
//! - [`worker`]: the hub for remote transcode workers (registration, jobs, uploaded segments).
//! - [`manager`]: the transcode manager (sessions, ffmpeg processes, limits, cleanup).

pub mod audio_level;
pub mod decision;
pub mod download;
pub mod dub;
pub mod failover;
pub mod ffmpeg;
pub mod fmp4;
pub mod hls;
pub mod live;
pub mod manager;
pub mod media;
pub mod plan;
pub mod probe;
pub mod profile;
pub mod quality;
pub mod source_fit;
pub mod subs;
pub mod vtt;
pub mod worker;

pub use decision::{
    conversion_note, decide, AudioPlan, Decision, Method, Selection, VideoCodecOut, VideoPlan,
};
pub use failover::{choose, AltKind, FailoverReport, FileFacts, Siblings, Switch};
pub use manager::{
    Backend, FetchError, PlaybackConfig, PlaybackService, Sidecar, StartError, StartRequest,
    StartStage, Started, SubtitleEntry, DOWNLOADED_BASE, SIDECAR_BASE,
};
pub use media::{AudioStream, MediaInfo, SubStream, VideoStream};
pub use profile::{ClientProfile, PlayRequest};
pub use quality::{Advice, Level as QualityLevel};
