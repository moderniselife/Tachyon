//! Enums. Jellyfin serializes them as strings. Variants that clients may send and
//! that Tachyon does not care about fall into `Unknown` via `#[serde(other)]`
//! so a newer client never breaks deserialization.

use serde::{Deserialize, Serialize};

macro_rules! string_enum {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $var:ident),+ $(,)? } default $def:ident) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name {
            $( $(#[$vm])* $var, )+
        }
        impl Default for $name {
            fn default() -> Self {
                $name::$def
            }
        }
    };
}

/// `BaseItemDto.Type`. Only the kinds Tachyon is likely to return are special-cased by
/// name; anything else becomes `Unknown` on input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum BaseItemKind {
    AggregateFolder,
    Audio,
    AudioBook,
    BasePluginFolder,
    Book,
    BoxSet,
    Channel,
    ChannelFolderItem,
    CollectionFolder,
    Episode,
    Folder,
    Genre,
    ManualPlaylistsFolder,
    Movie,
    LiveTvChannel,
    LiveTvProgram,
    MusicAlbum,
    MusicArtist,
    MusicGenre,
    MusicVideo,
    Person,
    Photo,
    PhotoAlbum,
    Playlist,
    PlaylistsFolder,
    Program,
    Recording,
    Season,
    Series,
    Studio,
    Trailer,
    TvChannel,
    TvProgram,
    UserRootFolder,
    UserView,
    Video,
    Year,
    #[default]
    #[serde(other)]
    Unknown,
}

/// `CollectionType` on library views. Lower-case on the wire (`movies`, `tvshows`).
/// Note: servers older than 10.9 sent this as a free-form string, and `BaseItemDto`
/// keeps it as `Option<CollectionType>`; unknown values map to `Unknown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum CollectionType {
    Movies,
    Tvshows,
    Music,
    Musicvideos,
    Trailers,
    Homevideos,
    Boxsets,
    Books,
    Photos,
    Livetv,
    Playlists,
    Folders,
    #[default]
    #[serde(other)]
    Unknown,
}

string_enum!(PlayMethod { Transcode, DirectStream, DirectPlay } default DirectPlay);
string_enum!(MediaProtocol { File, Http, Rtmp, Rtsp, Udp, Rtp, Ftp } default File);
string_enum!(MediaSourceType { Default, Grouping, Placeholder } default Default);
string_enum!(MediaStreamType { Audio, Video, Subtitle, EmbeddedImage, Data, Lyric } default Video);
string_enum!(VideoType { VideoFile, Iso, Dvd, BluRay } default VideoFile);
string_enum!(IsoType { Dvd, BluRay } default Dvd);
string_enum!(LocationType { FileSystem, Remote, Virtual, Offline } default FileSystem);
string_enum!(RepeatMode { RepeatNone, RepeatAll, RepeatOne } default RepeatNone);
string_enum!(PlaybackOrder { Default, Shuffle } default Default);
string_enum!(PlaybackErrorCode { NotAllowed, NoCompatibleStream, RateLimitExceeded } default NotAllowed);
string_enum!(SubtitleDeliveryMethod { Encode, Embed, External, Hls, Drop } default Drop);
string_enum!(DlnaProfileType { Audio, Video, Photo, Subtitle, Lyric } default Video);
string_enum!(CodecType { Video, VideoAudio, Audio } default Video);
string_enum!(EncodingContext { Streaming, Static } default Streaming);
string_enum!(TranscodeSeekInfo { Auto, Bytes } default Auto);
string_enum!(TransportStreamTimestamp { None, Zero, Valid } default None);
string_enum!(AudioSpatialFormat { None, DolbyAtmos, DTSX } default None);
string_enum!(SyncPlayUserAccessType { CreateAndJoinGroups, JoinGroups, None } default CreateAndJoinGroups);
string_enum!(SubtitlePlaybackMode { Default, Always, OnlyForced, None, Smart } default Default);
string_enum!(VideoRange { Unknown, SDR, HDR } default Unknown);

/// `MediaStreamProtocol`: lower-case `http` / `hls`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum MediaStreamProtocol {
    #[default]
    Http,
    Hls,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum VideoRangeType {
    #[default]
    Unknown,
    SDR,
    HDR10,
    HLG,
    DOVI,
    DOVIWithHDR10,
    DOVIWithHLG,
    DOVIWithSDR,
    DOVIWithEL,
    DOVIWithHDR10Plus,
    DOVIWithELHDR10Plus,
    DOVIInvalid,
    HDR10Plus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ProfileConditionType {
    #[default]
    Equals,
    NotEquals,
    LessThanEqual,
    GreaterThanEqual,
    EqualsAny,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ProfileConditionValue {
    AudioChannels,
    AudioBitrate,
    AudioProfile,
    Width,
    Height,
    Has64BitOffsets,
    PacketLength,
    VideoBitDepth,
    VideoBitrate,
    VideoFramerate,
    VideoLevel,
    VideoProfile,
    VideoTimestamp,
    IsAnamorphic,
    RefFrames,
    NumAudioStreams,
    NumVideoStreams,
    IsSecondaryAudio,
    VideoCodecTag,
    IsAvc,
    IsInterlaced,
    AudioSampleRate,
    AudioBitDepth,
    VideoRangeType,
    NumStreams,
    VideoRotation,
    #[default]
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_names() {
        assert_eq!(
            serde_json::to_string(&MediaStreamProtocol::Hls).unwrap(),
            "\"hls\""
        );
        assert_eq!(
            serde_json::to_string(&CollectionType::Tvshows).unwrap(),
            "\"tvshows\""
        );
        assert_eq!(
            serde_json::to_string(&VideoRangeType::DOVIWithHDR10).unwrap(),
            "\"DOVIWithHDR10\""
        );
        assert_eq!(
            serde_json::to_string(&PlayMethod::DirectPlay).unwrap(),
            "\"DirectPlay\""
        );
        assert_eq!(
            serde_json::from_str::<BaseItemKind>("\"SomethingNew\"").unwrap(),
            BaseItemKind::Unknown
        );
        assert_eq!(
            serde_json::from_str::<CollectionType>("\"mixed\"").unwrap(),
            CollectionType::Unknown
        );
    }
}
