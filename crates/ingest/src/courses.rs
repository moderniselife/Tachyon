//! Reading a courses library's folders: which folders are courses, how a course divides into
//! sections and lessons, what the files are called once tidied, and which downloads (PDFs,
//! zips, code, subtitles) go with which lesson. Pure: no database, no source.
//!
//! The shapes it understands (all seen in real course downloads):
//!
//! ```text
//! Udemy - Python Bootcamp [FreeCourseSite.com]/Section 01 - Introduction/001 Welcome.mp4
//! 100 Days of Code/Day 12 - Hangman/Lecture 3 - The loop.mp4
//! Learn.Rust.in.a.Day/01 - Intro/1. Install.mp4       (dots as spaces, numbered folders)
//! Some Course/Lecture 12 - Title.mp4                    (flat: one section)
//! Programming/Rust Course/...                           (a category folder around courses)
//! ```

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use crate::filter::is_video_name;

// ---- file kinds -----------------------------------------------------------------------------

/// Files that can go with a lesson. The walkers report them only while a courses library exists
/// (see `filter::set_course_files`); a file outside a courses library is dropped as before.
pub const RESOURCE_EXTENSIONS: &[&str] = &[
    // documents
    "pdf", "doc", "docx", "ppt", "pptx", "xls", "xlsx", "txt", "md", "rtf", "odt", "csv", "epub",
    // archives
    "zip", "rar", "7z", "tar", "gz", "tgz", // code
    "py", "js", "ts", "jsx", "tsx", "java", "c", "cpp", "h", "cs", "go", "rs", "rb", "php", "sh",
    "html", "css", "json", "xml", "yml", "yaml", "sql", "swift", "kt", "ipynb", "sln",
    // subtitles
    "srt", "vtt", "ass", "ssa", // pictures
    "png", "jpg", "jpeg", "gif", "webp",
];

const CODE: &[&str] = &[
    "py", "js", "ts", "jsx", "tsx", "java", "c", "cpp", "h", "cs", "go", "rs", "rb", "php", "sh",
    "html", "css", "json", "xml", "yml", "yaml", "sql", "swift", "kt", "ipynb", "sln",
];

pub fn extension(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    if stem.is_empty() {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

/// Download pages, torrent notes and the like that come with a release and are not course material.
pub fn is_junk_file(name: &str) -> bool {
    let l = name.to_lowercase();
    let stem = l.rsplit_once('.').map_or(l.as_str(), |(s, _)| s);
    l.starts_with('.')
        || l == "thumbs.db"
        || l == "desktop.ini"
        || matches!(
            extension(&l).as_deref(),
            Some("url" | "nfo" | "lnk" | "torrent" | "db" | "ini")
        )
        || stem.contains("downloaded from")
        || stem.contains("download more")
        || stem.contains("get free")
        || stem.contains("visit ")
        || stem.starts_with("readme")
        || stem == "how to download"
        || stem == "tutorial downloaded from"
        || (stem.contains("freecourse") || stem.contains("tutsnode") || stem.contains("courseclub"))
            && extension(&l).as_deref() != Some("mp4")
}

/// A file a courses library reads: a lesson's video or one of the downloads.
pub fn is_course_file(name: &str) -> bool {
    (is_video_name(name)
        && !crate::filter::is_sample_file(name)
        && !crate::filter::is_hidden_name(name))
        || is_resource_name(name)
}

/// A file a courses library keeps next to its videos.
pub fn is_resource_name(name: &str) -> bool {
    !is_junk_file(name)
        && extension(name).is_some_and(|e| RESOURCE_EXTENSIONS.contains(&e.as_str()))
}

/// `pdf`, `archive`, `code`, `document`, `image`, `subtitle` or `other`.
pub fn resource_kind(name: &str) -> &'static str {
    match extension(name).as_deref() {
        Some("pdf") => "pdf",
        Some("zip" | "rar" | "7z" | "tar" | "gz" | "tgz") => "archive",
        Some("srt" | "vtt" | "ass" | "ssa" | "sub") => "subtitle",
        Some("png" | "jpg" | "jpeg" | "gif" | "webp") => "image",
        Some(e) if CODE.contains(&e) => "code",
        Some(
            "doc" | "docx" | "ppt" | "pptx" | "xls" | "xlsx" | "txt" | "md" | "rtf" | "odt" | "csv"
            | "epub",
        ) => "document",
        _ => "other",
    }
}

// ---- natural order --------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Num(u64),
    Text(String),
}

fn natural_key(s: &str) -> Vec<Part> {
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            let mut n: u64 = 0;
            while let Some(&d) = chars.peek() {
                if let Some(v) = d.to_digit(10).filter(|_| d.is_ascii_digit()) {
                    n = n.saturating_mul(10).saturating_add(u64::from(v));
                    chars.next();
                } else {
                    break;
                }
            }
            out.push(Part::Num(n));
        } else {
            let mut t = String::new();
            while let Some(&d) = chars.peek() {
                if d.is_ascii_digit() {
                    break;
                }
                t.extend(d.to_lowercase());
                chars.next();
            }
            out.push(Part::Text(t));
        }
    }
    out
}

/// "Lesson 2" before "Lesson 10", whatever the case.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    natural_key(a).cmp(&natural_key(b)).then_with(|| a.cmp(b))
}

fn natural_path_cmp(a: &[&str], b: &[&str]) -> Ordering {
    for (x, y) in a.iter().zip(b.iter()) {
        let o = natural_cmp(x, y);
        if o != Ordering::Equal {
            return o;
        }
    }
    a.len().cmp(&b.len())
}

// ---- tidy names -----------------------------------------------------------------------------

/// Words of sites that re-upload courses; a `[bracket]` containing one is dropped.
const SITE_WORDS: &[&str] = &[
    "freecoursesite",
    "freecourse",
    "courseclub",
    "tutsnode",
    "tutsgalaxy",
    "gigacourse",
    "downloadly",
    "softarchive",
    "freetutorials",
    "coursedrive",
    "ftuforum",
    "ftu",
    "tutorialsplanet",
    "paidcoursesforfree",
    "hidecourse",
    "coursecui",
    "learnwithtutorials",
    "udemycoursedownloader",
    "yts",
    "rarbg",
];

const QUALITY_WORDS: &[&str] = &[
    "1080p", "720p", "480p", "2160p", "4k", "hd", "fhd", "x264", "x265", "h264", "web-dl",
    "webrip", "mp4", "bluray", "aac",
];

const PROVIDERS: &[&str] = &[
    "udemy",
    "coursera",
    "pluralsight",
    "skillshare",
    "lynda.com",
    "lynda",
    "linkedin learning",
    "packtpub",
    "packt",
    "o'reilly",
    "oreilly",
    "cbt nuggets",
    "frontend masters",
    "egghead",
    "treehouse",
    "domestika",
    "masterclass",
    "infosec",
    "datacamp",
    "codewithmosh",
    "zerotomastery",
    "educative",
];

