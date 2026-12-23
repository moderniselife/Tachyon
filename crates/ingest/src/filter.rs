//! Which files and folders are worth ingesting.

/// Video container extensions (lower case).
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "ts", "m2ts", "mts", "webm", "mov", "wmv", "flv", "mpg", "mpeg",
    "ogv", "vob", "divx",
];

fn extension(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    if stem.is_empty() {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

pub fn is_video_name(name: &str) -> bool {
    extension(name).is_some_and(|e| VIDEO_EXTENSIONS.contains(&e.as_str()))
}

/// Dot files and the junk folders NAS boxes and operating systems leave around.
pub fn is_hidden_name(name: &str) -> bool {
    name.starts_with('.')
        || name.starts_with('@')
        || name.starts_with('#')
        || name == "$RECYCLE.BIN"
}

/// "Sample" and "Samples" folders.
pub fn is_sample_dir(name: &str) -> bool {
    matches!(name.to_ascii_lowercase().as_str(), "sample" | "samples")
}

/// `sample.mkv`, `Movie-sample.mkv`, `Movie.SAMPLE.mkv`: "sample" as a whole word in the name.
pub fn is_sample_file(name: &str) -> bool {
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    stem.split(|c: char| !c.is_alphanumeric())
        .any(|t| t.eq_ignore_ascii_case("sample"))
}

/// A directory the walkers do not descend into.
pub fn skip_dir(name: &str) -> bool {
    is_hidden_name(name) || is_sample_dir(name)
}

/// A file the walkers do not report: not video, hidden, or a sample.
pub fn skip_file(name: &str) -> bool {
    is_hidden_name(name) || !is_video_name(name) || is_sample_file(name)
}

/// Whether a whole relative path (`/` separated) should be ignored.
pub fn skip_path(path: &str) -> bool {
    let mut segs = path.split('/').filter(|s| !s.is_empty()).peekable();
    while let Some(seg) = segs.next() {
        if segs.peek().is_some() {
            if skip_dir(seg) {
                return true;
            }
        } else {
            return skip_file(seg);
        }
    }
    true
}

/// Normalise a path to the form events use: `/` separators, no leading or trailing slash.
pub fn clean_path(p: &str) -> String {
    p.replace('\\', "/")
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect::<Vec<_>>()
        .join("/")
}

static COURSE_FILES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the walkers also report what goes with a course (PDFs, zips, code, subtitles). The
/// ingester turns it on while a courses library exists: those files are of no use anywhere else,
/// and every source has plenty of them.
pub fn set_course_files(on: bool) {
    COURSE_FILES.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn course_files() -> bool {
    COURSE_FILES.load(std::sync::atomic::Ordering::Relaxed)
}

/// A file the walkers report when libraries of any kind may exist: video, audio, photos or books
/// (and, while a courses library exists, the files that go with a course).
/// The ingester then keeps only what the file's library takes (see `rules::LibraryRules`).
pub fn skip_file_any(name: &str) -> bool {
    is_hidden_name(name)
        || !(is_video_name(name)
            || tachyon_media::kinds::is_any_media(name)
            || (course_files() && crate::courses::is_resource_name(name)))
        || is_sample_file(name) && is_video_name(name)
}

/// [`skip_path`] for any kind of media: video, audio, photos or books (see [`skip_file_any`]).
pub fn skip_path_any(path: &str) -> bool {
    let mut segs = path.split('/').filter(|s| !s.is_empty()).peekable();
    while let Some(seg) = segs.next() {
        if segs.peek().is_some() {
            if skip_dir(seg) {
                return true;
            }
        } else {
            return skip_file_any(seg);
        }
    }
    true
}

/// Whether a path is hidden (a dot or junk folder somewhere in it, or a hidden file name).
pub fn is_hidden_path(path: &str) -> bool {
    path.split('/')
        .filter(|s| !s.is_empty())
        .any(is_hidden_name)
}
