//! The cheap language signals of a file that cost nothing to read: the tags in its release name,
//! folder hints (`kdrama/`, `cdrama/`, `anime/`), and what TMDB says about the title (original
//! language, spoken languages, origin country). Nothing here touches a file or a source; the
//! verdict order built on top of it lives in `langhide`.

use crate::languages::norm;

/// Where a verdict came from, most trusted first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Signal {
    /// Probed audio tracks.
    Audio,
    /// A tag in the file or folder name (GERMAN, iTALiAN, VFF, MULTi ...).
    Release,
    /// A folder such as `kdrama/`.
    Folder,
    /// TMDB's original language.
    Tmdb,
    /// TMDB's origin country (when it names no original language).
    Country,
    /// Inferred from the other episodes of the season.
    Season,
    /// Inferred from the other episodes of the show.
    Show,
    /// Someone marked the copy as the wrong language.
    Manual,
}

impl Signal {
    pub fn as_str(self) -> &'static str {
        match self {
            Signal::Audio => "audio",
            Signal::Release => "release",
            Signal::Folder => "folder",
            Signal::Tmdb => "tmdb",
            Signal::Country => "country",
            Signal::Season => "season",
            Signal::Show => "show",
            Signal::Manual => "manual",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        [
            Signal::Audio,
            Signal::Release,
            Signal::Folder,
            Signal::Tmdb,
            Signal::Country,
            Signal::Season,
            Signal::Show,
            Signal::Manual,
        ]
        .into_iter()
        .find(|x| x.as_str() == s)
    }

    /// Whether this signal came from the file itself (what show-level inference is built on).
    pub fn is_evidence(self) -> bool {
        matches!(
            self,
            Signal::Audio | Signal::Release | Signal::Folder | Signal::Manual
        )
    }
}

/// Why a title is still undecided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// Never probed, no tag, no folder hint, nothing from TMDB.
    NoSignal,
    /// Probed, but the audio tracks carry no language and nothing else says.
    UnlabelledTracks,
    /// MULTi / dual audio of a title whose original isn't wanted: English isn't proven.
    MultiUnproven,
    /// DUBBED without saying into which language.
    DubbedUnnamed,
    /// The title speaks several languages (wanted and not), so an untagged file could be either.
    MixedLanguages,
}

impl Why {
    pub fn as_str(self) -> &'static str {
        match self {
            Why::NoSignal => "noSignal",
            Why::UnlabelledTracks => "unlabelledTracks",
            Why::MultiUnproven => "multiUnproven",
            Why::DubbedUnnamed => "dubbedUnnamed",
            Why::MixedLanguages => "mixedLanguages",
        }
    }

    pub const ALL: [Why; 5] = [
        Why::NoSignal,
        Why::UnlabelledTracks,
        Why::MultiUnproven,
        Why::DubbedUnnamed,
        Why::MixedLanguages,
    ];
}

/// What one copy's name and folders say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameSignals {
    /// Audio languages named in the release name (ISO 639-1; `nordic` stands for the group).
    pub langs: Vec<String>,
    /// MULTi or dual audio.
    pub multi: bool,
    pub dubbed: bool,
    /// VOSTFR / SUBBED / "English subtitles": the audio is the original.
    pub subbed: bool,
    /// Languages implied by folders (`kdrama/` is Korean; `asiandrama/` is `asian`).
    pub folder_langs: Vec<String>,
    /// A folder says this is anime.
    pub anime_folder: bool,
}

/// Reads the tags and folders of a path relative to its source.
pub fn name_signals(path: &str) -> NameSignals {
    let r = tachyon_release_parser::parse(path);
    let mut s = NameSignals {
        multi: r.dual_audio || r.languages.iter().any(|l| l == "multi"),
        dubbed: r.dubbed,
        subbed: r.subbed,
        ..NameSignals::default()
    };
    s.langs = r.languages.into_iter().filter(|l| l != "multi").collect();
    let dirs: Vec<&str> = path.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    for d in dirs.iter().take(dirs.len().saturating_sub(1)) {
        let compact: String = d
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_lowercase();
        if matches!(compact.as_str(), "anime" | "animes") {
            s.anime_folder = true;
        } else if let Some(l) = folder_language(&compact) {
            if !s.folder_langs.iter().any(|x| x == l) {
                s.folder_langs.push(l.to_string());
            }
        }
    }
    s
}

/// A folder name (letters and digits only, lower case) that names a language.
fn folder_language(c: &str) -> Option<&'static str> {
    Some(match c {
        "kdrama" | "kdramas" | "koreandrama" | "koreandramas" | "korean" | "koreanmovies"
        | "koreanshows" | "koreanfilms" => "ko",
        "jdrama" | "jdramas" | "japanesedrama" | "japanesedramas" | "japanese"
        | "japanesemovies" | "japanesefilms" => "ja",
        "cdrama" | "cdramas" | "tdrama" | "chinesedrama" | "chinesedramas" | "chinese"
        | "chinesemovies" | "chinesefilms" => "zh",
        "thaidrama" | "thaidramas" | "thai" => "th",
        "bollywood" | "hindi" | "hindimovies" => "hi",
        "asiandrama" | "asiandramas" | "asian" | "asianmovies" | "asiancinema" => "asian",
        "german" | "germanmovies" => "de",
        "french" | "frenchmovies" => "fr",
        "italian" | "italianmovies" => "it",
        "spanish" | "spanishmovies" => "es",
        "russian" | "russianmovies" => "ru",
        "polish" | "polishmovies" => "pl",
        "turkish" | "turkishdrama" | "turkishdramas" => "tr",
        "english" => "en",
        _ => return None,
    })
}

