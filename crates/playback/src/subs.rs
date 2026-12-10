//! Sidecar subtitle files next to the media: `Movie (2020).en.srt`, `Movie (2020).forced.eng.ass`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidecarName {
    pub file: String,
    pub ext: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub forced: bool,
}

const EXTS: [&str; 4] = ["srt", "ass", "ssa", "vtt"];

/// (ISO 639-1, ISO 639-2/B, English name) of the languages Tachyon knows by name.
pub const LANGS: &[(&str, &str, &str)] = &[
    ("en", "eng", "English"),
    ("es", "spa", "Spanish"),
    ("fr", "fre", "French"),
    ("de", "ger", "German"),
    ("it", "ita", "Italian"),
    ("pt", "por", "Portuguese"),
    ("ja", "jpn", "Japanese"),
    ("ko", "kor", "Korean"),
    ("zh", "chi", "Chinese"),
    ("ru", "rus", "Russian"),
    ("nl", "dut", "Dutch"),
    ("sv", "swe", "Swedish"),
    ("pl", "pol", "Polish"),
    ("tr", "tur", "Turkish"),
    ("ar", "ara", "Arabic"),
    ("hi", "hin", "Hindi"),
    ("da", "dan", "Danish"),
    ("fi", "fin", "Finnish"),
    ("no", "nor", "Norwegian"),
    ("cs", "cze", "Czech"),
    ("el", "gre", "Greek"),
    ("he", "heb", "Hebrew"),
    ("hu", "hun", "Hungarian"),
    ("id", "ind", "Indonesian"),
    ("th", "tha", "Thai"),
    ("uk", "ukr", "Ukrainian"),
    ("vi", "vie", "Vietnamese"),
];

/// A token naming a language (any code or its English name) → `(two, three, name)`.
pub fn language_info(token: &str) -> Option<(&'static str, &'static str, &'static str)> {
    let three = language_code(token)?;
    LANGS.iter().find(|(_, t, _)| *t == three).copied()
}

/// A token naming a language → its three-letter code.
pub fn language_code(token: &str) -> Option<String> {
    let t = token.to_ascii_lowercase();
    let base = t.split(['-', '_']).next().unwrap_or(&t);
    LANGS
        .iter()
        .find(|(two, three, name)| {
            base == *two
                || base == *three
                || t == name.to_ascii_lowercase()
                || (base == "fra" && *three == "fre")
                || (base == "deu" && *three == "ger")
                || (base == "zho" && *three == "chi")
                || (base == "nld" && *three == "dut")
        })
        .map(|(_, three, _)| three.to_string())
}

/// Whether `candidate` is a subtitle sidecar of `media` (same base name), and what its name says.
pub fn parse_sidecar(media: &str, candidate: &str) -> Option<SidecarName> {
    let stem = media.rsplit_once('.').map(|(s, _)| s).unwrap_or(media);
    let (name, ext) = candidate.rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    if !EXTS.contains(&ext.as_str()) {
        return None;
    }
    if !name
        .to_ascii_lowercase()
        .starts_with(&stem.to_ascii_lowercase())
    {
        return None;
    }
    let rest = &name[stem.len()..];
    if !rest.is_empty()
        && !rest.starts_with('.')
        && !rest.starts_with('_')
        && !rest.starts_with(' ')
    {
        return None; // "Movie 2" is not a subtitle of "Movie"
    }
    let (mut language, mut forced, mut title) = (None, false, vec![]);
    for tok in rest.split(['.', '_', ' ']).filter(|t| !t.is_empty()) {
        let l = tok.to_ascii_lowercase();
        match l.as_str() {
            "forced" => forced = true,
            "sdh" | "cc" | "hi" => title.push(tok.to_ascii_uppercase()),
            "default" => {}
            _ => match language_code(tok) {
                Some(c) if language.is_none() => language = Some(c),
                _ => title.push(tok.to_string()),
            },
        }
    }
    if forced {
        title.insert(0, "Forced".into());
    }
    Some(SidecarName {
        file: candidate.to_string(),
        ext,
        language,
        title: (!title.is_empty()).then(|| title.join(" ")),
        forced,
    })
}

/// All sidecars of `media` among the names in its folder, in a stable order.
pub fn find_sidecars(media: &str, names: &[String]) -> Vec<SidecarName> {
    let mut v: Vec<SidecarName> = names
        .iter()
        .filter_map(|n| parse_sidecar(media, n))
        .collect();
    v.sort_by(|a, b| a.file.cmp(&b.file));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        let m = "Movie (2020).mkv";
        let s = parse_sidecar(m, "Movie (2020).en.srt").unwrap();
        assert_eq!(
            (s.language.as_deref(), s.ext.as_str(), s.forced),
            (Some("eng"), "srt", false)
        );
        let s = parse_sidecar(m, "Movie (2020).forced.fre.ass").unwrap();
        assert_eq!(
            (s.language.as_deref(), s.forced, s.title.as_deref()),
            (Some("fre"), true, Some("Forced"))
        );
        let s = parse_sidecar(m, "Movie (2020).srt").unwrap();
        assert_eq!(s.language, None);
        let s = parse_sidecar(m, "Movie (2020).English.SDH.vtt").unwrap();
        assert_eq!(
            (s.language.as_deref(), s.title.as_deref()),
            (Some("eng"), Some("SDH"))
        );
        let s = parse_sidecar(m, "movie (2020).pt-BR.srt").unwrap();
        assert_eq!(s.language.as_deref(), Some("por"));
        assert!(
            parse_sidecar(m, "Movie (2020) Extras.srt").is_none()
                || parse_sidecar(m, "Movie (2020) Extras.srt")
                    .unwrap()
                    .title
                    .is_some()
        );
        assert!(parse_sidecar(m, "Movie (2020)2.srt").is_none());
        assert!(parse_sidecar(m, "Other.en.srt").is_none());
        assert!(parse_sidecar(m, "Movie (2020).nfo").is_none());
        assert!(parse_sidecar(m, "Movie (2020).mkv").is_none());
    }

    #[test]
    fn finds_in_a_folder() {
        let names: Vec<String> = [
            "S01E01.mkv",
            "S01E01.en.srt",
            "S01E01.es.srt",
            "S01E02.mkv",
            "S01E02.en.srt",
            "poster.jpg",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let f = find_sidecars("S01E01.mkv", &names);
        assert_eq!(
            f.iter().map(|s| s.file.as_str()).collect::<Vec<_>>(),
            vec!["S01E01.en.srt", "S01E01.es.srt"]
        );
    }
}