fn looks_like_domain(s: &str) -> bool {
    let s = s.trim().trim_start_matches("www.");
    if s.contains(char::is_whitespace) {
        return false;
    }
    match s.rsplit_once('.') {
        Some((host, tld)) => {
            !host.is_empty()
                && (2..=6).contains(&tld.len())
                && tld.chars().all(|c| c.is_ascii_alphabetic())
                && host
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
                && matches!(
                    tld.to_ascii_lowercase().as_str(),
                    "com"
                        | "net"
                        | "org"
                        | "me"
                        | "to"
                        | "io"
                        | "cc"
                        | "club"
                        | "ws"
                        | "biz"
                        | "info"
                        | "ir"
                        | "ru"
                        | "co"
                        | "tv"
                        | "xyz"
                        | "site"
                        | "online"
                        | "pw"
                        | "app"
                        | "ag"
                        | "is"
                        | "in"
                        | "pro"
                )
        }
        None => false,
    }
}

fn bracket_is_noise(inner: &str) -> bool {
    let l = inner.trim().to_lowercase();
    if l.is_empty() {
        return true;
    }
    let squashed: String = l.chars().filter(|c| c.is_alphanumeric()).collect();
    looks_like_domain(&l)
        || SITE_WORDS.iter().any(|w| squashed.contains(w))
        || l.split(|c: char| !c.is_alphanumeric() && c != '-')
            .filter(|w| !w.is_empty())
            .all(|w| QUALITY_WORDS.contains(&w))
}

