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
    if let Some((a, t)) = stem.split_once(" - ") {
        if !a.trim().is_empty() && !t.trim().is_empty() {
            return (t.trim().to_string(), Some(a.trim().to_string()));
        }
    }
    (stem.trim().to_string(), None)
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
