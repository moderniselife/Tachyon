use std::str::FromStr;

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::postgres::{PgArgumentBuffer, PgTypeInfo, PgValueRef};
use sqlx::{Decode, Encode, FromRow, Postgres, Type};

macro_rules! id_type {
    ($($(#[$m:meta])* $name:ident),*) => {$(
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, sqlx::Type)]
        #[sqlx(transparent)]
        pub struct $name(pub i64);
    )*};
}

id_type!(
    /// Id of a source.
    SourceId,
    /// Globally unique id of a file (unique across all partitions).
    FileId,
    /// Id of a title.
    TitleId,
    /// Id of a library.
    LibraryId,
    /// Id of a user.
    UserId,
    /// Id of a profile.
    ProfileId,
    /// Id of a file event.
    EventId
);

/// A closed set of values stored as TEXT (guarded by a CHECK constraint in SQL).
macro_rules! text_enum {
    ($(#[$m:meta])* $name:ident { $($v:ident => $s:literal),* $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($v),* }

        impl $name {
            pub fn as_str(&self) -> &'static str {
                match self { $(Self::$v => $s),* }
            }
        }
        impl FromStr for $name {
            type Err = String;
            fn from_str(s: &str) -> Result<Self, String> {
                match s { $($s => Ok(Self::$v),)* other => Err(format!("invalid {}: {other}", stringify!($name))) }
            }
        }
        impl Type<Postgres> for $name {
            fn type_info() -> PgTypeInfo { <String as Type<Postgres>>::type_info() }
            fn compatible(ty: &PgTypeInfo) -> bool { <String as Type<Postgres>>::compatible(ty) }
        }
        impl<'q> Encode<'q, Postgres> for $name {
            fn encode_by_ref(&self, buf: &mut PgArgumentBuffer)
                -> Result<sqlx::encode::IsNull, sqlx::error::BoxDynError> {
                <&str as Encode<Postgres>>::encode_by_ref(&self.as_str(), buf)
            }
        }
        impl<'r> Decode<'r, Postgres> for $name {
            fn decode(v: PgValueRef<'r>) -> Result<Self, sqlx::error::BoxDynError> {
                let s = <&str as Decode<Postgres>>::decode(v)?;
                Ok(s.parse::<Self>()?)
            }
        }
    };
}

text_enum!(
    /// How a source is reached.
    SourceKind { Http => "http", Local => "local", PlexRemote => "plex_remote" });
text_enum!(
    /// Source health as last observed.
    SourceHealth { Unknown => "unknown", Healthy => "healthy", Degraded => "degraded", Down => "down" });
text_enum!(
    /// Kind of library.
    LibraryKind {
        Movies => "movies", Shows => "shows", Anime => "anime", Mixed => "mixed",
        Music => "music", Photos => "photos", Books => "books", Courses => "courses" });
text_enum!(
    /// Kind of title.
    TitleKind { Movie => "movie", Show => "show", Season => "season", Episode => "episode" });
text_enum!(
    /// State of a file on its source.
    FileState { Available => "available", Missing => "missing", Dead => "dead" });
text_enum!(
    /// Kind of track.
    StreamKind { Video => "video", Audio => "audio", Subtitle => "subtitle" });
text_enum!(
    /// Kind of cached index entry.
    IndexKind { OpenIndex => "open_index", StartChunk => "start_chunk" });
text_enum!(
    /// Kind of ingest event.
    EventKind { Added => "added", Changed => "changed", Removed => "removed" });

/// Input for creating or updating a title. Fields left `None` do not overwrite known values.
#[derive(Debug, Clone, Default)]
pub struct NewTitle {
    pub name: String,
    /// Defaults to `name` lowercased without a leading "the", "a" or "an".
    pub sort_name: Option<String>,
    pub year: Option<i32>,
    pub tmdb_id: Option<i64>,
    pub tvdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub absolute_number: Option<i32>,
    pub air_date: Option<NaiveDate>,
    pub overview: Option<String>,
    /// Merged into the stored metadata (top-level keys overwrite).
    pub metadata: Option<Value>,
    /// Library for a movie or show; seasons and episodes inherit their parent's.
    pub library_id: Option<LibraryId>,
    /// Normalised name used by ingest to match titles across spellings; defaults to
    /// `lower(name)` for a movie or show.
    pub match_key: Option<String>,
}

