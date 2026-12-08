use super::device_profile::DeviceProfile;
use super::enums::*;
use super::item::BaseItemDto;
use super::media::MediaSourceInfo;
use crate::Guid;
use serde::{Deserialize, Serialize};

/// Body of `POST /Items/{itemId}/PlaybackInfo`. Everything is optional; the same values
/// may arrive as query parameters instead (Swiftfin and web send a body, older clients
/// send query only). A server should merge them, body first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct PlaybackInfoDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<Guid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_streaming_bitrate: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_time_ticks: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_stream_index: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_stream_index: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_audio_channels: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_source_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live_stream_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_profile: Option<DeviceProfile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enable_direct_play: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enable_direct_stream: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enable_transcoding: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_video_stream_copy: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_audio_stream_copy: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_open_live_stream: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub always_burn_in_subtitle_when_transcoding: Option<bool>,
}

/// Response of `POST /Items/{itemId}/PlaybackInfo`. `PlaySessionId` must be echoed back
/// in the `/Sessions/Playing*` reports and on stream URLs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct PlaybackInfoResponse {
    pub media_sources: Vec<MediaSourceInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub play_session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<PlaybackErrorCode>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct QueueItem {
    pub id: Guid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist_item_id: Option<String>,
}

/// `POST /Sessions/Playing`. Returns 204. `ItemId`, `PlayMethod`, `IsPaused`, `IsMuted`,
/// `CanSeek`, `RepeatMode`, `PlaybackOrder` are non-null in the Kotlin SDK, but other
/// clients omit them, so they all default on input.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct PlaybackStartInfo {
    pub item_id: Guid,
    pub can_seek: bool,
    pub is_paused: bool,
    pub is_muted: bool,
    pub play_method: PlayMethod,
    pub repeat_mode: RepeatMode,
    pub playback_order: PlaybackOrder,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<BaseItemDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_source_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_stream_index: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_stream_index: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position_ticks: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playback_start_time_ticks: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume_level: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brightness: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aspect_ratio: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live_stream_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub play_session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub now_playing_queue: Option<Vec<QueueItem>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist_item_id: Option<String>,
}

/// `POST /Sessions/Playing/Progress`: same shape as the start info. Sent every ~10 s
/// and on pause/resume/seek.
pub type PlaybackProgressInfo = PlaybackStartInfo;

/// `POST /Sessions/Playing/Stopped`. `PositionTicks` is where playback ended; the server
/// derives played/resume state from it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct PlaybackStopInfo {
    pub item_id: Guid,
    pub failed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<BaseItemDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_source_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position_ticks: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live_stream_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub play_session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_media_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist_item_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub now_playing_queue: Option<Vec<QueueItem>>,
}
