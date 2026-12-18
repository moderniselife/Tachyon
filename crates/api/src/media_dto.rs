//! Wire types for music, photos and books (see `docs/api.md`, "Music, photos and books").

use serde::{Deserialize, Serialize};

use crate::dto::Art;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ArtistCard {
    pub id: String,
    pub name: String,
    pub album_count: i64,
    pub track_count: i64,
    pub art: Art,
    pub meta: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AlbumCard {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub artist_id: String,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub compilation: bool,
    pub track_count: i64,
    pub duration_ms: i64,
    pub art: Art,
    pub meta: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReplayGain {
    pub track_gain: Option<f32>,
    pub track_peak: Option<f32>,
    pub album_gain: Option<f32>,
    pub album_peak: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrackDto {
    pub id: String,
    pub title: String,
    /// The artist credited on the track (the album artist unless the tags say otherwise).
    pub artist: String,
    pub album_artist: String,
    pub artist_id: String,
    pub album: String,
    pub album_id: String,
    pub disc: i32,
    pub track: Option<i32>,
    pub duration_ms: Option<i64>,
    pub codec: Option<String>,
    pub bitrate_kbps: Option<i32>,
    pub sample_rate: Option<i32>,
    pub channels: Option<i32>,
    pub bit_depth: Option<i32>,
    pub year: Option<i32>,
    pub genre: Option<String>,
    /// Cover URL (the album's), `None` when there is none.
    pub art: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrackDetail {
    #[serde(flatten)]
    pub track: TrackDto,
    pub lyrics: Option<String>,
    pub replay_gain: Option<ReplayGain>,
    pub gapless: Option<Gapless>,
    pub mbid: Option<String>,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Gapless {
    /// Samples of silence the encoder added at the start.
    pub encoder_delay: Option<i32>,
    /// Samples of silence the encoder added at the end.
    pub encoder_padding: Option<i32>,
    pub sample_rate: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ArtistDetail {
    #[serde(flatten)]
    pub artist: ArtistCard,
    pub albums: Vec<AlbumCard>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AlbumDetail {
    #[serde(flatten)]
    pub album: AlbumCard,
    pub discs: i32,
    pub tracks: Vec<TrackDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MusicSearch {
    pub artists: Vec<ArtistCard>,
    pub albums: Vec<AlbumCard>,
    pub tracks: Vec<TrackDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    #[serde(flatten)]
    pub track: TrackDto,
    /// Where to stream it (add the token like any media URL). Range-capable when `method` is `direct`.
    pub url: String,
    pub mime: String,
    /// `direct` or `transcode` (the client lacks the codec; `url` then carries `codec`).
    pub method: String,
    /// The next item plays straight on from this one (same album, next track): no gap should be audible.
    pub continues_to_next: bool,
    pub replay_gain: Option<ReplayGain>,
    /// Only for `direct` items: transcoding adds its own delay.
    pub gapless: Option<Gapless>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Queue {
    pub items: Vec<QueueItem>,
    /// Where to start (the requested `startTrackId`, else 0).
    pub index: usize,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct QueueRequest {
    pub album_id: Option<String>,
    pub playlist_id: Option<String>,
    pub artist_id: Option<String>,
    pub track_ids: Option<Vec<String>>,
    pub library_id: Option<String>,
    #[serde(default)]
    pub shuffle: bool,
    pub start_track_id: Option<String>,
    pub limit: Option<usize>,
    pub profile: Option<AudioProfile>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AudioProfile {
    /// What the client plays directly: "mp3" "aac" "flac" "opus" "vorbis" "wav" "alac" ...
    #[serde(default)]
    pub audio_codecs: Vec<String>,
    /// Transcode target kbps for lossy output (default 160).
    pub max_bitrate_kbps: Option<u32>,
}

// ---- photos ---------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PhotoCard {
    pub id: String,
    pub taken_at: String,
    /// `false` when the date is the file's modification time (no EXIF date).
    pub taken_exif: bool,
    /// Size as displayed (EXIF rotation applied); `None` when unknown.
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub folder: String,
    pub name: String,
    pub thumb: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Gps {
    pub latitude: f64,
    pub longitude: f64,
    pub altitude: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PhotoDetail {
    #[serde(flatten)]
    pub photo: PhotoCard,
    pub path: String,
    pub size_bytes: i64,
    pub camera_make: Option<String>,
    pub camera_model: Option<String>,
    pub lens: Option<String>,
    pub iso: Option<i32>,
    pub f_number: Option<f32>,
    pub exposure: Option<String>,
    pub focal_length: Option<f32>,
    pub gps: Option<Gps>,
    pub orientation: i16,
    pub exif: serde_json::Value,
    /// The original file (Range-capable; browsers rotate JPEGs by EXIF themselves).
    pub original: String,
    /// A screen-sized upright JPEG.
    pub large: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PhotoBucket {
    /// `2024-05` (months) or `2024-05-17` (days).
    pub key: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PhotoFolder {
    pub path: String,
    pub name: String,
    pub count: i64,
    pub latest: String,
    pub cover_id: String,
    pub cover: String,
}

// ---- books ----------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BookCard {
    pub id: String,
    /// `ebook`, `comic` or `audiobook`.
    pub kind: String,
    pub title: String,
    pub author: Option<String>,
    pub series: Option<String>,
    pub series_index: Option<f32>,
    pub format: String,
    pub year: Option<i32>,
    pub pages: Option<i32>,
    pub duration_ms: Option<i64>,
    pub art: Art,
    pub meta: String,
    /// 0..1 read or listened by the current profile; `None` when not started.
    pub progress: Option<f32>,
    pub finished: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChapterDto {
    pub index: i32,
    pub title: String,
    pub start_ms: i64,
    pub end_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PartDto {
    pub index: i32,
    pub title: Option<String>,
    pub duration_ms: Option<i64>,
    /// Where this file starts on the audiobook's timeline.
    pub start_ms: i64,
    pub url: String,
    pub mime: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BookProgress {
    pub position: String,
    pub percent: f32,
    pub finished: bool,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BookDetail {
    #[serde(flatten)]
    pub book: BookCard,
    pub description: Option<String>,
    /// The description with its formatting (bold, lists, links) as safe blocks; only when it has
    /// any. Apps without support show `description`, the plain rendering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description_rich: Option<Vec<tachyon_media::richtext::Block>>,
    pub publisher: Option<String>,
    pub language: Option<String>,
    pub isbn: Option<String>,
    /// The book's file for ebooks, comic archives, PDFs and single-file audiobooks (Range-capable).
    pub file_url: Option<String>,
    pub mime: String,
    /// Comics: `/api/v1/books/{id}/pages/{n}` for n in 0..pages.
    pub pages_url: Option<String>,
    pub chapters: Vec<ChapterDto>,
    /// Audiobooks: the audio files in order.
    pub parts: Vec<PartDto>,
    /// The current profile's saved position (the card's `progress` is just the 0..1 fraction).
    pub resume: Option<BookProgress>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SeriesCard {
    pub name: String,
    pub count: i64,
    pub author: Option<String>,
    pub art: Art,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressPut {
    #[serde(default)]
    pub position: String,
    pub percent: f32,
    #[serde(default)]
    pub finished: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MusicPlaylistCard {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub track_count: i64,
    pub duration_ms: i64,
    /// Up to four album covers for a mosaic.
    pub covers: Vec<String>,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MusicPlaylistItem {
    /// The playlist entry (a track can be in a playlist twice).
    pub item_id: String,
    #[serde(flatten)]
    pub track: TrackDto,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MusicPlaylistDetail {
    #[serde(flatten)]
    pub card: MusicPlaylistCard,
    pub items: Vec<MusicPlaylistItem>,
    /// Set when the playlist was imported from another service: its import, and how many songs
    /// are still to arrive (they join the playlist by themselves).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub import_id: Option<String>,
    pub waiting: i64,
}