/// Drops `[FreeCourseSite.com]`, `(1080p)` and the like, wherever they sit.
fn strip_noise_brackets(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let close = match chars[i] {
            '[' => Some(']'),
            '(' => Some(')'),
            '{' => Some('}'),
            _ => None,
        };
        if let Some(close) = close {
            if let Some(j) = chars[i + 1..].iter().position(|c| *c == close) {
                let inner: String = chars[i + 1..i + 1 + j].iter().collect();
                if bracket_is_noise(&inner) {
                    i += j + 2;
                    out.push(' ');
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn trim_separators(s: &str) -> &str {
    s.trim_matches(|c: char| {
        c.is_whitespace() || matches!(c, '-' | '–' | '—' | '_' | '.' | ':' | ',')
    })
}

/// A leading `www.site.com - ` or `site.com - `.
fn strip_leading_domain(s: &str) -> &str {
    let t = s.trim_start();
    if let Some(end) = t.find(char::is_whitespace).or_else(|| {
        // "www.site.com_-_Title" style: the domain runs to the first separator run
        t.find("_-_").or_else(|| t.find(" - "))
    }) {
        let (head, rest) = t.split_at(end);
        if looks_like_domain(head) {
            return trim_separators(rest);
        }
    }
    s
}

fn strip_leading_provider(s: &str) -> &str {
    let t = s.trim_start();
    let l = t.to_lowercase();
    for p in PROVIDERS {
        if let Some(rest) = l.strip_prefix(p) {
            // only with a separator after it: "Udemy - Python", not "Udemy Python Masters"
            let r = rest.trim_start_matches(' ');
            if r.starts_with(['-', '–', '—', ':', '_', '|']) {
                let cut = t.len() - rest.len() + (rest.len() - r.len());
                let after = trim_separators(&t[cut..]);
                if !after.is_empty() {
                    return after;
                }
            }
        }
    }
    s
}

/// A trailing ` - site.com` or ` - Downloadly.ir`.
fn strip_trailing_domain(s: &str) -> &str {
    for sep in [" - ", " – ", " _ ", " | "] {
        if let Some((head, tail)) = s.rsplit_once(sep) {
            if looks_like_domain(tail) && !head.trim().is_empty() {
                return head.trim_end();
            }
        }
    }
    s
}

/// "Learn.Rust.in.a.Day" and "learn_rust_fast" read as words: dots (not inside a number like
/// 3.10) and underscores become spaces when the name has no spaces at all.
fn dots_to_spaces(s: &str) -> String {
    if s.contains(char::is_whitespace) || !(s.contains('.') || s.contains('_')) {
        return s.to_owned();
    }
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    for (i, c) in chars.iter().enumerate() {
        match c {
            '_' => out.push(' '),
            '.' => {
                let between_digits = i > 0
                    && chars[i - 1].is_ascii_digit()
                    && chars.get(i + 1).is_some_and(char::is_ascii_digit);
                out.push(if between_digits { '.' } else { ' ' });
            }
            c => out.push(*c),
        }
    }
    out
}

fn without_extension(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((stem, ext))
            if !stem.is_empty()
                && ext.len() <= 5
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
                && (is_video_name(name)
                    || is_resource_name(name)
                    || extension(name).is_some_and(|e| e == "mp3")) =>
        {
            stem
        }
        _ => name,
    }
}

/// What a name says once the extension, site tags, provider prefixes and dots are gone.
fn base_clean(raw: &str) -> String {
    let s = without_extension(raw.trim());
    let s = strip_noise_brackets(s);
    let s = collapse(&s);
    let s = strip_leading_domain(&s).to_owned();
    let s = strip_trailing_domain(&s).to_owned();
    let dotted = !s.contains(char::is_whitespace) && (s.contains('.') || s.contains('_'));
    let s = dots_to_spaces(&s);
    let mut s = collapse(&s);
    // "Udemy.Flutter.Dart" was "Udemy - Flutter Dart" before its spaces were dots
    if dotted {
        let l = s.to_lowercase();
        if let Some(p) = PROVIDERS.iter().find(|p| {
            l.strip_prefix(**p)
                .is_some_and(|r| r.starts_with(' ') && !r.trim().is_empty())
        }) {
            s = s[p.len()..].trim_start().to_owned();
        }
    }
    let s = strip_leading_provider(&s).to_owned();
    trim_separators(&s).to_owned()
}

/// Folder names that say what is inside, not which course it is.
fn is_container_word(name: &str) -> bool {
    let n = base_clean(name).to_lowercase();
    matches!(
        n.as_str(),
        "courses"
            | "course"
            | "my courses"
            | "tutorials"
            | "tutorial"
            | "edu"
            | "education"
            | "educational"
            | "training"
            | "learning"
            | "elearning"
            | "e-learning"
            | "misc"
            | "other"
            | "others"
            | "videos"
            | "video"
            | "downloads"
            | "library"
            | "udemy"
            | "coursera"
            | "pluralsight"
            | "skillshare"
            | "lynda"
            | "linkedin learning"
            | "programming"
            | "development"
            | "design"
            | "business"
            | "marketing"
            | "photography"
            | "music"
            | "it & software"
            | "personal development"
    )
}

/// "Udemy - Python Bootcamp [FreeCourseSite.com]" is "Python Bootcamp".
pub fn tidy_course_title(folder: &str) -> String {
    let mut s = base_clean(folder);
    // "01 - " style numbering in front of a course folder goes; "100 Days of Code" stays
    if let Some(rest) = strip_numbering_with_separator(&s) {
        s = rest;
    }
    if s.is_empty() {
        collapse(folder)
    } else {
        s
    }
}

/// `01 - x`, `1. x`, `007_x`, `12) x` (a separator is required): the rest.
fn strip_numbering_with_separator(s: &str) -> Option<String> {
    let digits = s.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 || digits > 4 {
        return None;
    }
    let rest = &s[digits..];
    let mut it = rest.chars();
    let first = it.next()?;
    if !matches!(first, '.' | ')' | '-' | '–' | '_' | ':')
        && !(first == ' ' && rest.trim_start().starts_with(['-', '–', ':']))
    {
        return None;
    }
    let rest = trim_separators(rest.trim_start_matches(')'));
    // "1.1 Variables": the numbering continues
    let rest = strip_sub_numbering(rest);
    let rest = trim_separators(rest);
    (!rest.is_empty() && !rest.chars().all(|c| c.is_ascii_digit())).then(|| rest.to_owned())
}

fn strip_sub_numbering(s: &str) -> &str {
    let digits = s.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && digits <= 3 {
        let rest = &s[digits..];
        if let Some(after) = rest.strip_prefix('.') {
            if after.starts_with(|c: char| c.is_ascii_digit()) {
                return strip_sub_numbering(after);
            }
        }
    }
    s
}

/// Words that number a lesson or section ("Lecture 12 - Title") and are dropped with their number.
const NUMBER_WORDS: &[&str] = &[
    "lecture", "lec", "lesson", "video", "class", "part", "chapter", "episode", "ep", "section",
    "module", "unit", "topic", "tutorial",
];

/// Number words kept in titles because the number means something (a calendar position).
const KEEP_WORDS: &[&str] = &["day", "week"];

fn leading_word_number(s: &str) -> Option<(String, &str)> {
    let l = s.to_lowercase();
    for w in NUMBER_WORDS {
        if let Some(rest) = l.strip_prefix(w) {
            let consumed = s.len() - rest.len();
            let r = s[consumed..].trim_start_matches(['.', ' ']);
            let digits = r
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .count();
            if digits > 0 {
                let num: String = r[..digits].trim_end_matches('.').to_owned();
                if num.is_empty() {
                    continue;
                }
                let after = &r[digits..];
                // "Lecture 3 - x", "Section 01: x", "Chapter 2 x", but not "Partial 3"
                let boundary = after.is_empty()
                    || after.starts_with(|c: char| {
                        c.is_whitespace() || matches!(c, '-' | '–' | ':' | '.' | ')' | '_')
                    });
                if boundary {
                    return Some((
                        format!("{} {}", capitalise(w), num.trim_start_matches('0')),
                        after,
                    ));
                }
            }
        }
    }
    None
}

fn capitalise(w: &str) -> String {
    let mut c = w.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// The number a file or folder name starts with ("004 Intro" is 4, "1.2 x" is 1).
pub fn leading_number(s: &str) -> Option<u32> {
    let digits = s.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        if let Some((w, _)) = leading_word_number(s) {
            return w.rsplit(' ').next().and_then(|n| n.parse().ok());
        }
        return None;
    }
    s[..digits].parse().ok()
}

/// Whether the name starts with a number that numbers it (not "3D Modeling" or "2024 Review").
fn starts_numbered(s: &str) -> bool {
    let digits = s.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return leading_word_number(s).is_some();
    }
    let rest = &s[digits..];
    rest.is_empty() || rest.starts_with([' ', '.', ')', '-', '_', ':', '–'])
}

/// `numbered`: most of the names around this one carry a number, so a bare "1 Intro" is
/// numbering and not a title that begins with a figure.
fn strip_leading_numbering(s: &str, numbered: bool) -> String {
    let mut cur = s.to_owned();
    for _ in 0..3 {
        let before = cur.clone();
        if let Some((_, rest)) = leading_word_number(&cur) {
            let r = strip_sub_numbering(trim_separators(rest));
            let r = trim_separators(r);
            if !r.is_empty() {
                cur = r.to_owned();
                continue;
            }
            break;
        }
        if let Some(r) = strip_numbering_with_separator(&cur) {
            cur = r;
            continue;
        }
        // "004 Udemy tips": digits and a space only
        let digits = cur.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && cur[digits..].starts_with(' ') {
            let leading_zero = digits >= 2 && cur.starts_with('0');
            if digits >= 2 && (leading_zero || numbered || digits == 2 || digits == 3)
                || (digits == 1 && numbered)
            {
                let r = trim_separators(&cur[digits..]);
                if !r.is_empty() {
                    cur = r.to_owned();
                    continue;
                }
            }
        }
        if cur == before {
            break;
        }
    }
    cur
}

/// A lesson's title from its file name: "004 Udemy tips and tricks.mp4" is "Udemy tips and
/// tricks", "Lecture 12 - Title.mp4" is "Title". `numbered`: its neighbours are numbered too.
pub fn tidy_lesson_title(file: &str, numbered: bool) -> String {
    let clean = base_clean(file);
    let stripped = strip_leading_numbering(&clean, numbered);
    let t = if stripped.is_empty() || stripped.chars().all(|c| c.is_ascii_digit()) {
        clean
    } else {
        stripped
    };
    if t.is_empty() {
        collapse(file)
    } else {
        t
    }
}

/// A section's title from its folder name: "Section 01 - Introduction" is "Introduction";
/// "Day 12 - Hangman" keeps its day. A name that is only a number ("Section 02") becomes "Section 2".
pub fn tidy_section_title(folder: &str, numbered: bool) -> String {
    let clean = base_clean(folder);
    let lower = clean.to_lowercase();
    if KEEP_WORDS.iter().any(|w| {
        lower
            .strip_prefix(w)
            .is_some_and(|r| r.trim_start().starts_with(|c: char| c.is_ascii_digit()))
    }) {
        return clean;
    }
    if let Some((label, rest)) = leading_word_number(&clean) {
        let r = trim_separators(strip_sub_numbering(trim_separators(rest)));
        return if r.is_empty() { label } else { r.to_owned() };
    }
    let stripped = strip_leading_numbering(&clean, numbered);
    if stripped.is_empty() || stripped.chars().all(|c| c.is_ascii_digit()) {
        if clean.is_empty() {
            collapse(folder)
        } else {
            clean
        }
    } else {
        stripped
    }
}

// ---- which folders are courses --------------------------------------------------------------

/// "Section 01", "Chapter 3 - x", "Day 12", "Week 2", "01 - Introduction", "1. Basics", "02_setup".
pub fn is_section_like(name: &str) -> bool {
    let n = base_clean(name);
    if leading_word_number(&n).is_some() {
        return true;
    }
    let lower = n.to_lowercase();
    for w in KEEP_WORDS {
        if let Some(rest) = lower.strip_prefix(w) {
            if rest.trim_start().starts_with(|c: char| c.is_ascii_digit()) {
                return true;
            }
        }
    }
    let digits = n.chars().take_while(char::is_ascii_digit).count();
    (1..=3).contains(&digits)
        && (n.len() == digits || n[digits..].starts_with([' ', '.', ')', '-', '_', ':', '–']))
}

/// Words in a folder name that say "this is a course", for folders with no numbered sections.
fn course_cue(name: &str) -> bool {
    if is_container_word(name) {
        return false;
    }
    let l = name.to_lowercase();
    PROVIDERS.iter().any(|p| l.contains(p))
        || [
            "bootcamp",
            "masterclass",
            "crash course",
            "complete ",
            "ultimate",
            "beginner",
            "from scratch",
            "zero to",
            "days of code",
            "course",
            "tutorial",
            "learn ",
            "learn.",
            "learning ",
            "mastery",
            "fundamentals",
            "for dummies",
            "in a day",
            "step by step",
        ]
        .iter()
        .any(|c| l.contains(c))
}

#[derive(Default, Debug)]
struct Dir {
    videos: usize,
    children: BTreeSet<String>,
}

/// A course: the folder it sits in and which of the files given are under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CourseGroup {
    /// Full path of the course folder (as in `files.path`, no trailing slash).
    pub root: String,
    /// Indexes into the `files` given to [`group_courses`].
    pub files: Vec<usize>,
}

fn segs(p: &str) -> Vec<&str> {
    p.split('/').filter(|s| !s.is_empty()).collect()
}

/// Splits the files of a courses library into courses. `library_root` is the folder the library
/// starts at (`misc/edu`, or empty for a whole source); `paths` are full paths under it.
///
/// A folder is a course when it holds videos itself, has numbered or "Section 1" style folders
/// inside, or is named like a course ("Udemy - ...", "...Bootcamp") and has no such courses
/// below it. Folders that are neither (a category such as `Programming`) are looked through.
/// Videos straight in the library root make one more course, named after that folder.
pub fn group_courses(library_root: &str, paths: &[String]) -> Vec<CourseGroup> {
    group_courses_with(library_root, paths, &[])
}

/// [`group_courses`] where the folders in `forced` are courses whatever they look like (an admin
/// or the AI said so): their sub-folders are sections, not courses of their own.
pub fn group_courses_with(
    library_root: &str,
    paths: &[String],
    forced: &[String],
) -> Vec<CourseGroup> {
    let root = segs(library_root);
    let mut dirs: BTreeMap<String, Dir> = BTreeMap::new();
    for p in paths {
        let s = segs(p);
        if s.len() <= root.len() || !s.iter().zip(&root).all(|(a, b)| a.eq_ignore_ascii_case(b)) {
            continue;
        }
        let is_video = is_video_name(s[s.len() - 1]);
        let mut dir = root.join("/");
        for (i, seg) in s.iter().enumerate().skip(root.len()) {
            let last = i == s.len() - 1;
            if last {
                if is_video {
                    dirs.entry(dir.clone()).or_default().videos += 1;
                }
            } else {
                dirs.entry(dir.clone())
                    .or_default()
                    .children
                    .insert((*seg).to_owned());
                dir = if dir.is_empty() {
                    (*seg).to_owned()
                } else {
                    format!("{dir}/{seg}")
                };
            }
        }
    }
    let join = |d: &str, c: &str| {
        if d.is_empty() {
            c.to_owned()
        } else {
            format!("{d}/{c}")
        }
    };
    let has_section_child = |d: &str, dirs: &BTreeMap<String, Dir>| {
        dirs.get(d)
            .is_some_and(|x| x.children.iter().any(|c| is_section_like(c)))
    };
    let is_course = |d: &str, name: &str, dirs: &BTreeMap<String, Dir>| -> bool {
        if forced.iter().any(|f| f.eq_ignore_ascii_case(d)) {
            return true;
        }
        let info = dirs.get(d);
        if info.is_some_and(|i| i.videos > 0) || has_section_child(d, dirs) {
            return true;
        }
        course_cue(name)
            && !info.is_some_and(|i| {
                i.children
                    .iter()
                    .any(|c| has_section_child(&join(d, c), dirs))
            })
    };
    // walk down from the root, taking the outermost course folders
    let mut roots: Vec<String> = Vec::new();
    let mut stack: Vec<String> = dirs
        .get(&root.join("/"))
        .map(|d| {
            d.children
                .iter()
                .map(|c| join(&root.join("/"), c))
                .collect()
        })
        .unwrap_or_default();
    while let Some(d) = stack.pop() {
        let name = d.rsplit('/').next().unwrap_or(&d).to_owned();
        if is_course(&d, &name, &dirs) {
            roots.push(d);
        } else if let Some(info) = dirs.get(&d) {
            stack.extend(info.children.iter().map(|c| join(&d, c)));
        }
    }
    roots.sort_by(|a, b| natural_cmp(a, b));
    let mut groups: Vec<CourseGroup> = roots
        .into_iter()
        .map(|r| CourseGroup {
            root: r,
            files: Vec::new(),
        })
        .collect();
    let mut loose: Vec<usize> = Vec::new();
    for (i, p) in paths.iter().enumerate() {
        let s = segs(p);
        if s.len() <= root.len() || !s.iter().zip(&root).all(|(a, b)| a.eq_ignore_ascii_case(b)) {
            continue;
        }
        match groups.iter_mut().find(|g| {
            p.len() > g.root.len()
                && p.starts_with(g.root.as_str())
                && p.as_bytes()[g.root.len()] == b'/'
        }) {
            Some(g) => g.files.push(i),
            None => loose.push(i),
        }
    }
    // videos straight in the library folder (not in a category folder) are one course of their own
    let loose_videos = loose.iter().any(|i| {
        segs(&paths[*i]).len() == root.len() + 1 && is_video_name(segs(&paths[*i])[root.len()])
    });
    if loose_videos && !root.is_empty() {
        groups.push(CourseGroup {
            root: root.join("/"),
            files: loose
                .into_iter()
                .filter(|i| segs(&paths[*i]).len() == root.len() + 1)
                .collect(),
        });
    }
    groups.retain(|g| !g.files.is_empty());
    groups
}

// ---- what a course contains -----------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    /// Full path of the file.
    pub path: String,
    /// Its name, as the person should see it.
    pub name: String,
    pub kind: &'static str,
    pub size: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lesson {
    pub path: String,
    pub title: String,
    pub resources: Vec<Resource>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// The folder under the course folder ("" for videos straight in it): who the section is.
    pub key: String,
    pub title: String,
    pub lessons: Vec<Lesson>,
    pub resources: Vec<Resource>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Layout {
    pub title: String,
    pub sections: Vec<Section>,
    /// For the whole course.
    pub resources: Vec<Resource>,
    /// A picture in the course folder that is its cover.
    pub cover: Option<String>,
}

impl Layout {
    /// Lessons that live elsewhere but belong to this course (put here by an admin or the AI):
    /// a last section of their own, in natural order.
    pub fn add_strays(&mut self, files: &[(String, i64)]) {
        let mut vids: Vec<&(String, i64)> = files
            .iter()
            .filter(|(p, _)| is_video_name(p.rsplit('/').next().unwrap_or("")))
            .collect();
        vids.sort_by(|a, b| natural_cmp(&a.0, &b.0));
        if vids.is_empty() {
            return;
        }
        let lessons = vids
            .iter()
            .map(|(p, _)| Lesson {
                path: p.clone(),
                title: tidy_lesson_title(p.rsplit('/').next().unwrap_or(""), true),
                resources: Vec::new(),
            })
            .collect();
        self.sections.push(Section {
            key: "~more".to_owned(),
            title: "More lessons".to_owned(),
            lessons,
            resources: Vec::new(),
        });
    }

    /// The catalog's form of this layout, for `Catalog::apply_course`.
    pub fn into_spec(
        self,
        source: tachyon_catalog::SourceId,
        library: tachyon_catalog::LibraryId,
        folder: &str,
    ) -> tachyon_catalog::CourseSpec {
        use tachyon_catalog::{CourseSpec, LessonSpec, ResourceSpec, SectionSpec};
        let res = |r: Resource| ResourceSpec {
            path: r.path,
            name: r.name,
            kind: r.kind.to_owned(),
            size: r.size,
        };
        CourseSpec {
            source,
            library,
            folder: folder.to_owned(),
            title: self.title,
            cover: self.cover,
            resources: self.resources.into_iter().map(res).collect(),
            sections: self
                .sections
                .into_iter()
                .map(|s| SectionSpec {
                    key: s.key,
                    title: s.title,
                    lessons: s
                        .lessons
                        .into_iter()
                        .map(|l| LessonSpec {
                            path: l.path,
                            title: l.title,
                            resources: l.resources.into_iter().map(res).collect(),
                        })
                        .collect(),
                    resources: s.resources.into_iter().map(res).collect(),
                })
                .collect(),
        }
    }
}

fn stem_of(name: &str) -> String {
    without_extension(name).to_lowercase()
}

/// "01 intro.en" -> "01 intro": a subtitle's language tag is not part of the lesson's name.
fn subtitle_base(stem: &str) -> &str {
    match stem.rsplit_once('.') {
        Some((head, tag))
            if tag.len() <= 8
                && !head.is_empty()
                && tag
                    .chars()
                    .all(|c| c.is_ascii_alphabetic() || c == '-' || c == '_') =>
        {
            head
        }
        _ => stem,
    }
}

fn is_cover_name(name: &str) -> bool {
    let stem = stem_of(name);
    matches!(
        extension(name).as_deref(),
        Some("jpg" | "jpeg" | "png" | "webp")
    ) && matches!(
        stem.as_str(),
        "cover"
            | "poster"
            | "folder"
            | "thumb"
            | "thumbnail"
            | "banner"
            | "course"
            | "course image"
            | "courseimage"
            | "course-image"
            | "image"
            | "logo"
            | "front"
            | "art"
            | "artwork"
    )
}

/// The lessons, sections and downloads of one course. `files` are full paths with sizes; only
/// those under `root` count.
pub fn layout(root: &str, files: &[(String, i64)]) -> Layout {
    layout_with(root, files, &[])
}

/// A section the AI (or an admin) set for a course whose folders do not say: it starts at the
/// lesson with this file and runs to the next section's start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SectionHint {
    pub title: String,
    /// Full path of the section's first lesson.
    pub start: String,
}

/// [`layout`] with sections chosen from outside. They only apply to a course that has a single
/// folder of lessons; lessons that sort before the first start join the first section.
pub fn layout_with(root: &str, files: &[(String, i64)], hints: &[SectionHint]) -> Layout {
    let mut l = layout_plain(root, files);
    if l.sections.len() == 1 && !hints.is_empty() {
        let lessons = std::mem::take(&mut l.sections[0].lessons);
        let key = l.sections[0].key.clone();
        let resources = std::mem::take(&mut l.sections[0].resources);
        let mut starts: Vec<(usize, &SectionHint)> = hints
            .iter()
            .filter_map(|h| {
                lessons
                    .iter()
                    .position(|x| x.path == h.start)
                    .map(|i| (i, h))
            })
            .collect();
        starts.sort_by_key(|(i, _)| *i);
        starts.dedup_by_key(|(i, _)| *i);
        if starts.is_empty() {
            l.sections[0].lessons = lessons;
            l.sections[0].resources = resources;
            return l;
        }
        // lessons before the first start belong to it
        starts[0].0 = 0;
        let ends: Vec<usize> = starts
            .iter()
            .skip(1)
            .map(|(i, _)| *i)
            .chain(std::iter::once(lessons.len()))
            .collect();
        let mut sections: Vec<Section> = Vec::new();
        for (n, ((from, h), to)) in starts.iter().zip(ends).enumerate() {
            sections.push(Section {
                // the folder is kept in the first so the course keeps its section across rescans
                key: if n == 0 {
                    key.clone()
                } else {
                    format!("{key}#{}", lessons[*from].path)
                },
                title: h.title.clone(),
                lessons: lessons[*from..to].to_vec(),
                resources: if n == 0 {
                    resources.clone()
                } else {
                    Vec::new()
                },
            });
        }
        l.sections = sections;
    }
    l
}

fn layout_plain(root: &str, files: &[(String, i64)]) -> Layout {
    let root_segs = segs(root).len();
    let title = tidy_course_title(segs(root).last().copied().unwrap_or("Course"));
    struct F<'a> {
        path: &'a str,
        size: i64,
        dirs: Vec<&'a str>,
        name: &'a str,
    }
    let mut all: Vec<F> = files
        .iter()
        .filter_map(|(p, size)| {
            let s = segs(p);
            if s.len() <= root_segs {
                return None;
            }
            let name = *s.last()?;
            Some(F {
                path: p,
                size: *size,
                dirs: s[root_segs..s.len() - 1].to_vec(),
                name,
            })
        })
        .collect();
    all.sort_by(|a, b| {
        natural_path_cmp(&a.dirs, &b.dirs).then_with(|| natural_cmp(a.name, b.name))
    });
    // lesson folders in order
    let mut keys: Vec<Vec<&str>> = Vec::new();
    for f in all
        .iter()
        .filter(|f| is_video_name(f.name) && !crate::filter::is_sample_file(f.name))
    {
        if !keys.contains(&f.dirs) {
            keys.push(f.dirs.clone());
        }
    }
    keys.sort_by(|a, b| natural_path_cmp(a, b));
    let dir_numbered = keys
        .iter()
        .filter(|k| k.last().is_some_and(|n| starts_numbered(&base_clean(n))))
        .count()
        * 2
        > keys.len();
    let multi = keys.len() > 1 || keys.first().is_some_and(|k| !k.is_empty());
    let mut sections: Vec<Section> = keys
        .iter()
        .map(|k| {
            let title = if k.is_empty() {
                if keys.len() > 1 {
                    "Introduction".to_owned()
                } else {
                    "Lessons".to_owned()
                }
            } else {
                // a section nested in another reads "Parent - Child" unless the parent is the only one
                let parts: Vec<String> = k
                    .iter()
                    .map(|d| tidy_section_title(d, dir_numbered))
                    .collect();
                parts.join(" - ")
            };
            let title = if k.len() == 1 && !multi {
                "Lessons".to_owned()
            } else {
                title
            };
            Section {
                key: k.join("/"),
                title,
                lessons: Vec::new(),
                resources: Vec::new(),
            }
        })
        .collect();
    // lessons
    for s in &mut sections {
        let dir: Vec<&str> = segs(&s.key);
        let vids: Vec<&F> = all
            .iter()
            .filter(|f| {
                f.dirs == dir && is_video_name(f.name) && !crate::filter::is_sample_file(f.name)
            })
            .collect();
        let numbered = vids
            .iter()
            .filter(|f| starts_numbered(&base_clean(f.name)))
            .count()
            * 2
            > vids.len();
        s.lessons = vids
            .iter()
            .map(|f| Lesson {
                path: f.path.to_owned(),
                title: tidy_lesson_title(f.name, numbered),
                resources: Vec::new(),
            })
            .collect();
    }
    // downloads
    let mut layout = Layout {
        title,
        sections,
        resources: Vec::new(),
        cover: None,
    };
    for f in all.iter().filter(|f| !is_video_name(f.name)) {
        if !is_resource_name(f.name) {
            continue;
        }
        if f.dirs.is_empty() && layout.cover.is_none() && is_cover_name(f.name) {
            layout.cover = Some(f.path.to_owned());
            continue;
        }
        let res = Resource {
            path: f.path.to_owned(),
            name: f.name.to_owned(),
            kind: resource_kind(f.name),
            size: f.size,
        };
        let kind = res.kind;
        let stem = stem_of(f.name);
        let base = if kind == "subtitle" {
            subtitle_base(&stem).to_owned()
        } else {
            stem.clone()
        };
        // the nearest folder at or above the file that has lessons
        let mut owner: Option<usize> = None;
        for depth in (0..=f.dirs.len()).rev() {
            if let Some(i) = layout
                .sections
                .iter()
                .position(|s| segs(&s.key) == f.dirs[..depth])
            {
                owner = Some(i);
                break;
            }
        }
        match owner {
            Some(si) => {
                let same_folder = segs(&layout.sections[si].key) == f.dirs;
                let lesson = if same_folder {
                    let s = &layout.sections[si];
                    // same name, or the lesson's name followed by more ("01 Intro - slides")
                    s.lessons
                        .iter()
                        .position(|l| {
                            let ls = stem_of(l.path.rsplit('/').next().unwrap_or(""));
                            base == ls
                                || (base.len() > ls.len()
                                    && base.starts_with(&ls)
                                    && base[ls.len()..].starts_with([' ', '-', '_', '.', '(']))
                        })
                        .or_else(|| {
                            // "03 Slides.pdf" next to "03 Variables.mp4"
                            let n = leading_number(&base)?;
                            if !starts_numbered(&base) {
                                return None;
                            }
                            let hits: Vec<usize> = s
                                .lessons
                                .iter()
                                .enumerate()
                                .filter(|(_, l)| {
                                    let nm = l.path.rsplit('/').next().unwrap_or("");
                                    starts_numbered(nm) && leading_number(nm) == Some(n)
                                })
                                .map(|(i, _)| i)
                                .collect();
                            (hits.len() == 1 && kind != "image").then(|| hits[0])
                        })
                } else {
                    None
                };
                match lesson {
                    Some(li) => layout.sections[si].lessons[li].resources.push(res),
                    // files beside videos in the course folder itself are for the whole course
                    None if layout.sections[si].key.is_empty() => layout.resources.push(res),
                    None => layout.sections[si].resources.push(res),
                }
            }
            None => layout.resources.push(res),
        }
    }
    // a lone picture in the course folder is its cover when nothing else was named like one
    if layout.cover.is_none() {
        let pics: Vec<&Resource> = layout
            .resources
            .iter()
            .filter(|r| r.kind == "image" && segs(&r.path).len() == root_segs + 1)
            .collect();
        if pics.len() == 1
            && matches!(
                extension(&pics[0].name).as_deref(),
                Some("jpg" | "jpeg" | "png" | "webp")
            )
        {
            let p = pics[0].path.clone();
            layout.resources.retain(|r| r.path != p);
            layout.cover = Some(p);
        }
    }
    for s in &mut layout.sections {
        s.resources.sort_by(|a, b| natural_cmp(&a.name, &b.name));
        for l in &mut s.lessons {
            l.resources.sort_by(|a, b| natural_cmp(&a.name, &b.name));
        }
    }
    layout
        .resources
        .sort_by(|a, b| natural_cmp(&a.name, &b.name));
    layout
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_order_puts_2_before_10() {
        let mut v = vec![
            "Lecture 10",
            "Lecture 2",
            "lecture 1",
            "Lecture 100",
            "Lecture 9",
        ];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            v,
            [
                "lecture 1",
                "Lecture 2",
                "Lecture 9",
                "Lecture 10",
                "Lecture 100"
            ]
        );
        assert_eq!(natural_cmp("1.2 a", "1.10 a"), Ordering::Less);
    }

    #[test]
    fn course_titles() {
        for (raw, want) in [
            (
                "Udemy - Python Bootcamp [FreeCourseSite.com]",
                "Python Bootcamp",
            ),
            (
                "[FreeCourseSite.com] Udemy - The Complete Web Developer Course 2.0",
                "The Complete Web Developer Course 2.0",
            ),
            (
                "[ FreeCourseWeb.com ] Udemy - Docker Mastery",
                "Docker Mastery",
            ),
            (
                "[TutsNode.com] - Learn Rust from Scratch",
                "Learn Rust from Scratch",
            ),
            ("www.udemy.com - Excel Basics", "Excel Basics"),
            ("Learn.Rust.in.a.Day", "Learn Rust in a Day"),
            ("complete_python_bootcamp", "complete python bootcamp"),
            (
                "100 Days of Code - The Complete Python Pro Bootcamp",
                "100 Days of Code - The Complete Python Pro Bootcamp",
            ),
            ("100 Days of Code", "100 Days of Code"),
            ("01 - Photoshop Masterclass", "Photoshop Masterclass"),
            ("Udemy-Machine Learning A-Z", "Machine Learning A-Z"),
            ("Python 3.10 Crash Course", "Python 3.10 Crash Course"),
            ("Learn.Python.3.10.Fast", "Learn Python 3.10 Fast"),
            (
                "Complete JavaScript Course (2024) [1080p]",
                "Complete JavaScript Course (2024)",
            ),
            (
                "SQL for Data Science - Downloadly.ir",
                "SQL for Data Science",
            ),
            ("3D Modeling in Blender", "3D Modeling in Blender"),
            ("Pluralsight - Docker Deep Dive", "Docker Deep Dive"),
            ("Udemy", "Udemy"),
        ] {
            assert_eq!(tidy_course_title(raw), want, "{raw}");
        }
    }

    #[test]
    fn lesson_titles() {
        for (raw, numbered, want) in [
            ("001 Welcome.mp4", true, "Welcome"),
            (
                "004 Udemy tips and tricks.mp4",
                true,
                "Udemy tips and tricks",
            ),
            (
                "10. How to Study on Udemy.mp4",
                true,
                "How to Study on Udemy",
            ),
            (
                "151 - Bonus Lecture Whats next.mp4",
                true,
                "Bonus Lecture Whats next",
            ),
            ("Lecture 12 - Title.mp4", true, "Title"),
            ("Lecture 3 The loop.mp4", true, "The loop"),
            ("lesson_04_functions.mp4", true, "functions"),
            ("1.1 Variables.mp4", true, "Variables"),
            ("2.10. Sets and Maps.mp4", true, "Sets and Maps"),
            ("01 - Intro [FreeCourseSite.com].mp4", true, "Intro"),
            ("Variables.and.Types.mp4", false, "Variables and Types"),
            ("3D printing basics.mp4", false, "3D printing basics"),
            ("2 Factor Auth.mp4", false, "2 Factor Auth"),
            ("1 Introduction.mp4", true, "Introduction"),
            ("007.mp4", true, "007"),
            ("Section 1 Intro.mp4", true, "Intro"),
            ("12) Closures.mkv", true, "Closures"),
            ("Video 7 - Debugging (1080p).mp4", true, "Debugging"),
            ("Welcome to the course.mp4", false, "Welcome to the course"),
            ("1. Introduction.en.mp4", true, "Introduction.en"),
        ] {
            assert_eq!(tidy_lesson_title(raw, numbered), want, "{raw}");
        }
    }

    #[test]
    fn real_lesson_names() {
        // names of lessons found on a real server, and the usual shapes of course downloads
        for (raw, want) in [
            ("10. How to Study on Udemy.mp4", "How to Study on Udemy"),
            (
                "12. How to Use Udemy AI Assistant.mp4",
                "How to Use Udemy AI Assistant",
            ),
            (
                "6. Optional Lecture Who Uses Python & What are the Pros & Cons of Python.mp4",
                "Optional Lecture Who Uses Python & What are the Pros & Cons of Python",
            ),
            ("01. Course Roundup.mp4", "Course Roundup"),
            ("001 Course Outline.mp4", "Course Outline"),
            ("001 About this course.mp4", "About this course"),
            ("017 Section Review.mp4", "Section Review"),
            ("002 Project Architecture.mp4", "Project Architecture"),
            (
                "1. Introduction to Docker [TutsNode.com].mp4",
                "Introduction to Docker",
            ),
            ("01 - What is Git_.mp4", "What is Git"),
            (
                "3 - Variables and Data Types.mp4",
                "Variables and Data Types",
            ),
            ("[CourseClub.Me] 05 - Loops.mp4", "Loops"),
            ("Lecture_07_-_Functions.mp4", "Functions"),
            ("lecture 7 functions.mkv", "functions"),
            ("S01E04 - Pointers.mp4", "S01E04 - Pointers"),
            ("Day 3 - Strings.mp4", "Day 3 - Strings"),
            ("1.1 Welcome to the Course.mp4", "Welcome to the Course"),
            ("1.2.3 Deep Nesting.mp4", "Deep Nesting"),
            (
                "23. Project - Build a Todo App (Part 1).mp4",
                "Project - Build a Todo App (Part 1)",
            ),
            ("0001 - Introduction.mp4", "Introduction"),
            ("Introduction.mp4", "Introduction"),
            ("What You Will Learn.mkv", "What You Will Learn"),
            (
                "1080p Video Editing Basics.mp4",
                "1080p Video Editing Basics",
            ),
            ("Video 1 Setting Up.mp4", "Setting Up"),
            ("Part 2 Closures.mp4", "Closures"),
            ("Chapter 04 - Recursion.mp4", "Recursion"),
        ] {
            assert_eq!(tidy_lesson_title(raw, true), want, "{raw}");
        }
    }

    #[test]
    fn real_course_folder_names() {
        for (raw, want) in [
            (
                "Udemy - The Complete Python Bootcamp From Zero to Hero in Python",
                "The Complete Python Bootcamp From Zero to Hero in Python",
            ),
            (
                "Udemy - Complete C# Masterclass (2023)",
                "Complete C# Masterclass (2023)",
            ),
            (
                "[FreeCoursesOnline.Me] Udemy - Machine Learning",
                "Machine Learning",
            ),
            (
                "[GigaCourse.Com] Udemy - React - The Complete Guide",
                "React - The Complete Guide",
            ),
            (
                "Udemy.Flutter.Dart.Complete.App.Development",
                "Flutter Dart Complete App Development",
            ),
            (
                "The_Web_Developer_Bootcamp_2024",
                "The Web Developer Bootcamp 2024",
            ),
            (
                "Coursera - Machine Learning (Stanford)",
                "Machine Learning (Stanford)",
            ),
            (
                "Skillshare - Illustration for Beginners",
                "Illustration for Beginners",
            ),
            (
                "Learn Ethical Hacking From Scratch",
                "Learn Ethical Hacking From Scratch",
            ),
            (
                "Blender 3D - Beginner to Pro",
                "Blender 3D - Beginner to Pro",
            ),
            ("2024 Next.js Course", "2024 Next.js Course"),
            ("CS50 2023", "CS50 2023"),
        ] {
            assert_eq!(tidy_course_title(raw), want, "{raw}");
        }
    }

    #[test]
    fn section_titles() {
        for (raw, want) in [
            ("Section 01 - Introduction", "Introduction"),
            ("Section 1: Getting Started", "Getting Started"),
            ("Chapter 3 - Loops", "Loops"),
            ("Module 2", "Module 2"),
            ("Section 02", "Section 2"),
            ("01 - Introduction", "Introduction"),
            ("1. Basics", "Basics"),
            ("02_setup", "setup"),
            ("Day 12 - Hangman", "Day 12 - Hangman"),
            ("Week 3", "Week 3"),
            ("Part 4 - Advanced [FreeCourseSite.com]", "Advanced"),
            ("Extras", "Extras"),
            ("3 Advanced Topics", "Advanced Topics"),
        ] {
            assert_eq!(tidy_section_title(raw, true), want, "{raw}");
        }
        assert_eq!(tidy_section_title("3D Models", false), "3D Models");
    }

    #[test]
    fn section_like_folders() {
        for yes in [
            "Section 01",
            "Section 1 - Intro",
            "Chapter 3",
            "Day 12 - Hangman",
            "Week 2",
            "01 - Introduction",
            "1. Basics",
            "02_setup",
            "07",
            "Module 5 Loops",
            "Lecture 3",
        ] {
            assert!(is_section_like(yes), "{yes}");
        }
        for no in [
            "Python Bootcamp",
            "Resources",
            "Source Code",
            "3D Models",
            "2024 Review",
            "Exercise Files",
            "Programming",
        ] {
            assert!(!is_section_like(no), "{no}");
        }
    }

    fn paths(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    fn roots(root: &str, v: &[&str]) -> Vec<String> {
        group_courses(root, &paths(v))
            .into_iter()
            .map(|g| g.root)
            .collect()
    }

    #[test]
    fn course_folders_are_found_at_any_depth() {
        // courses straight under the library folder
        assert_eq!(
            roots("misc/edu", &[
                "misc/edu/Udemy - Python Bootcamp [FreeCourseSite.com]/Section 01 - Intro/001 Welcome.mp4",
                "misc/edu/Udemy - Python Bootcamp [FreeCourseSite.com]/Section 02 - Basics/001 Vars.mp4",
                "misc/edu/100 Days of Code/Day 1 - Beginner/Lecture 1.mp4",
                "misc/edu/100 Days of Code/Day 2 - Next/Lecture 1.mp4",
                "misc/edu/Rust Crash Course/01 Intro.mp4",
            ]),
            ["misc/edu/100 Days of Code", "misc/edu/Rust Crash Course", "misc/edu/Udemy - Python Bootcamp [FreeCourseSite.com]"]
        );
        // a category folder around courses is looked through
        assert_eq!(
            roots(
                "misc/edu",
                &[
                    "misc/edu/Programming/Rust Bootcamp/01 - Intro/1. Install.mp4",
                    "misc/edu/Programming/Go for Beginners/01 Hello.mp4",
                    "misc/edu/Design/Figma Masterclass/Section 1/01 a.mp4",
                ]
            ),
            [
                "misc/edu/Design/Figma Masterclass",
                "misc/edu/Programming/Go for Beginners",
                "misc/edu/Programming/Rust Bootcamp"
            ]
        );
        // a "Courses" or "Udemy" folder is a container, not a course
        assert_eq!(
            roots(
                "",
                &[
                    "Udemy/Python Bootcamp/Section 1/a.mp4",
                    "Courses/Rust/a.mp4",
                    "Courses/Rust/b.mp4",
                ]
            ),
            ["Courses/Rust", "Udemy/Python Bootcamp"]
        );
        // a course whose folders are named, not numbered, is told by its own name
        assert_eq!(
            roots(
                "edu",
                &[
                    "edu/Python Course/Introduction/a.mp4",
                    "edu/Python Course/Basics/b.mp4",
                ]
            ),
            ["edu/Python Course"]
        );
        // the library folder's own videos are one course
        assert_eq!(
            roots(
                "misc/edu",
                &[
                    "misc/edu/Lecture 1 - Hello.mp4",
                    "misc/edu/Lecture 2 - Bye.mp4"
                ]
            ),
            ["misc/edu"]
        );
        // other libraries' folders and non-video files alone make no course
        assert!(roots(
            "misc/edu",
            &["movies/Heat/Heat.mkv", "misc/edu/Notes/readme.txt"]
        )
        .is_empty());
    }

    #[test]
    fn a_section_folder_course_with_loose_intro_videos() {
        let g = group_courses(
            "edu",
            &paths(&[
                "edu/Rust/00 Welcome.mp4",
                "edu/Rust/01 - Basics/1 a.mp4",
                "edu/Rust/slides.pdf",
            ]),
        );
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].files.len(), 3);
    }

    fn files(v: &[&str]) -> Vec<(String, i64)> {
        v.iter().map(|s| (s.to_string(), 100)).collect()
    }

    #[test]
    fn layout_orders_sections_and_lessons_naturally() {
        let l = layout("edu/Udemy - Python Bootcamp [FreeCourseSite.com]", &files(&[
            "edu/Udemy - Python Bootcamp [FreeCourseSite.com]/Section 10 - Last/001 z.mp4",
            "edu/Udemy - Python Bootcamp [FreeCourseSite.com]/Section 2 - Basics/10. Ten.mp4",
            "edu/Udemy - Python Bootcamp [FreeCourseSite.com]/Section 2 - Basics/2. Two.mp4",
            "edu/Udemy - Python Bootcamp [FreeCourseSite.com]/Section 1 - Intro/001 Welcome.mp4",
        ]));
        assert_eq!(l.title, "Python Bootcamp");
        let t: Vec<&str> = l.sections.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(t, ["Intro", "Basics", "Last"]);
        let lessons: Vec<&str> = l.sections[1]
            .lessons
            .iter()
            .map(|x| x.title.as_str())
            .collect();
        assert_eq!(lessons, ["Two", "Ten"]);
    }

    #[test]
    fn layout_attaches_resources_to_lessons_and_sections() {
        let root = "edu/Rust";
        let l = layout(
            root,
            &files(&[
                "edu/Rust/Syllabus.pdf",
                "edu/Rust/cover.jpg",
                "edu/Rust/01 - Intro/01 Welcome.mp4",
                "edu/Rust/01 - Intro/01 Welcome.en.srt",
                "edu/Rust/01 - Intro/01 Welcome.vtt",
                "edu/Rust/01 - Intro/02 Setup.mp4",
                "edu/Rust/01 - Intro/02 Setup - slides.pdf",
                "edu/Rust/01 - Intro/Notes.txt",
                "edu/Rust/02 - Basics/1 Vars.mp4",
                "edu/Rust/02 - Basics/1 Vars/code.zip",
                "edu/Rust/02 - Basics/Resources/exercises.zip",
                "edu/Rust/Downloaded from FreeCourseSite.txt",
                "edu/Rust/Visit us.url",
                "edu/Rust/03 - Empty/readme.md",
            ]),
        );
        assert_eq!(l.cover.as_deref(), Some("edu/Rust/cover.jpg"));
        assert_eq!(
            l.resources
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>(),
            ["Syllabus.pdf"]
        );
        assert_eq!(l.sections.len(), 2);
        let intro = &l.sections[0];
        assert_eq!(
            intro.lessons[0]
                .resources
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>(),
            ["01 Welcome.en.srt", "01 Welcome.vtt"]
        );
        assert!(intro.lessons[0]
            .resources
            .iter()
            .all(|r| r.kind == "subtitle"));
        assert_eq!(intro.lessons[1].resources[0].name, "02 Setup - slides.pdf");
        assert_eq!(intro.resources[0].name, "Notes.txt");
        let basics = &l.sections[1];
        let names: Vec<&str> = basics.resources.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            ["code.zip", "exercises.zip"],
            "files in subfolders without videos go to the section"
        );
        assert!(basics.lessons[0].resources.is_empty());
    }

    #[test]
    fn layout_of_a_flat_course_and_unnumbered_names() {
        let l = layout(
            "edu/Some Course",
            &files(&[
                "edu/Some Course/Lecture 12 - Title.mp4",
                "edu/Some Course/Lecture 2 - Earlier.mp4",
                "edu/Some Course/Lecture 100 - Later.mp4",
            ]),
        );
        assert_eq!(l.sections.len(), 1);
        assert_eq!(l.sections[0].title, "Lessons");
        let t: Vec<&str> = l.sections[0]
            .lessons
            .iter()
            .map(|x| x.title.as_str())
            .collect();
        assert_eq!(t, ["Earlier", "Title", "Later"]);

        let l = layout(
            "edu/C",
            &files(&["edu/C/Welcome.mp4", "edu/C/Install tools.mp4"]),
        );
        let t: Vec<&str> = l.sections[0]
            .lessons
            .iter()
            .map(|x| x.title.as_str())
            .collect();
        assert_eq!(t, ["Install tools", "Welcome"], "no numbers: alphabetical");
    }

    #[test]
    fn root_videos_with_sections_form_an_introduction() {
        let l = layout(
            "edu/C",
            &files(&["edu/C/00 Trailer.mp4", "edu/C/Section 1/01 a.mp4"]),
        );
        assert_eq!(l.sections[0].title, "Introduction");
        assert_eq!(l.sections[0].key, "");
        assert_eq!(
            l.sections[1].title,
            "1".to_owned().replace('1', "Section 1")
        );
    }

    #[test]
    fn nested_sections_and_samples() {
        let l = layout(
            "edu/C",
            &files(&[
                "edu/C/Part 1 - Basics/Chapter 1 - Setup/01 a.mp4",
                "edu/C/Part 1 - Basics/Chapter 2 - Run/01 b.mp4",
                "edu/C/Part 1 - Basics/Chapter 2 - Run/sample.mp4",
            ]),
        );
        let t: Vec<&str> = l.sections.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(t, ["Basics - Setup", "Basics - Run"]);
        assert_eq!(l.sections[1].lessons.len(), 1);
    }

    #[test]
    fn a_lone_picture_is_the_cover() {
        let l = layout(
            "edu/C",
            &files(&["edu/C/01 a.mp4", "edu/C/Udemy Course Image.jpg"]),
        );
        assert_eq!(l.cover.as_deref(), Some("edu/C/Udemy Course Image.jpg"));
        assert!(l.resources.is_empty());
        let l = layout(
            "edu/C",
            &files(&["edu/C/01 a.mp4", "edu/C/one.jpg", "edu/C/two.jpg"]),
        );
        assert!(l.cover.is_none());
        assert_eq!(l.resources.len(), 2);
    }

    #[test]
    fn resource_kinds() {
        assert!(is_resource_name("slides.PDF"));
        assert!(is_resource_name("main.py"));
        assert!(!is_resource_name("Thumbs.db"));
        assert!(!is_resource_name("Visit Us.url"));
        assert!(!is_resource_name(".hidden.pdf"));
        assert!(!is_resource_name(
            "Tutorial downloaded from FreeCourseSite.txt"
        ));
        assert_eq!(resource_kind("a.zip"), "archive");
        assert_eq!(resource_kind("a.ipynb"), "code");
        assert_eq!(resource_kind("a.vtt"), "subtitle");
        assert_eq!(resource_kind("a.docx"), "document");
        assert_eq!(resource_kind("a.png"), "image");
    }
}