/// The language a country's productions are in, when it has one dominant language.
pub fn country_language(c: &str) -> Option<&'static str> {
    Some(match c.to_ascii_uppercase().as_str() {
        "US" | "GB" | "AU" | "IE" | "NZ" => "en",
        "KR" => "ko",
        "JP" => "ja",
        "CN" | "TW" | "HK" => "zh",
        "FR" => "fr",
        "DE" | "AT" => "de",
        "IT" => "it",
        "ES" | "MX" | "AR" | "CO" | "CL" | "PE" => "es",
        "BR" | "PT" => "pt",
        "RU" => "ru",
        "TR" => "tr",
        "TH" => "th",
        "PL" => "pl",
        "SE" => "sv",
        "DK" => "da",
        "NO" => "no",
        "FI" => "fi",
        "NL" => "nl",
        "CZ" => "cs",
        "HU" => "hu",
        "GR" => "el",
        "IL" => "he",
        "UA" => "uk",
        "ID" => "id",
        "VN" => "vi",
        "RO" => "ro",
        _ => return None,
    })
}

/// The one language all of `countries` speak; `None` when there are none, one is unknown to us
/// or they disagree (a US/France co-production).
pub fn countries_language(countries: &[String]) -> Option<String> {
    let mut found: Option<&str> = None;
    for c in countries {
        let l = country_language(c)?;
        if found.is_some_and(|f| f != l) {
            return None;
        }
        found = Some(l);
    }
    found.map(str::to_owned)
}

/// A language code (or one of our pseudo-languages) as shown to the owner.
pub fn display_name(code: &str) -> String {
    match code {
        "asian" => "Asian".into(),
        "nordic" => "Nordic".into(),
        "ta" => "Tamil".into(),
        "te" => "Telugu".into(),
        c => {
            let n = crate::languages::lang_name(c);
            if n == c {
                let mut ch = c.chars();
                ch.next()
                    .map(|f| f.to_uppercase().collect::<String>() + ch.as_str())
                    .unwrap_or_default()
            } else {
                n
            }
        }
    }
}

/// `code` as a language to compare with the wanted ones (`None` when it says nothing).
pub fn code_of(s: &str) -> Option<String> {
    norm(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strs(v: &[String]) -> Vec<&str> {
        v.iter().map(String::as_str).collect()
    }

    #[test]
    fn release_tags_and_flags() {
        let s = name_signals("Movies/Film (2019)/Film.2019.iTALiAN.1080p.BluRay.x264-GRP.mkv");
        assert_eq!(strs(&s.langs), ["it"]);
        assert!(!s.multi && !s.dubbed && !s.subbed);
        let s = name_signals("Film.2019.MULTi.VFF.1080p.WEB.x264-GRP.mkv");
        assert!(s.multi);
        assert_eq!(strs(&s.langs), ["fr"]);
        assert!(name_signals("Show.S01E01.1080p.Dual.Audio.BluRay-GRP.mkv").multi);
        assert!(name_signals("Film.2019.VOSTFR.1080p.WEB.x264-GRP.mkv").subbed);
        assert!(name_signals("Film.2019.DUBBED.1080p.WEB.x264-GRP.mkv").dubbed);
        assert!(name_signals("Film.2019.1080p.BluRay.English.Subtitles.x264-GRP.mkv").subbed);
        assert!(name_signals("/m/Plain Name.mkv").langs.is_empty());
    }

    #[test]
    fn folder_hints() {
        let s = name_signals("Shows/KDrama/My Show/Season 1/My.Show.S01E01.1080p.WEB.mkv");
        assert_eq!(strs(&s.folder_langs), ["ko"]);
        assert!(!s.anime_folder);
        assert_eq!(
            strs(&name_signals("TV/C-Drama/Show/e1.mkv").folder_langs),
            ["zh"]
        );
        assert_eq!(
            strs(&name_signals("TV/AsianDrama/Show/e1.mkv").folder_langs),
            ["asian"]
        );
        assert!(name_signals("Media/Anime/Show/e1.mkv").anime_folder);
        // The file's own name is not a folder.
        assert!(name_signals("Shows/kdrama.mkv").folder_langs.is_empty());
        assert!(name_signals("Shows/My Show/e1.mkv").folder_langs.is_empty());
    }

    #[test]
    fn countries() {
        assert_eq!(countries_language(&["KR".into()]).as_deref(), Some("ko"));
        assert_eq!(
            countries_language(&["US".into(), "GB".into()]).as_deref(),
            Some("en")
        );
        assert_eq!(
            countries_language(&["US".into(), "FR".into()]),
            None,
            "a co-production could be either"
        );
        assert_eq!(
            countries_language(&["US".into(), "IN".into()]),
            None,
            "India has no single language"
        );
        assert_eq!(countries_language(&[]), None);
    }

    #[test]
    fn signal_names_round_trip() {
        for s in [
            Signal::Audio,
            Signal::Release,
            Signal::Folder,
            Signal::Tmdb,
            Signal::Country,
            Signal::Season,
            Signal::Show,
        ] {
            assert_eq!(Signal::parse(s.as_str()), Some(s));
        }
        assert!(
            Signal::Audio < Signal::Release
                && Signal::Release < Signal::Folder
                && Signal::Folder < Signal::Tmdb
                && Signal::Tmdb < Signal::Country
        );
        assert!(
            Signal::Folder.is_evidence()
                && !Signal::Tmdb.is_evidence()
                && !Signal::Show.is_evidence()
        );
        assert_eq!(display_name("de"), "German");
        assert_eq!(display_name("nordic"), "Nordic");
        assert_eq!(display_name("xx"), "Xx");
    }
}
