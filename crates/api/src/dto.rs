//! Wire types for the v1 client API. Field names and shapes follow `docs/api.md`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Movie,
    Show,
    Season,
    Episode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Badge {
    BingeReady,
    NewEpisode,
    NewSeries,
    Returning,
    Ended,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Art {
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub thumb: Option<String>,
    pub bg: String,
    pub ink: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TitleCard {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub year: Option<i32>,
    pub badge: Option<Badge>,
    pub art: Art,
    pub meta: String,
    pub progress: Option<f64>,
    pub playable: bool,
    /// Season number, for season cards.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub number: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeCard {
    #[serde(flatten)]
    pub card: TitleCard,
    pub show_id: String,
    pub show_title: String,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub absolute_number: Option<i32>,
    pub code: String,
    pub duration_ms: Option<i64>,
    pub position_ms: Option<i64>,
    pub watched: bool,
    pub ready: bool,
    pub overview: Option<String>,
}

/// A row item: a plain card or an episode card (they serialise flat either way).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
#[allow(clippy::large_enum_variant)]
pub enum Card {
    Episode(Box<EpisodeCard>),
    Title(TitleCard),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hero {
    #[serde(flatten)]
    pub card: TitleCard,
    pub overview: Option<String>,
    pub label: String,
    pub next: Option<EpisodeCard>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub title: String,
    pub style: String,
    pub items: Vec<Card>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Home {
    pub hero: Option<Hero>,
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Library {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub count: i64,
    pub count_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleDetail {
    #[serde(flatten)]
    pub card: TitleCard,
    pub overview: Option<String>,
    pub genres: Vec<String>,
    pub runtime_ms: Option<i64>,
    pub first_aired: Option<String>,
    pub last_aired: Option<String>,
    pub season_count: Option<i64>,
    pub episode_count: Option<i64>,
    pub ready_count: Option<i64>,
    pub tags: Vec<String>,
    pub next: Option<EpisodeCard>,
    pub seasons: Vec<TitleCard>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub index: i32,
    #[serde(rename = "type")]
    pub kind: String,
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoInfo {
    pub codec: String,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub bitrate_kbps: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaySession {
    pub id: String,
    pub title: Card,
    pub url: String,
    pub mime: String,
    pub container: String,
    pub start_ms: i64,
    pub duration_ms: Option<i64>,
    pub ready: bool,
    pub tracks: Vec<Track>,
    pub video: Option<VideoInfo>,
    pub source_label: String,
    pub next: Option<EpisodeCard>,
    /// `direct`, `remux` or `transcode`: how `url` delivers the file.
    pub method: String,
    /// The HLS master playlist when `method` is not `direct` (same as `url` then).
    pub hls_url: Option<String>,
    /// Why the file is not played directly (empty for direct play).
    pub reasons: Vec<String>,
    /// Text subtitles (embedded and sidecar files) the client can load as WebVTT.
    pub subtitles: Vec<SubtitleDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleDto {
    /// Embedded tracks keep their stream index; sidecar files are numbered from 1000.
    pub index: i32,
    pub language: Option<String>,
    pub title: Option<String>,
    pub codec: String,
    /// WebVTT: `/api/v1/subtitles/{session}/{index}.vtt`.
    pub url: String,
    pub external: bool,
    pub forced: bool,
    pub default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceStatus {
    pub name: String,
    pub online: bool,
    pub latency_ms: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    pub version: String,
    pub indexed_files: Option<u64>,
    pub total_files: i64,
    pub indexed_bytes: Option<u64>,
    pub total_bytes: i64,
    pub sources: Vec<SourceStatus>,
    pub median_start_ms: Option<u64>,
    /// Titles the metadata worker has enriched, of `metadata_total` (absent when it does not run).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata_done: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata_total: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserDto {
    pub id: String,
    pub name: String,
    pub admin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileDto {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginResponse {
    pub token: String,
    pub user: UserDto,
    pub profiles: Vec<ProfileDto>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub position_ms: i64,
    #[serde(default)]
    pub paused: bool,
}
