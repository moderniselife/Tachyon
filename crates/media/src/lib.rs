//! Tags and metadata for the media types beyond video: music (lofty), photos (EXIF), books
//! (EPUB OPF, CBZ page lists, ComicInfo, M4B chapters).
//!
//! Every reader works on `Read + Seek`. [`RangeReader`] makes a [`tachyon_source::Source`] one,
//! fetching only the byte ranges a parser actually asks for (an ID3 tag at the start, FLAC
//! metadata blocks, the MP4 `moov`, a zip's central directory), so tagging a remote library
//! never downloads the media itself.

pub mod audio;
pub mod comic;
pub mod dims;
pub mod epub;
pub mod exif_meta;
pub mod kinds;
pub mod lookup;
pub mod mp4chapters;
pub mod names;
pub mod reader;
pub mod richtext;
pub mod text;

pub use audio::{read_audio, AudioMeta, Cover};

pub use comic::{read_comic, ComicMeta};
pub use epub::{read_epub, EpubMeta};
pub use exif_meta::{read_photo, PhotoMeta};
pub use kinds::{kind_for, MediaKind};
pub use reader::{RangeReader, ReadBudget};

pub type Result<T> = std::result::Result<T, MediaError>;

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("unreadable: {0}")]
    Unreadable(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}
