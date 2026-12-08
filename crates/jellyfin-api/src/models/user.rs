use super::enums::{SubtitlePlaybackMode, SyncPlayUserAccessType};
use super::guid_list::GuidList;
use crate::Guid;
use serde::{Deserialize, Serialize};

/// `POST /Users/AuthenticateByName` request body. `Pw` may be empty or absent for
/// passwordless users. Old clients also send `Password` / `PasswordMd5`; Tachyon ignores them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct AuthenticateUserByName {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pw: Option<String>,
}

/// `POST /Users/AuthenticateWithQuickConnect` request body.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct QuickConnectDto {
    pub secret: String,
}

/// `POST /QuickConnect/Initiate` and `GET /QuickConnect/Connect?secret=` response.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct QuickConnectResult {
    pub authenticated: bool,
    pub secret: String,
    /// Six digits shown to the user.
    pub code: String,
    pub device_id: String,
    pub device_name: String,
    pub app_name: String,
    pub app_version: String,
    pub date_added: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct UserConfiguration {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_language_preference: Option<String>,
    pub play_default_audio_track: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle_language_preference: Option<String>,
    pub display_missing_episodes: bool,
    pub grouped_folders: GuidList,
    pub subtitle_mode: SubtitlePlaybackMode,
    pub display_collections_view: bool,
    pub enable_local_password: bool,
    pub ordered_views: GuidList,
    pub latest_items_excludes: GuidList,
    pub my_media_excludes: GuidList,
    pub hide_played_in_latest: bool,
    pub remember_audio_selections: bool,
    pub remember_subtitle_selections: bool,
    pub enable_next_episode_auto_play: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cast_receiver_id: Option<String>,
}

impl Default for UserConfiguration {
    fn default() -> Self {
        Self {
            audio_language_preference: None,
            play_default_audio_track: true,
            subtitle_language_preference: None,
            display_missing_episodes: false,
            grouped_folders: GuidList::default(),
            subtitle_mode: SubtitlePlaybackMode::Default,
            display_collections_view: false,
            enable_local_password: false,
            ordered_views: GuidList::default(),
            latest_items_excludes: GuidList::default(),
            my_media_excludes: GuidList::default(),
            hide_played_in_latest: true,
            remember_audio_selections: true,
            remember_subtitle_selections: true,
            enable_next_episode_auto_play: true,
            cast_receiver_id: None,
        }
    }
}

/// Full policy. The Kotlin SDK needs every boolean/int/provider-id key present, so all
/// of these are always serialized. `Default` is a regular non-admin user who may play.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct UserPolicy {
    pub is_administrator: bool,
    pub is_hidden: bool,
    pub enable_collection_management: bool,
    pub enable_subtitle_management: bool,
    pub enable_lyric_management: bool,
    pub is_disabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_parental_rating: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_parental_sub_rating: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_tags: Option<Vec<String>>,
    pub enable_user_preference_access: bool,
    /// Parental-control schedules; Tachyon does not interpret them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_schedules: Option<Vec<serde_json::Value>>,
    /// Item types to hide when they have no rating (`Movie`, `Series`, ...).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block_unrated_items: Option<Vec<String>>,
    pub enable_remote_control_of_other_users: bool,
    pub enable_shared_device_control: bool,
    pub enable_remote_access: bool,
    pub enable_live_tv_management: bool,
    pub enable_live_tv_access: bool,
    pub enable_media_playback: bool,
    pub enable_audio_playback_transcoding: bool,
    pub enable_video_playback_transcoding: bool,
    pub enable_playback_remuxing: bool,
    pub force_remote_source_transcoding: bool,
    pub enable_content_deletion: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enable_content_deletion_from_folders: Option<Vec<String>>,
    pub enable_content_downloading: bool,
    pub enable_sync_transcoding: bool,
    pub enable_media_conversion: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled_devices: Option<Vec<String>>,
    pub enable_all_devices: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled_channels: Option<Vec<String>>,
    pub enable_all_channels: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled_folders: Option<Vec<String>>,
    pub enable_all_folders: bool,
    pub invalid_login_attempt_count: i32,
    pub login_attempts_before_lockout: i32,
    pub max_active_sessions: i32,
    pub enable_public_sharing: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_media_folders: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_channels: Option<Vec<String>>,
    pub remote_client_bitrate_limit: i32,
    pub authentication_provider_id: String,
    pub password_reset_provider_id: String,
    pub sync_play_access: SyncPlayUserAccessType,
}

pub const DEFAULT_AUTH_PROVIDER: &str =
    "Jellyfin.Server.Implementations.Users.DefaultAuthenticationProvider";
pub const DEFAULT_PASSWORD_RESET_PROVIDER: &str =
    "Jellyfin.Server.Implementations.Users.DefaultPasswordResetProvider";

impl Default for UserPolicy {
    fn default() -> Self {
        Self {
            is_administrator: false,
            is_hidden: true,
            enable_collection_management: false,
            enable_subtitle_management: false,
            enable_lyric_management: false,
            is_disabled: false,
            max_parental_rating: None,
            max_parental_sub_rating: None,
            blocked_tags: None,
            allowed_tags: None,
            enable_user_preference_access: true,
            access_schedules: None,
            block_unrated_items: None,
            enable_remote_control_of_other_users: false,
            enable_shared_device_control: true,
            enable_remote_access: true,
            enable_live_tv_management: false,
            enable_live_tv_access: false,
            enable_media_playback: true,
            enable_audio_playback_transcoding: true,
            enable_video_playback_transcoding: true,
            enable_playback_remuxing: true,
            force_remote_source_transcoding: false,
            enable_content_deletion: false,
            enable_content_deletion_from_folders: None,
            enable_content_downloading: true,
            enable_sync_transcoding: true,
            enable_media_conversion: true,
            enabled_devices: None,
            enable_all_devices: true,
            enabled_channels: None,
            enable_all_channels: true,
            enabled_folders: None,
            enable_all_folders: true,
            invalid_login_attempt_count: 0,
            login_attempts_before_lockout: -1,
            max_active_sessions: 0,
            enable_public_sharing: false,
            blocked_media_folders: None,
            blocked_channels: None,
            remote_client_bitrate_limit: 0,
            authentication_provider_id: DEFAULT_AUTH_PROVIDER.into(),
            password_reset_provider_id: DEFAULT_PASSWORD_RESET_PROVIDER.into(),
            sync_play_access: SyncPlayUserAccessType::CreateAndJoinGroups,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct UserDto {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    pub id: Guid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary_image_tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_password: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_configured_password: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_configured_easy_password: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enable_auto_login: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_login_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_activity_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub configuration: Option<UserConfiguration>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub policy: Option<UserPolicy>,
}

/// Minimal `SessionInfoDto` inside `AuthenticationResult`. The first group of fields is
/// non-null in the Kotlin SDK model; the rest identify the session.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct SessionInfoDto {
    pub playable_media_types: Vec<String>,
    pub user_id: Guid,
    pub last_activity_date: String,
    pub last_playback_check_in: String,
    pub is_active: bool,
    pub supports_media_control: bool,
    pub supports_remote_control: bool,
    pub has_custom_device_name: bool,
    pub supported_commands: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub application_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
}

/// Response of both login flows. Clients store `AccessToken` and `User.Id`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct AuthenticationResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<UserDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_info: Option<SessionInfoDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_token: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
}
