//! Understands a media file from its path and release name alone.
//!
//! Tachyon indexes huge libraries of files on remote sources before any
//! probing happens, so everything it can know up front comes from the
//! relative path: folder names, the file name and the tags inside them.
//! [`parse`] turns such a path into a [`Release`]; [`normalize_title`]
//! produces the canonical form used to match titles across sources.

mod model;
mod normalize;
mod parse;
mod patterns;
mod tidy;

pub use model::{Audio, AudioCodec, Hdr, Kind, Release, Source, VideoCodec};
pub use normalize::normalize_title;
pub use parse::{parse, strip_site_prefix};
pub use tidy::{has_sequential_siblings, strip_list_index, tidy, tidy_title, Tidied};
