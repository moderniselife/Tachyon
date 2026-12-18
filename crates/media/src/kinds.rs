//! Which files belong in which kind of library.

use serde::{Deserialize, Serialize};

/// What a file is, as far as tagging goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Audio,
    Photo,
    Ebook,
    Comic,
    Audiobook,
}

impl MediaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Audio => "audio",
            Self::Photo => "photo",
            Self::Ebook => "ebook",
            Self::Comic => "comic",
            Self::Audiobook => "audiobook",
        }
    }
}

pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "m4a", "aac", "ogg", "oga", "opus", "wav", "aif", "aiff", "ape", "wv", "mpc",
    "wma", "alac", "mka",
];
pub const PHOTO_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "bmp", "tif", "tiff", "heic", "heif", "avif",
];
/// Single-file audiobooks; other audio files in a books library are parts of a folder audiobook.
pub const AUDIOBOOK_EXTENSIONS: &[&str] = &["m4b"];

pub fn extension(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    if stem.is_empty() {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

/// The media kind of a file name within a library of `library_kind` (`music`, `photos`, `books`),
/// or `None` when the library does not take it.
pub fn kind_for(library_kind: &str, name: &str) -> Option<MediaKind> {
    let ext = extension(name)?;
    let ext = ext.as_str();
    match library_kind {
        "music" => AUDIO_EXTENSIONS.contains(&ext).then_some(MediaKind::Audio),
        "photos" => PHOTO_EXTENSIONS.contains(&ext).then_some(MediaKind::Photo),
        "books" => match ext {
            "epub" | "pdf" => Some(MediaKind::Ebook),
            "cbz" | "cbr" => Some(MediaKind::Comic),
            e if AUDIOBOOK_EXTENSIONS.contains(&e) => Some(MediaKind::Audiobook),
            e if AUDIO_EXTENSIONS.contains(&e) && e != "wma" => Some(MediaKind::Audiobook),
            _ => None,
        },
        _ => None,
    }
}

/// Whether an audio file found in a music library is really an audiobook: its genre tag says so
/// ("Audiobook", "Audio Book", "Spoken Word", "Speech") or it sits in a folder called
/// "Audiobooks". The migration that re-files old albums (`1600_audiobooks_filed_as_music.sql`)
/// uses the same rule in SQL; change both together.
pub fn looks_like_audiobook(genre: Option<&str>, path: &str) -> bool {
    if let Some(g) = genre {
        let g = g.trim().to_lowercase();
        if g.contains("audiobook")
            || g.contains("audio book")
            || g.contains("spoken word")
            || g == "speech"
        {
            return true;
        }
    }
    let mut dirs: Vec<&str> = path.split('/').collect();
    dirs.pop();
    dirs.iter()
        .any(|d| d.eq_ignore_ascii_case("audiobooks") || d.eq_ignore_ascii_case("audiobook"))
}

/// Whether a file name is of any media kind (the walkers' filter when libraries are not video).
pub fn is_any_media(name: &str) -> bool {
    ["music", "photos", "books"]
        .iter()
        .any(|k| kind_for(k, name).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audiobooks_in_a_music_library() {
        assert!(looks_like_audiobook(Some("Audiobook"), "music/a/b.mp3"));
        assert!(looks_like_audiobook(Some(" Audio Book "), "x.mp3"));
        assert!(looks_like_audiobook(Some("Spoken Word"), "x.mp3"));
        assert!(looks_like_audiobook(
            None,
            "Audiobooks/James Clear/Atomic Habits/01.mp3"
        ));
        assert!(!looks_like_audiobook(
            Some("Rock"),
            "music/Artist/Album/01.mp3"
        ));
        assert!(!looks_like_audiobook(None, "music/Artist/Audiobooks.mp3"));
    }

    #[test]
    fn kinds_by_library() {
        assert_eq!(
            kind_for("music", "a/b/01 Song.FLAC"),
            Some(MediaKind::Audio)
        );
        assert_eq!(kind_for("music", "cover.jpg"), None);
        assert_eq!(kind_for("photos", "IMG_1.JPG"), Some(MediaKind::Photo));
        assert_eq!(kind_for("books", "x.epub"), Some(MediaKind::Ebook));
        assert_eq!(kind_for("books", "x.cbz"), Some(MediaKind::Comic));
        assert_eq!(kind_for("books", "x.m4b"), Some(MediaKind::Audiobook));
        assert_eq!(kind_for("books", "ch01.mp3"), Some(MediaKind::Audiobook));
        assert_eq!(kind_for("movies", "a.mkv"), None);
        assert_eq!(kind_for("music", ".hidden"), None);
    }
}
