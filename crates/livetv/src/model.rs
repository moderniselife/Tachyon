//! Rows and JSON shapes. IDs are opaque strings on the wire (see `docs/api.md`).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize, Serializer};
use sqlx::FromRow;

pub fn ser_id<S: Serializer>(v: &i64, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&v.to_string())
}

pub fn ser_opt_id<S: Serializer>(v: &Option<i64>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(v) => s.serialize_str(&v.to_string()),
        None => s.serialize_none(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TunerKind {
    #[serde(alias = "hdhr")]
    Hdhomerun,
    M3u,
    /// The built-in channels; not accepted in the config file (see [`crate::virt`]).
    Virtual,
}

impl TunerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hdhomerun => "hdhomerun",
            Self::M3u => "m3u",
            Self::Virtual => "virtual",
        }
    }
}

/// A tuner source in the config file (`[[tuners]]`).
#[derive(Debug, Clone, Deserialize)]
pub struct TunerConfig {
    pub name: String,
    pub kind: TunerKind,
    /// HDHomeRun: the device's base URL (`http://192.168.1.124:5005`). M3U: the playlist URL.
    pub url: String,
    /// XMLTV guide URL. HDHomeRun tuners that emulate the device default to `<url>/epg.xml`.
    #[serde(default, alias = "xmltv")]
    pub xmltv_url: Option<String>,
    /// Simultaneous streams. HDHomeRun: read from `/discover.json` unless set here. M3U: default 4.
    #[serde(default)]
    pub tuner_count: Option<i32>,
    /// HDHomeRun EXTEND/SCRIBE models only: have the device transcode (`mobile`, `internet720`, ...).
    #[serde(default, alias = "transcode")]
    pub device_transcode: Option<String>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Tuner {
    #[serde(serialize_with = "ser_id")]
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub url: String,
    pub xmltv_url: Option<String>,
    pub tuner_count: i32,
    pub device_transcode: Option<String>,
    /// The directory index this tuner was added from, if any.
    pub source_dir: Option<String>,
    pub enabled: bool,
    pub origin: String,
    pub last_refresh_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub channel_count: i64,
    pub programme_count: i64,
}

/// A tuner with what is using it right now.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunerStatus {
    #[serde(flatten)]
    pub tuner: Tuner,
    /// Channels being streamed or recorded (one slot each, however many viewers).
    pub in_use: usize,
    pub live_viewers: usize,
    pub recordings: usize,
}

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Channel {
    #[serde(serialize_with = "ser_id")]
    pub id: i64,
    #[serde(serialize_with = "ser_id")]
    pub tuner_id: i64,
    pub tuner_name: String,
    pub number: String,
    pub name: String,
    pub logo: Option<String>,
    pub hd: bool,
    pub group_title: Option<String>,
    pub enabled: bool,
    pub favourite: bool,
    #[serde(skip)]
    pub stream_url: String,
    /// Copy-protected: the tuner won't stream it.
    pub drm: bool,
    /// What the lineup says the stream carries (ffprobe names), used to decide copy or transcode up front.
    #[serde(skip)]
    pub video_codec: Option<String>,
    #[serde(skip)]
    pub audio_codec: Option<String>,
    /// The network it belongs to (Seven, ABC, "Your channels", ...); filled in by `LiveTv`, not the database.
    #[sqlx(skip)]
    pub network: Option<crate::networks::ChannelNetwork>,
    /// The categories its group names ("News", "Kids"); filled in with the network.
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    /// The playlist's own id for it (`tvg-id`: `ComedyCentralSouthPark.us@BR`).
    #[sqlx(default)]
    #[serde(skip)]
    pub source_key: Option<String>,
    /// Where this feed is for ("Brazil"), when its playlist says; filled in with the network.
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// The language that region speaks (ISO 639-1), a guess from the region.
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The playlist marks it "[Geo-blocked]" for a country this server is not in: hidden unless the
    /// "Geo-blocked" category is picked (or it is a favourite). Filled in with the network.
    #[sqlx(skip)]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub geo_blocked: bool,
}