impl NewTitle {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Default::default()
        }
    }
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Title {
    pub id: TitleId,
    pub kind: TitleKind,
    pub parent_id: Option<TitleId>,
    pub library_id: Option<LibraryId>,
    pub tmdb_id: Option<i64>,
    pub tvdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub name: String,
    pub sort_name: String,
    pub year: Option<i32>,
    pub season_number: Option<i32>,
    pub episode_number: Option<i32>,
    pub absolute_number: Option<i32>,
    pub air_date: Option<NaiveDate>,
    pub overview: Option<String>,
    pub metadata: Value,
    pub added_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct SearchHit {
    #[sqlx(flatten)]
    pub title: Title,
    pub score: f32,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Source {
    pub id: SourceId,
    pub name: String,
    pub kind: SourceKind,
    pub config: Value,
    pub health: SourceHealth,
    pub latency_p50_ms: Option<i32>,
    pub latency_p95_ms: Option<i32>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct CatalogFile {
    pub id: FileId,
    pub source_id: SourceId,
    pub title_id: Option<TitleId>,
    pub path: String,
    pub size: i64,
    pub etag: Option<String>,
    pub mtime: Option<DateTime<Utc>>,
    pub release: Value,
    pub state: FileState,
    pub probed_at: Option<DateTime<Utc>>,
    pub duration_ms: Option<i64>,
    pub container: Option<String>,
    pub added_at: DateTime<Utc>,
}

/// A file waiting for a probe.
#[derive(Debug, Clone, FromRow, Serialize)]
pub struct FileToProbe {
    pub id: FileId,
    pub source_id: SourceId,
    pub path: String,
    pub size: i64,
    pub etag: Option<String>,
}

/// One track of a file, as found by a probe.
#[derive(Debug, Clone, FromRow, Serialize, Deserialize)]
pub struct StreamInfo {
    pub idx: i32,
    pub kind: StreamKind,
    pub codec: Option<String>,
    pub language: Option<String>,
    pub channels: Option<i32>,
    pub bitrate: Option<i64>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub hdr: Option<String>,
    pub is_default: bool,
    /// ffprobe's pixel format (video only): colour depth and sampling.
    pub pix_fmt: Option<String>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct IndexEntry {
    pub file_id: FileId,
    pub kind: IndexKind,
    pub bytes: i64,
    pub location: String,
    pub last_used: DateTime<Utc>,
    pub created: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct WatchState {
    pub profile_id: ProfileId,
    pub title_id: TitleId,
    pub position_ms: i64,
    pub played: bool,
    pub play_count: i32,
    pub last_played: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct FileEvent {
    pub id: EventId,
    pub source_id: SourceId,
    pub path: String,
    pub event: EventKind,
    pub payload: Value,
    pub received_at: DateTime<Utc>,
    pub claimed_at: Option<DateTime<Utc>>,
    pub processed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, FromRow, Serialize)]
pub struct Library {
    pub id: LibraryId,
    pub name: String,
    pub kind: LibraryKind,
    pub rules: Value,
    pub created_at: DateTime<Utc>,
}

/// A file as seen on its source, for [`Catalog::upsert_files_batch`]. `None` for `etag` or
/// `mtime` means "not known": it is neither compared nor written over a stored value.
#[derive(Debug, Clone)]
pub struct FileUpsert {
    pub path: String,
    /// `None` when unknown: keeps the stored size (0 for a new row).
    pub size: Option<i64>,
    pub etag: Option<String>,
    pub mtime: Option<DateTime<Utc>>,
    pub release: Value,
    pub title_id: Option<TitleId>,
}

/// What [`Catalog::upsert_files_batch`] did with one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileChange {
    /// Nothing differed; nothing was written.
    Unchanged,
    /// New row.
    Added,
    /// Size, etag or mtime changed (or the file came back): probe invalidated, cached index dropped.
    Changed,
    /// Only the release or title link changed; the probe stays valid.
    Relinked,
}

#[derive(Debug, Clone)]
pub struct FileUpsertResult {
    pub path: String,
    pub id: FileId,
    pub change: FileChange,
}

/// Key of a movie or show for [`Catalog::resolve_top_level_batch`].
#[derive(Debug, Clone)]
pub struct TopLevelKey {
    /// Display name used when the title is created.
    pub name: String,
    /// Normalised name used for matching.
    pub match_key: String,
    pub year: Option<i32>,
    pub library_id: Option<LibraryId>,
}

/// A season to create or find, for [`Catalog::upsert_seasons_batch`].
#[derive(Debug, Clone, Copy)]
pub struct SeasonKey {
    pub show: TitleId,
    pub number: i32,
}

/// An episode to create or find, for [`Catalog::upsert_episodes_batch`].
#[derive(Debug, Clone)]
pub struct EpisodeKey {
    pub season: TitleId,
    pub number: i32,
    pub absolute_number: Option<i32>,
    /// Episode title when known; defaults to "Episode N".
    pub name: Option<String>,
    pub air_date: Option<NaiveDate>,
}
