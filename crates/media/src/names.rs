//! Names: match keys, sort names and natural ordering.

use std::cmp::Ordering;

/// A key that makes "AC/DC", "ac dc" and "AC-DC" one artist: lower case alphanumerics joined by
/// single spaces. Non-latin scripts are kept as they are.
pub fn match_key(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut gap = false;
    for c in s.chars() {
        if c.is_alphanumeric() {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.extend(c.to_lowercase());
        } else if c != '\'' && c != '\u{2019}' {
            gap = true;
        }
    }
    out
}

/// Sort name: lower case, without a leading "the", "a" or "an".
pub fn sort_name(s: &str) -> String {
    let l = s.trim().to_lowercase();
    for art in ["the ", "a ", "an "] {
        if let Some(rest) = l.strip_prefix(art) {
            if !rest.trim().is_empty() {
                return rest.trim().to_string();
            }
        }
    }
    l
}

/// Compare strings with embedded numbers by value ("2" before "10"), ignoring case.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(&c) = ai.peek() {
                    if !c.is_ascii_digit() {
                        break;
                    }
                    na.push(c);
                    ai.next();
                }
                let mut nb = String::new();
                while let Some(&c) = bi.peek() {
                    if !c.is_ascii_digit() {
                        break;
                    }
                    nb.push(c);
                    bi.next();
                }
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let o = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                let o = x.to_lowercase().cmp(y.to_lowercase());
                if o != Ordering::Equal {
                    return o;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

/// What a music file's path says: `Artist/Album/01 - Title.ext`, `Artist/Album/1-02 Title.ext`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathGuess {
    pub artist: Option<String>,
    pub album: Option<String>,
    pub title: String,
    pub disc: Option<u32>,
    pub track: Option<u32>,
}

fn strip_ext(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(s, _)| s)
}

/// Leading track number (and disc) of a file name: "01 - Song", "1-02 Song", "A1. Song", "03. Song".
pub fn split_track_prefix(stem: &str) -> (Option<u32>, Option<u32>, String) {
    let s = stem.trim();
    let digits = |t: &str| t.chars().take_while(|c| c.is_ascii_digit()).count();
    let n1 = digits(s);
    if n1 == 0 || n1 > 3 {
        return (None, None, s.to_string());
    }
    let rest = &s[n1..];
    let a: u32 = s[..n1].parse().unwrap_or(0);
    // disc-track: "1-02 Title"
    if let Some(r) = rest.strip_prefix('-') {
        let n2 = digits(r);
        if (1..=3).contains(&n2) && r[n2..].starts_with([' ', '.', '_', '-']) {
            let b: u32 = r[..n2].parse().unwrap_or(0);
            return (Some(a), Some(b), clean_title(&r[n2..]));
        }
    }
    if rest.starts_with([' ', '.', '_', '-', ')']) {
        return (None, Some(a), clean_title(rest));
    }
    (None, None, s.to_string())
}

fn clean_title(s: &str) -> String {
    s.trim_start_matches([' ', '.', '_', '-', ')'])
        .trim()
        .to_string()
}

/// Folder names that only say what kind of thing is inside, never who made it.
fn generic_root(seg: &str) -> bool {
    matches!(
        seg.trim().to_lowercase().as_str(),
        "music"
            | "audiobooks"
            | "audiobook"
            | "books"
            | "ebooks"
            | "downloads"
            | "complete"
            | "torrents"
            | "__all__"
            | "media"
            | "unknown artist"
    )
}

/// Words that trail a release folder ("-FLAC-WEB", "[320]", "ThePirateBay") and aren't part of the title.
fn release_tag(w: &str) -> bool {
    let l = w
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    matches!(
        l.as_str(),
        "flac"
            | "mp3"
            | "320"
            | "v0"
            | "v2"
            | "web"
            | "cd"
            | "cdda"
            | "vinyl"
            | "m4b"
            | "m4a"
            | "epub"
            | "pdf"
            | "unabridged"
            | "abridged"
            | "retail"
            | "remastered"
            | "thepiratebay"
            | "rarbg"
            | "yify"
            | "eac"
            | "lossless"
            | "24bit"
            | "16bit"
            | "aac"
    )
}