#[derive(Debug, Clone, Serialize, FromRow, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Programme {
    #[serde(serialize_with = "ser_id")]
    pub id: i64,
    #[serde(serialize_with = "ser_id")]
    pub channel_id: i64,
    #[serde(rename = "start")]
    pub start_at: DateTime<Utc>,
    #[serde(rename = "stop")]
    pub stop_at: DateTime<Utc>,
    pub title: String,
    pub subtitle: Option<String>,
    pub description: Option<String>,
    pub episode_num: Option<String>,
    pub categories: Vec<String>,
    pub icon: Option<String>,
    pub is_new: bool,
    pub is_premiere: bool,
    /// The recording that covers this programme, if there is one.
    #[serde(serialize_with = "ser_opt_id")]
    pub recording_id: Option<i64>,
    pub recording_state: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NowNext {
    #[serde(serialize_with = "ser_id")]
    pub channel_id: i64,
    pub now: Option<Programme>,
    pub next: Option<Programme>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuideChannel {
    #[serde(serialize_with = "ser_id")]
    pub channel_id: i64,
    pub programmes: Vec<Programme>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Guide {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub channels: Vec<GuideChannel>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    #[serde(serialize_with = "ser_id")]
    pub id: i64,
    pub kind: String,
    pub title: Option<String>,
    pub keyword: Option<String>,
    #[serde(serialize_with = "ser_opt_id")]
    pub channel_id: Option<i64>,
    pub new_only: bool,
    pub pad_before_secs: i32,
    pub pad_after_secs: i32,
    pub keep_last: Option<i32>,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    #[serde(serialize_with = "ser_id")]
    pub id: i64,
    #[serde(serialize_with = "ser_opt_id")]
    pub rule_id: Option<i64>,
    #[serde(serialize_with = "ser_opt_id")]
    pub channel_id: Option<i64>,
    #[serde(serialize_with = "ser_opt_id")]
    pub programme_id: Option<i64>,
    pub channel_name: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub description: Option<String>,
    pub episode_num: Option<String>,
    #[serde(skip)]
    pub season: Option<i32>,
    #[serde(skip)]
    pub episode: Option<i32>,
    pub icon: Option<String>,
    pub is_new: bool,
    #[serde(rename = "start")]
    pub start_at: DateTime<Utc>,
    #[serde(rename = "stop")]
    pub stop_at: DateTime<Utc>,
    pub pad_before_secs: i32,
    pub pad_after_secs: i32,
    /// scheduled | conflict | recording | recorded | failed | cancelled
    pub state: String,
    /// Why it is in conflict or failed.
    pub detail: Option<String>,
    pub file_path: Option<String>,
    pub size_bytes: Option<i64>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    /// The catalog title (episode) of the recorded file once it has been ingested: play it like any title.
    #[sqlx(default)]
    #[serde(serialize_with = "ser_opt_id")]
    pub title_id: Option<i64>,
}

impl Recording {
    /// When the recorder starts and stops (programme times plus padding).
    pub fn window(&self) -> (DateTime<Utc>, DateTime<Utc>) {
        (
            self.start_at - chrono::Duration::seconds(self.pad_before_secs as i64),
            self.stop_at + chrono::Duration::seconds(self.pad_after_secs as i64),
        )
    }
}

/// Normalised channel name for guide matching: lower-case letters and digits only.
pub fn norm_name(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// A numeric sort key for channel numbers: "10" < "10.1" < "11"; unparsable ones go last.
pub fn number_sort(number: &str, fallback_index: usize) -> i32 {
    match number.trim().replace('-', ".").parse::<f64>() {
        Ok(n) if n.is_finite() && (0.0..=1_000_000.0).contains(&n) => (n * 100.0).round() as i32,
        _ => 200_000_000 + fallback_index as i32,
    }
}