/// An artist (when the name has one), a title and a year from a release or book folder name:
/// "Rebstar-Bad_Karma-2012-ThePirateBay", "Artist - Album (2012) [FLAC]", "Author - Book [Unabridged]".
pub fn tidy_release(name: &str) -> (Option<String>, String, Option<i32>) {
    let mut s = name.trim().to_string();
    // brackets hold formats and groups: "[FLAC]", "(Retail)", but "(2012)" is the year
    let mut year = None;
    let mut out = String::new();
    let mut depth = 0;
    let mut inner = String::new();
    for c in s.chars() {
        match c {
            '[' | '(' => {
                depth += 1;
                inner.clear();
            }
            ']' | ')' if depth > 0 => {
                depth -= 1;
                let t = inner.trim();
                if t.len() == 4
                    && t.chars().all(|c| c.is_ascii_digit())
                    && (t.starts_with("19") || t.starts_with("20"))
                {
                    year = year.or(t.parse().ok());
                } else if !t.split_whitespace().all(release_tag)
                    && !t.is_empty()
                    && depth == 0
                    && !t.chars().all(|c| c.is_ascii_digit())
                {
                    out.push_str(&format!("({t})"));
                }
            }
            _ if depth > 0 => inner.push(c),
            _ => out.push(c),
        }
    }
    s = out;
    // scene style: no spaces, words joined by '_' or '.', parts joined by '-'
    let scene =
        !s.contains(' ') && (s.contains('_') || s.contains('.') || s.matches('-').count() >= 2);
    let mut parts: Vec<String> = if scene {
        s.replace(['_', '.'], " ")
            .split('-')
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect()
    } else {
        s.split(" - ")
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect()
    };
    // drop trailing group/format words and a bare year part
    while let Some(last) = parts.last() {
        let l = last.trim();
        let is_year = l.len() == 4
            && l.chars().all(|c| c.is_ascii_digit())
            && (l.starts_with("19") || l.starts_with("20"));
        let words: Vec<&str> = l.split_whitespace().collect();
        if is_year {
            year = year.or(l.parse().ok());
            parts.pop();
        } else if parts.len() > 1 && !words.is_empty() && words.iter().all(|w| release_tag(w)) {
            parts.pop();
        } else {
            break;
        }
    }
    // a year inside the last part: "Album 2012"
    let strip_tags = |p: &str| -> String {
        p.split_whitespace()
            .filter(|w| !release_tag(w))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let parts: Vec<String> = parts
        .iter()
        .map(|p| strip_tags(p))
        .filter(|p| !p.is_empty())
        .collect();
    match parts.len() {
        0 => (None, name.trim().to_string(), year),
        1 => (None, parts[0].clone(), year),
        _ => (Some(parts[0].clone()), parts[1..].join(" - "), year),
    }
}

pub fn guess_from_path(path: &str) -> PathGuess {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let file = parts.last().copied().unwrap_or("");
    let (disc, track, mut title) = split_track_prefix(strip_ext(file));
    if title.is_empty() {
        title = strip_ext(file).to_string();
    }
    let n = parts.len();
    let mut album = (n >= 2).then(|| parts[n - 2].to_string());
    let mut artist = (n >= 3).then(|| parts[n - 3].to_string());
    // "Disc 2" / "CD2" folders sit between the album and the file
    let mut disc = disc;
    if let Some(a) = &album {
        let l = a.to_lowercase();
        let num = l
            .strip_prefix("disc")
            .or_else(|| l.strip_prefix("cd"))
            .map(|r| r.trim().trim_start_matches('_').trim());
        if let Some(d) = num.and_then(|r| r.parse::<u32>().ok()) {
            disc = disc.or(Some(d));
            album = (n >= 3).then(|| parts[n - 3].to_string());
            artist = (n >= 4).then(|| parts[n - 4].to_string());
        }
    }
    // a top-level "music" folder is a category, not an artist
    if artist.as_deref().is_some_and(generic_root) {
        artist = None;
    }
    // release folders ("Artist-Album-2012-GROUP") say both the artist and the album
    if let Some(a) = album.clone() {
        let (rel_artist, rel_title, _) = tidy_release(&a);
        if rel_title != a || rel_artist.is_some() {
            album = Some(rel_title);
            if artist.is_none() {
                artist = rel_artist;
            }
        }
    }
    // "Artist - Title" in the file name when no folders tell us the artist
    if artist.is_none() {
        if let Some((a, t)) = title.split_once(" - ") {
            artist = Some(a.trim().to_string());
            title = t.trim().to_string();
        }
    }
    PathGuess {
        artist,
        album,
        title,
        disc,
        track,
    }
}

/// Title and author of a book file name: "Author - Title", "Title (Author)", or just the title.
pub fn guess_book(path: &str) -> (String, Option<String>) {
    let file = path.rsplit('/').next().unwrap_or(path);
    let stem = strip_ext(file).replace('_', " ");
    let (author, title, _) = tidy_release(&stem);
    (title, author)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_fold_punctuation_and_case() {
        assert_eq!(match_key("AC/DC"), "ac dc");
        assert_eq!(match_key("  Guns N' Roses "), "guns n roses");
        assert_eq!(match_key("Sigur Rós"), "sigur rós");
        assert_eq!(match_key("!!!"), "");
        assert_eq!(sort_name("The Beatles"), "beatles");
        assert_eq!(sort_name("The"), "the");
    }

    #[test]
    fn scene_release_folders_are_tidied() {
        let g = guess_from_path("music/Rebstar-Bad_Karma-2012-ThePirateBay/01 Intro.mp3");
        assert_eq!(g.artist.as_deref(), Some("Rebstar"));
        assert_eq!(g.album.as_deref(), Some("Bad Karma"));
        // a real artist folder wins, and the album loses its tags
        let g = guess_from_path(
            "Fatboy Slim/Better Living Through Chemistry [FLAC] (1996)/02 Song.flac",
        );
        assert_eq!(g.artist.as_deref(), Some("Fatboy Slim"));
        assert_eq!(g.album.as_deref(), Some("Better Living Through Chemistry"));
        let (a, t, y) = tidy_release("Artist - Album (2012) [FLAC]");
        assert_eq!(
            (a.as_deref(), t.as_str(), y),
            (Some("Artist"), "Album", Some(2012))
        );
    }

    #[test]
    fn book_names_lose_tags() {
        let (t, a) = guess_book("Andy Weir - Project Hail Mary [Unabridged] (2021).m4b");
        assert_eq!(
            (t.as_str(), a.as_deref()),
            ("Project Hail Mary", Some("Andy Weir"))
        );
        let (t, a) = guess_book("Dune.epub");
        assert_eq!((t.as_str(), a), ("Dune", None));
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["10.jpg", "2.jpg", "1.jpg", "02b.jpg", "Cover.jpg"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["1.jpg", "2.jpg", "02b.jpg", "10.jpg", "Cover.jpg"]);
    }

    #[test]
    fn track_prefixes() {
        assert_eq!(
            split_track_prefix("01 - Song"),
            (None, Some(1), "Song".into())
        );
        assert_eq!(
            split_track_prefix("1-02 Song"),
            (Some(1), Some(2), "Song".into())
        );
        assert_eq!(
            split_track_prefix("12. Song"),
            (None, Some(12), "Song".into())
        );
        assert_eq!(split_track_prefix("1979"), (None, None, "1979".into()));
        assert_eq!(split_track_prefix("Song"), (None, None, "Song".into()));
    }

    #[test]
    fn path_guesses() {
        let g = guess_from_path("Pink Floyd/The Wall/CD2/03 - Hey You.flac");
        assert_eq!(
            (
                g.artist.as_deref(),
                g.album.as_deref(),
                g.title.as_str(),
                g.disc,
                g.track
            ),
            (
                Some("Pink Floyd"),
                Some("The Wall"),
                "Hey You",
                Some(2),
                Some(3)
            )
        );
        let g = guess_from_path("Artist/Album/01 Title.mp3");
        assert_eq!(
            (
                g.artist.as_deref(),
                g.album.as_deref(),
                g.title.as_str(),
                g.track
            ),
            (Some("Artist"), Some("Album"), "Title", Some(1))
        );
        let g = guess_from_path("Some Artist - Loose Song.mp3");
        assert_eq!(
            (g.artist.as_deref(), g.title.as_str()),
            (Some("Some Artist"), "Loose Song")
        );
    }

    #[test]
    fn book_names() {
        assert_eq!(
            guess_book("Fiction/Ursula Le Guin - The Dispossessed.epub"),
            ("The Dispossessed".into(), Some("Ursula Le Guin".into()))
        );
        assert_eq!(guess_book("x/Dune.pdf"), ("Dune".into(), None));
    }
}
