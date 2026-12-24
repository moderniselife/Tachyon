//! Picking a release for a request: reading a release name (title, year, season, episode,
//! resolution, junk markers) and scoring candidates against what was asked for. Pure, so the
//! choices can be tested without an indexer.

use serde::{Deserialize, Serialize};

/// One indexer result, whatever the indexer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub title: String,
    pub size: u64,
    pub seeders: u32,
    /// A magnet link (or one built from the info hash).
    pub magnet: Option<String>,
    /// A .torrent URL, for download clients that can fetch one.
    pub link: Option<String>,
    pub indexer: Option<String>,
    /// `seeders` was checked with public trackers just now (or can't be): not the indexer's claim.
    #[serde(skip)]
    pub checked: bool,
    /// The private tracker it is from (`trackers::Tracker::id`), which has to be asked for the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracker: Option<String>,
    /// Only for when nothing else fits: downloading it costs ratio and disk space.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub last: bool,
    /// Downloading it doesn't count against the ratio.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub freeleech: bool,
    /// What the tracker says it has to be seeded for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub need: Option<crate::trackers::Need>,
}

/// What a request wants from a release.
#[derive(Debug, Clone, PartialEq)]
pub enum Want {
    Movie {
        title: String,
        alt: Vec<String>,
        year: Option<i32>,
    },
    /// A whole season (pack).
    Season {
        title: String,
        alt: Vec<String>,
        season: i32,
    },
    Episode {
        title: String,
        alt: Vec<String>,
        season: i32,
        episode: i32,
    },
    /// One episode of a show released by air date rather than number (talk and news shows:
    /// "The.Late.Show.with.Stephen.Colbert.2025.12.16.Guest.1080p.WEB").
    Dated {
        title: String,
        alt: Vec<String>,
        date: chrono::NaiveDate,
    },
}

/// Quality preferences (admin settings).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Quality {
    /// Preferred height: 2160, 1080, 720, or 0 for no preference.
    pub resolution: u32,
    /// Largest movie, in GB (0 = no limit).
    pub max_movie_gb: f64,
    /// Largest episode (a pack may be this times its episode count), in GB (0 = no limit).
    pub max_episode_gb: f64,
    /// Fewest seeders worth relying on. A release with fewer is only taken when nothing better
    /// can be found, and a season is put together from its episodes before a pack like that.
    pub min_seeders: u32,
    /// Extra words that rule a release out (matched as whole words, any case).
    pub exclude: Vec<String>,
}

impl Default for Quality {
    fn default() -> Self {
        Self {
            resolution: 1080,
            max_movie_gb: 30.0,
            max_episode_gb: 6.0,
            min_seeders: 3,
            exclude: Vec::new(),
        }
    }
}

/// Lowercased words of a name, split on anything that isn't a letter or digit.
pub fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        // Apostrophes vanish inside words ("Grey's" -> "greys").
        if c == '\'' || c == '’' {
            continue;
        }
        if c.is_alphanumeric() {
            cur.extend(c.to_lowercase());
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Words that mark a bad source: cams, telesyncs, screeners, and the like.
const JUNK: &[&str] = &[
    "cam",
    "camrip",
    "hdcam",
    "ts",
    "telesync",
    "hdts",
    "tsrip",
    "tc",
    "telecine",
    "hdtc",
    "scr",
    "screener",
    "dvdscr",
    "bdscr",
    "workprint",
    "wp",
    "sample",
    "trailer",
    "hc",
    "korsub",
    "hardsub",
    "hardcoded",
];

/// The height a release name claims, if any.
pub fn resolution(w: &[String]) -> Option<u32> {
    w.iter().find_map(|x| match x.as_str() {
        "2160p" | "4k" | "uhd" => Some(2160),
        "1080p" | "1080i" => Some(1080),
        "720p" => Some(720),
        "576p" | "480p" | "sd" | "dvdrip" => Some(480),
        _ => None,
    })
}

/// `s01`, `s01e02`, `s01e02e03` → (season, first episode).
fn season_episode(word: &str) -> Option<(i32, Option<i32>)> {
    let rest = word.strip_prefix('s')?;
    let (s, rest) = rest.split_at(
        rest.find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len()),
    );
    let season: i32 = s.parse().ok().filter(|_| !s.is_empty() && s.len() <= 3)?;
    if rest.is_empty() {
        return Some((season, None));
    }
    let e = rest.strip_prefix('e')?;
    let digits: String = e.chars().take_while(char::is_ascii_digit).collect();
    let episode: i32 = digits.parse().ok()?;
    Some((season, Some(episode)))
}

/// Does the release name start with this title (as words)?
fn starts_with_title(w: &[String], title: &str) -> Option<usize> {
    let t = words(&title.replace('&', " and "));
    let t2 = words(title);
    for t in [t, t2] {
        if !t.is_empty() && w.len() >= t.len() && w[..t.len()] == t[..] {
            return Some(t.len());
        }
        // "The Office" may be released as "Office"; leading articles are optional.
        if t.len() > 1
            && matches!(t[0].as_str(), "the" | "a" | "an")
            && w.len() >= t.len() - 1
            && w[..t.len() - 1] == t[1..]
        {
            return Some(t.len() - 1);
        }
        // "... the 36 Crazy Fist" is released as "... the 36 Crazy Fists". Only in longer titles:
        // "King" and "Kings" are different films.
        if let Some((last, first)) = t.split_last().filter(|(_, f)| f.len() >= 2) {
            if w.len() >= t.len()
                && w[..first.len()] == *first
                && last.len() >= 4
                && (w[first.len()] == format!("{last}s") || *last == format!("{}s", w[first.len()]))
            {
                return Some(t.len());
            }
        }
    }
    None
}

/// The same release however an indexer writes it: letters and digits only, without the tags of the
/// site it was listed on ("... x265-MeGusta [eztv]").
pub fn release_key(name: &str) -> String {
    let mut n = name.trim();
    while let Some(i) = n.ends_with(']').then(|| n.rfind('[')).flatten() {
        if i == 0 {
            break;
        }
        n = n[..i].trim_end();
    }
    n.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// A month's number from its name or abbreviation ("dec", "december", "sept").
fn month_number(w: &str) -> Option<u32> {
    const NAMES: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let w = if w.len() > 3 { &w[..3] } else { w };
    NAMES.iter().position(|m| *m == w).map(|i| i as u32 + 1)
}

/// Do the words after a title start with this air date, in any of the ways releases write it?
fn dated_fits(after: &[String], date: chrono::NaiveDate) -> bool {
    use chrono::Datelike;
    let num = |i: usize| after.get(i).and_then(|x| x.parse::<u32>().ok());
    let on =
        |y: u32, m: u32, d: u32| y as i32 == date.year() && m == date.month() && d == date.day();
    // "2025 12 16" / "16 12 2025"
    match (num(0), num(1), num(2)) {
        (Some(a), Some(b), Some(c)) if after[0].len() == 4 && on(a, b, c) => return true,
        (Some(a), Some(b), Some(c)) if after[2].len() == 4 && on(c, b, a) => return true,
        _ => {}
    }
    // "20251216"
    if let (Some(first), true) = (after.first(), after.first().is_some_and(|x| x.len() == 8)) {
        if let Ok(n) = first.parse::<u32>() {
            return on(n / 10000, n / 100 % 100, n % 100);
        }
    }
    // "16 Dec 2025" / "Dec 16 2025" ("16th" counts as 16)
    let day = |i: usize| {
        after.get(i).and_then(|x| {
            x.trim_end_matches(|c: char| c.is_ascii_alphabetic())
                .parse::<u32>()
                .ok()
        })
    };
    let year = num(2);
    match (day(0), after.get(1).and_then(|x| month_number(x)), year) {
        (Some(d), Some(m), Some(y)) if on(y, m, d) => return true,
        _ => {}
    }
    matches!(
        (after.first().and_then(|x| month_number(x)), day(1), year),
        (Some(m), Some(d), Some(y)) if on(y, m, d)
    )
}

/// Why a release doesn't fit, or None when it does.
pub fn reject(r: &Release, want: &Want, q: &Quality) -> Option<&'static str> {
    let w = words(&r.title);
    if w.iter().any(|x| JUNK.contains(&x.as_str())) {
        return Some("cam, screener or sample");
    }
    let excluded: Vec<Vec<String>> = q
        .exclude
        .iter()
        .map(|e| words(e))
        .filter(|e| !e.is_empty())
        .collect();
    if excluded
        .iter()
        .any(|e| w.windows(e.len()).any(|win| win == &e[..]))
    {
        return Some("has an excluded word");
    }
    if r.magnet.is_none() && r.link.is_none() {
        return Some("no magnet or link");
    }
    let gb = r.size as f64 / 1e9;
    let (title, alt) = match want {
        Want::Movie { title, alt, .. }
        | Want::Season { title, alt, .. }
        | Want::Episode { title, alt, .. }
        | Want::Dated { title, alt, .. } => (title, alt),
    };
    let Some(n) = std::iter::once(title)
        .chain(alt.iter())
        .find_map(|t| starts_with_title(&w, t))
    else {
        return Some("a different title");
    };
    let after = &w[n..];
    match want {
        Want::Movie { year, .. } => {
            // The year should come right after the title (allowing one year either way: TMDB and
            // release groups disagree about festival and regional dates).
            if let Some(y) = year {
                let next: Option<i32> = after
                    .first()
                    .and_then(|x| x.parse().ok())
                    .filter(|n| (1880..2100).contains(n));
                match next {
                    Some(n) if (n - y).abs() <= 1 => {}
                    Some(_) => return Some("a different year"),
                    None => return Some("no year after the title"),
                }
            }
            if after.iter().any(|x| season_episode(x).is_some()) {
                return Some("a TV release");
            }
            if r.size > 0 && gb < 0.3 {
                return Some("too small");
            }
            if q.max_movie_gb > 0.0 && gb > q.max_movie_gb {
                return Some("too large");
            }
        }
        Want::Season { season, .. } => {
            // Allow a year between the title and S01 ("Doctor Who 2005 S01").
            let rest: &[String] = if after
                .first()
                .is_some_and(|x| x.len() == 4 && x.parse::<i32>().is_ok())
            {
                &after[1..]
            } else {
                after
            };
            let pack = match rest.first().and_then(|x| season_episode(x)) {
                Some((s, None)) => s == *season,
                _ => {
                    rest.len() >= 2
                        && rest[0] == "season"
                        && rest[1].parse::<i32>().ok() == Some(*season)
                }
            };
            if !pack {
                return Some("not that season's pack");
            }
            // A pack of several seasons (S01-S03) is a different request.
            if rest.get(1).and_then(|x| season_episode(x)).is_some() {
                return Some("a multi-season pack");
            }
            if q.max_episode_gb > 0.0 && gb > q.max_episode_gb * 30.0 {
                return Some("too large");
            }
        }
        Want::Episode {
            season, episode, ..
        } => {
            let rest: &[String] = if after
                .first()
                .is_some_and(|x| x.len() == 4 && x.parse::<i32>().is_ok())
            {
                &after[1..]
            } else {
                after
            };
            if rest.first().and_then(|x| season_episode(x)) != Some((*season, Some(*episode))) {
                return Some("not that episode");
            }
            if q.max_episode_gb > 0.0 && gb > q.max_episode_gb {
                return Some("too large");
            }
        }
        Want::Dated { date, .. } => {
            // The air date right after the title (and an optional country tag: "... Colbert US
            // 2025 12 16"): numbers year first ("2025 12 16") or last ("16 12 2025"), all in
            // one ("20251216"), or with the month spelled out ("16 Dec 2025", "Dec 16 2025").
            let after: &[String] = match after.first().map(String::as_str) {
                Some("us" | "uk" | "au" | "nz" | "ca") => &after[1..],
                _ => after,
            };
            let fits = dated_fits(after, *date);
            if !fits {
                return Some("not that day's episode");
            }
            if q.max_episode_gb > 0.0 && gb > q.max_episode_gb {
                return Some("too large");
            }
        }
    }
    None
}

/// Higher is better. Only meaningful for releases `reject` lets through.
pub fn score(r: &Release, q: &Quality) -> i64 {
    let w = words(&r.title);
    let res = resolution(&w);
    let mut s: i64 = match (q.resolution, res) {
        (0, Some(h)) => h as i64 / 20,
        (0, None) => 20,
        (want, Some(h)) if h == want => 100,
        (want, Some(h)) if h < want => 70 - ((want - h) as i64 / 40),
        (_, Some(_)) => 40,
        (_, None) => 15,
    };
    // Seeders matter a lot up to a point: a cached debrid torrent needs only to exist.
    s += (((r.seeders as f64 + 1.0).ln() * 8.0) as i64).min(40);
    if r.seeders == 0 {
        // Nobody to download it from: below everything that has someone, whatever its quality or
        // language, and only tried when there is nothing else.
        s -= 20_000;
    } else if r.seeders < q.min_seeders {
        s -= 45;
    }
    if w.iter().any(|x| x == "proper" || x == "repack") {
        s += 5;
    }
    if r.freeleech {
        s += 10;
    }
    // Below anything else that fits, whatever it scores
    if r.last {
        s -= 10_000;
    }
    // Remuxes and full discs are huge for little gain when streaming.
    if w.iter().any(|x| x == "remux" || x == "bdmv" || x == "iso") {
        s -= 25;
    }
    s
}

/// The best fitting release, with how many were ruled out and the most common reason.
pub fn pick<'a>(
    rs: &'a [Release],
    want: &Want,
    q: &Quality,
    skip: &[String],
) -> (Option<&'a Release>, Option<String>) {
    pick_with(rs, want, q, skip, None)
}

/// What a language-aware search needs: the audio languages wanted (ISO 639-1) and the title's
/// original language, whose audio is also fine.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LangPref {
    pub preferred: Vec<String>,
    pub original: Option<String>,
}

/// How a release name's language tags sit with the preferred languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LangFit {
    /// Tagged with a preferred language (ENGLISH, ENG, EN).
    Preferred,
    /// MULTi or dual audio.
    Multi,
    /// No language tag at all (usually the original audio).
    Neutral,
    Reject(&'static str),
}

/// Language tags in release names, as ISO 639-1.
const LANG_TAGS: &[(&str, &str)] = &[
    ("english", "en"),
    ("eng", "en"),
    ("en", "en"),
    ("german", "de"),
    ("deutsch", "de"),
    ("ger", "de"),
    ("french", "fr"),
    ("truefrench", "fr"),
    ("vff", "fr"),
    ("vfq", "fr"),
    ("vfi", "fr"),
    ("vf2", "fr"),
    ("italian", "it"),
    ("ita", "it"),
    ("spanish", "es"),
    ("castellano", "es"),
    ("latino", "es"),
    ("esp", "es"),
    ("portuguese", "pt"),
    ("dublado", "pt"),
    ("russian", "ru"),
    ("rus", "ru"),
    ("hindi", "hi"),
    ("polish", "pl"),
    ("lektor", "pl"),
    ("dutch", "nl"),
    ("swedish", "sv"),
    ("turkish", "tr"),
    ("japanese", "ja"),
    ("korean", "ko"),
    ("chinese", "zh"),
    ("thai", "th"),
    ("czech", "cs"),
    ("hungarian", "hu"),
];

/// Judges the words after the title in a release name. A name tagged only with languages that
/// are neither preferred nor the original one is rejected; MULTi and dual audio pass; an
/// untagged name is neutral. A bare DUBBED (no language named) is rejected unless an English tag
/// comes with it.
pub fn lang_fit(after: &[String], pref: &LangPref) -> LangFit {
    let tag = |w: &String| LANG_TAGS.iter().find(|(t, _)| t == w).map(|(_, c)| *c);
    let subs = |w: Option<&String>| {
        w.is_some_and(|w| {
            matches!(
                w.as_str(),
                "sub" | "subs" | "subbed" | "subtitle" | "subtitles"
            )
        })
    };
    // "Eng.Sub" is subtitles, not audio. In "ITA ENG SUB ITA" the subtitles are the second ITA.
    let subtitle = |i: usize| subs(after.get(i + 1)) && after.get(i + 2).and_then(tag).is_none();
    let tags: Vec<&str> = after
        .iter()
        .enumerate()
        .filter(|(i, _)| !subtitle(*i))
        .filter_map(|(_, w)| tag(w))
        .collect();
    let wanted = tags.iter().any(|c| pref.preferred.iter().any(|p| p == c));
    let multi = after
        .iter()
        .enumerate()
        .any(|(i, w)| (w == "multi" && !subs(after.get(i + 1))) || w == "dual" || w == "multilang");
    if wanted {
        return LangFit::Preferred;
    }
    if multi {
        return LangFit::Multi;
    }
    if let Some(c) = tags.iter().find(|c| pref.original.as_deref() != Some(**c)) {
        return LangFit::Reject(match *c {
            "de" => "only German audio",
            "fr" => "only French audio",
            "it" => "only Italian audio",
            "es" => "only Spanish audio",
            "pt" => "only Portuguese audio",
            "ru" => "only Russian audio",
            _ => "only another language's audio",
        });
    }
    if after.iter().any(|w| w == "dubbed" || w == "dub")
        && pref.original.as_deref().is_none_or(|o| !tags.contains(&o))
    {
        return LangFit::Reject("dubbed into an unknown language");
    }
    LangFit::Neutral
}

fn title_len(w: &[String], want: &Want) -> usize {
    let (title, alt) = match want {
        Want::Movie { title, alt, .. }
        | Want::Season { title, alt, .. }
        | Want::Episode { title, alt, .. }
        | Want::Dated { title, alt, .. } => (title, alt),
    };
    std::iter::once(title)
        .chain(alt.iter())
        .find_map(|t| starts_with_title(w, t))
        .unwrap_or(0)
}

/// The languages a writing system is used for (ISO 639-1), by a letter of it.
fn script_langs(c: char) -> Option<&'static [&'static str]> {
    Some(match c as u32 {
        0x3040..=0x30FF => &["ja"],
        0x4E00..=0x9FFF | 0x3400..=0x4DBF => &["zh", "ja"],
        0xAC00..=0xD7AF | 0x1100..=0x11FF => &["ko"],
        0x0400..=0x04FF => &["ru", "uk", "bg", "sr", "be", "kk", "mk"],
        0x0600..=0x06FF => &["ar", "fa", "ur"],
        0x0E00..=0x0E7F => &["th"],
        0x0900..=0x097F => &["hi", "mr", "ne"],
        0x0590..=0x05FF => &["he"],
        0x0370..=0x03FF => &["el"],
        _ => return None,
    })
}

/// A release named partly in a script none of the wanted languages (nor the title's original
/// language) is written in: why to pass it over.
pub fn foreign_script(name: &str, l: &LangPref) -> Option<&'static str> {
    let fits = |langs: &[&str]| {
        langs
            .iter()
            .any(|x| l.preferred.iter().any(|p| p == x) || l.original.as_deref() == Some(*x))
    };
    name.chars()
        .filter(|c| c.is_alphabetic())
        .filter_map(script_langs)
        .any(|langs| !fits(langs))
        .then_some("named in another language's script")
}

/// `pick`, and with `lang` set also rules out releases in the wrong language and prefers ones
/// that say they have the right one.
pub fn pick_with<'a>(
    rs: &'a [Release],
    want: &Want,
    q: &Quality,
    skip: &[String],
    lang: Option<&LangPref>,
) -> (Option<&'a Release>, Option<String>) {
    pick_from(rs, want, q, skip, lang, 0)
}

/// Whether a release says it has one of the wanted languages (or several).
pub fn says_language(r: &Release, want: &Want, l: &LangPref) -> bool {
    let w = words(&r.title);
    matches!(
        lang_fit(&w[title_len(&w, want).min(w.len())..], l),
        LangFit::Preferred | LangFit::Multi
    )
}

/// Where the best fitting releases are in the list, best first, `n` at most.
pub fn top(
    rs: &[Release],
    want: &Want,
    q: &Quality,
    skip: &[String],
    lang: Option<&LangPref>,
    n: usize,
) -> Vec<usize> {
    let mut skip = skip.to_vec();
    let mut out = Vec::new();
    while out.len() < n {
        let Some(best) = pick_with(rs, want, q, &skip, lang).0 else {
            break;
        };
        out.extend(rs.iter().position(|r| std::ptr::eq(r, best)));
        skip.push(best.title.clone());
    }
    out
}

/// The best fitting release with enough seeders to rely on.
pub fn pick_healthy<'a>(
    rs: &'a [Release],
    want: &Want,
    q: &Quality,
    skip: &[String],
    lang: Option<&LangPref>,
) -> Option<&'a Release> {
    pick_from(rs, want, q, skip, lang, q.min_seeders).0
}

fn pick_from<'a>(
    rs: &'a [Release],
    want: &Want,
    q: &Quality,
    skip: &[String],
    lang: Option<&LangPref>,
    floor: u32,
) -> (Option<&'a Release>, Option<String>) {
    let mut reasons: std::collections::HashMap<&'static str, usize> = Default::default();
    let mut best: Option<(&Release, i64)> = None;
    let skip: std::collections::HashSet<String> = skip.iter().map(|s| release_key(s)).collect();
    for r in rs {
        if skip.contains(&release_key(&r.title)) {
            *reasons.entry("tried already").or_default() += 1;
            continue;
        }
        if let Some(why) = reject(r, want, q) {
            *reasons.entry(why).or_default() += 1;
            continue;
        }
        if r.seeders < floor {
            *reasons.entry("too few seeders").or_default() += 1;
            continue;
        }
        let mut sc = score(r, q);
        if let Some(l) = lang {
            let w = words(&r.title);
            match lang_fit(&w[title_len(&w, want).min(w.len())..], l) {
                LangFit::Reject(why) => {
                    *reasons.entry(why).or_default() += 1;
                    continue;
                }
                LangFit::Preferred => sc += 300,
                LangFit::Multi => sc += 100,
                LangFit::Neutral => {
                    // named in another script ("傲慢与偏见 Pride and Prejudice"): almost always
                    // that language's dub, unless it says otherwise
                    if let Some(why) = foreign_script(&r.title, l) {
                        *reasons.entry(why).or_default() += 1;
                        continue;
                    }
                }
            }
        }
        if best.is_none_or(|(_, b)| sc > b) {
            best = Some((r, sc));
        }
    }
    match best {
        Some((r, _)) => (Some(r), None),
        None if rs.is_empty() => (None, Some("the indexer found nothing".into())),
        None => {
            let mut v: Vec<_> = reasons.into_iter().collect();
            v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
            let top = v
                .first()
                .map(|(why, n)| {
                    format!(
                        "{} result{} found, none fit ({n} {why})",
                        rs.len(),
                        if rs.len() == 1 { "" } else { "s" }
                    )
                })
                .unwrap_or_default();
            (None, Some(top))
        }
    }
}

/// A magnet link from an info hash.
pub fn magnet_from_hash(hash: &str, name: &str) -> Option<String> {
    let h = hash.trim();
    if !(h.len() == 40 && h.chars().all(|c| c.is_ascii_hexdigit())
        || h.len() == 32 && h.chars().all(|c| c.is_ascii_alphanumeric()))
    {
        return None;
    }
    let dn = percent_encoding::utf8_percent_encode(name, percent_encoding::NON_ALPHANUMERIC);
    Some(format!("magnet:?xt=urn:btih:{h}&dn={dn}"))
}

/// The search text for an indexer.
pub fn query(want: &Want) -> String {
    let clean = |t: &str| words(t).join(" ");
    match want {
        Want::Movie { title, year, .. } => match year {
            Some(y) => format!("{} {y}", clean(title)),
            None => clean(title),
        },
        Want::Season { title, season, .. } => format!("{} S{season:02}", clean(title)),
        Want::Episode {
            title,
            season,
            episode,
            ..
        } => format!("{} S{season:02}E{episode:02}", clean(title)),
        Want::Dated { title, date, .. } => {
            format!("{} {}", clean(title), date.format("%Y %m %d"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(title: &str, gb: f64, seeders: u32) -> Release {
        Release {
            title: title.into(),
            size: (gb * 1e9) as u64,
            seeders,
            magnet: Some("magnet:?xt=urn:btih:x".into()),
            ..Default::default()
        }
    }
    #[test]
    fn a_dated_episode_is_found_however_the_date_is_written() {
        let q = Quality::default();
        let w = Want::Dated {
            title: "Jimmy Kimmel Live!".into(),
            alt: vec![],
            date: chrono::NaiveDate::from_ymd_opt(2025, 12, 16).unwrap(),
        };
        for ok in [
            "Jimmy.Kimmel.Live.2025.12.16.Guest.720p.WEB.h264-EDITH",
            "Jimmy Kimmel Live! 16.12.2025 Guest 1080p",
            "Jimmy.Kimmel.Live.20251216.Guest.1080p.WEB",
            "Jimmy.Kimmel.Live.US.2025.12.16.Guest.1080p.WEB",
            "Jimmy.Kimmel.Live.16th.Dec.2025.Guest.1080p.WEB",
            "Jimmy.Kimmel.Live.December.16.2025.Guest.1080p.WEB",
        ] {
            assert_eq!(reject(&r(ok, 1.0, 5), &w, &q), None, "{ok}");
        }
        for bad in [
            "Jimmy.Kimmel.Live.2025.12.17.Guest.1080p.WEB",
            "Jimmy.Kimmel.Live.20251217.Guest.1080p.WEB",
            "Jimmy.Kimmel.Live.Dec.17.2025.Guest.1080p.WEB",
            "Jimmy.Kimmel.Live.S24E50.1080p.WEB",
        ] {
            assert_eq!(
                reject(&r(bad, 1.0, 5), &w, &q),
                Some("not that day's episode"),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_talk_show_episode_is_found_by_its_air_date() {
        let q = Quality::default();
        let w = Want::Dated {
            title: "The Late Show with Stephen Colbert".into(),
            alt: vec![],
            date: chrono::NaiveDate::from_ymd_opt(2025, 12, 16).unwrap(),
        };
        assert_eq!(query(&w), "the late show with stephen colbert 2025 12 16");
        for ok in [
            "The.Late.Show.with.Stephen.Colbert.2025.12.16.Jon.Stewart.1080p.WEB.h264-EDITH",
            "The Late Show with Stephen Colbert 2025-12-16 720p HDTV x264",
            "The.Late.Show.with.Stephen.Colbert.16.12.2025.1080p.WEB",
        ] {
            assert_eq!(reject(&r(ok, 1.5, 40), &w, &q), None, "{ok}");
        }
        assert_eq!(
            reject(
                &r(
                    "The.Late.Show.with.Stephen.Colbert.2025.12.17.1080p.WEB",
                    1.5,
                    40
                ),
                &w,
                &q
            ),
            Some("not that day's episode")
        );
        assert_eq!(
            reject(
                &r(
                    "The.Late.Show.with.Stephen.Colbert.S11E60.1080p.WEB",
                    1.5,
                    40
                ),
                &w,
                &q
            ),
            Some("not that day's episode")
        );
        assert_eq!(
            reject(
                &r("Late.Night.with.Seth.Meyers.2025.12.16.1080p.WEB", 1.5, 40),
                &w,
                &q
            ),
            Some("a different title")
        );
    }

    fn movie(t: &str, y: i32) -> Want {
        Want::Movie {
            title: t.into(),
            alt: vec![],
            year: Some(y),
        }
    }

    #[test]
    fn reads_names() {
        assert_eq!(
            words("The.Matrix.1999.1080p.BluRay.x264-GRP"),
            ["the", "matrix", "1999", "1080p", "bluray", "x264", "grp"]
        );
        assert_eq!(words("Grey's Anatomy S01"), ["greys", "anatomy", "s01"]);
        assert_eq!(resolution(&words("Dune 2021 2160p WEB-DL")), Some(2160));
        assert_eq!(season_episode("s01e02"), Some((1, Some(2))));
        assert_eq!(season_episode("s12"), Some((12, None)));
        assert_eq!(season_episode("sample"), None);
        assert_eq!(season_episode("s01e"), None);
    }

    #[test]
    fn movies_must_match_title_and_year() {
        let q = Quality::default();
        let w = movie("The Matrix", 1999);
        assert_eq!(
            reject(
                &r("The.Matrix.1999.1080p.BluRay.x264-GRP", 10.0, 50),
                &w,
                &q
            ),
            None
        );
        assert_eq!(
            reject(&r("Matrix 1999 1080p", 10.0, 50), &w, &q),
            None,
            "leading article is optional"
        );
        assert_eq!(
            reject(&r("The Matrix Reloaded 2003 1080p", 10.0, 50), &w, &q),
            Some("no year after the title")
        );
        assert_eq!(
            reject(&r("The Matrix 2021 1080p", 10.0, 50), &w, &q),
            Some("a different year")
        );
        assert_eq!(
            reject(&r("The Matrix 2000 1080p", 10.0, 50), &w, &q),
            None,
            "a year either way is fine"
        );
        assert_eq!(
            reject(&r("The Matrix 1999 HDCAM", 1.0, 900), &w, &q),
            Some("cam, screener or sample")
        );
        assert_eq!(
            reject(&r("The Matrix 1999 2160p REMUX", 80.0, 50), &w, &q),
            Some("too large")
        );
        assert_eq!(
            reject(&r("The Matrix 1999 1080p", 0.1, 50), &w, &q),
            Some("too small")
        );
        assert_eq!(
            reject(
                &r("Fast & Furious 2009 1080p", 8.0, 9),
                &movie("Fast & Furious", 2009),
                &q
            ),
            None
        );
        assert_eq!(
            reject(
                &r("Fast and Furious 2009 1080p", 8.0, 9),
                &movie("Fast & Furious", 2009),
                &q
            ),
            None
        );
        let ex = Quality {
            exclude: vec!["dubbed".into()],
            ..q.clone()
        };
        assert_eq!(
            reject(&r("The Matrix 1999 1080p DUBBED", 8.0, 9), &w, &ex),
            Some("has an excluded word")
        );
        let none = Release {
            magnet: None,
            ..r("The Matrix 1999 1080p", 8.0, 9)
        };
        assert_eq!(reject(&none, &w, &q), Some("no magnet or link"));
    }

    #[test]
    fn seasons_and_episodes() {
        let q = Quality::default();
        let s1 = Want::Season {
            title: "Severance".into(),
            alt: vec![],
            season: 1,
        };
        assert_eq!(
            reject(&r("Severance.S01.1080p.ATVP.WEB-DL", 20.0, 40), &s1, &q),
            None
        );
        assert_eq!(
            reject(&r("Severance S01 Season 1 1080p", 20.0, 40), &s1, &q),
            None
        );
        assert_eq!(
            reject(&r("Severance Season 1 1080p", 20.0, 40), &s1, &q),
            None
        );
        assert_eq!(
            reject(&r("Severance S02 1080p", 20.0, 40), &s1, &q),
            Some("not that season's pack")
        );
        assert_eq!(
            reject(&r("Severance S01E03 1080p", 2.0, 40), &s1, &q),
            Some("not that season's pack")
        );
        assert_eq!(
            reject(&r("Severance S01 S02 1080p", 40.0, 40), &s1, &q),
            Some("a multi-season pack")
        );
        let dw = Want::Season {
            title: "Doctor Who".into(),
            alt: vec![],
            season: 1,
        };
        assert_eq!(
            reject(&r("Doctor.Who.2005.S01.1080p", 30.0, 4), &dw, &q),
            None
        );
        let e = Want::Episode {
            title: "Severance".into(),
            alt: vec![],
            season: 2,
            episode: 3,
        };
        assert_eq!(
            reject(&r("Severance.S02E03.1080p.WEB", 3.0, 40), &e, &q),
            None
        );
        assert_eq!(
            reject(&r("Severance.S02E04.1080p.WEB", 3.0, 40), &e, &q),
            Some("not that episode")
        );
        assert_eq!(
            reject(
                &r("The Matrix 1999 1080p", 3.0, 40),
                &movie("Severance", 2022),
                &q
            ),
            Some("a different title")
        );
        assert_eq!(
            reject(
                &r("Severance S01E01 1080p", 3.0, 40),
                &movie("Severance", 2022),
                &q
            ),
            Some("no year after the title")
        );
    }

    #[test]
    fn a_pack_nobody_seeds_is_not_relied_on() {
        let q = Quality::default();
        let season = Want::Season {
            title: "Sunshine Girls".into(),
            alt: vec![],
            season: 1,
        };
        let rs = [
            r("Sunshine.Girls.2026.S01.1080p.AV1.10bit-MeGusta", 2.5, 1),
            r("Sunshine Girls 2026 S01E01 1080p WEB h264-ETHEL", 0.8, 28),
            r("Sunshine Girls 2026 S01E01 2160p WEB h265-X", 2.0, 1),
        ];
        assert_eq!(pick_healthy(&rs, &season, &q, &[], None), None);
        assert_eq!(pick_with(&rs, &season, &q, &[], None).0, Some(&rs[0]));
        let first = Want::Episode {
            title: "Sunshine Girls".into(),
            alt: vec![],
            season: 1,
            episode: 1,
        };
        assert_eq!(pick_healthy(&rs, &first, &q, &[], None), Some(&rs[1]));
        let any = Quality {
            min_seeders: 0,
            ..q
        };
        assert_eq!(pick_healthy(&rs, &season, &any, &[], None), Some(&rs[0]));
    }

    #[test]
    fn nobody_seeding_loses_to_anyone_seeding() {
        let want = Want::Movie {
            title: "Film".into(),
            alt: vec![],
            year: Some(2024),
        };
        let q = Quality::default();
        let en = LangPref {
            preferred: vec!["en".into()],
            original: None,
        };
        let rs = [
            r("Film.2024.1080p.ENGLISH.WEB", 3.0, 0),
            r("Film.2024.480p.WEB", 1.0, 1),
        ];
        let got = |rs: &[Release]| {
            pick_with(rs, &want, &q, &[], Some(&en))
                .0
                .map(|r| r.seeders)
        };
        assert_eq!(got(&rs), Some(1));
        // Still better than nothing: a debrid service may have it already
        assert_eq!(got(&rs[..1]), Some(0));
    }

    #[test]
    fn the_same_release_from_another_site_is_not_tried_again() {
        let want = Want::Movie {
            title: "Drunken Master".into(),
            alt: vec![],
            year: Some(1978),
        };
        let tried =
            ["Drunken Master (1978) + Extras (1080p BluRay AAC 1 0 SAMPA) [QxR]".to_string()];
        let rs = [r(
            "Drunken.Master.1978.Extras.1080p.BluRay.AAC.1.0.SAMPA [eztv]",
            5.0,
            9,
        )];
        let (got, why) = pick(&rs, &want, &Quality::default(), &tried);
        assert!(got.is_none() && why.unwrap().contains("tried already"));
        assert_ne!(
            release_key("Film 2024 720p"),
            release_key("Film 2024 1080p")
        );
    }

    #[test]
    fn subtitles_are_not_audio() {
        let en = LangPref {
            preferred: vec!["en".into()],
            original: None,
        };
        let fit = |s: &str| lang_fit(&words(s), &en);
        assert_eq!(fit("1080p DTS Eng.Sub Remastered"), LangFit::Neutral);
        assert_eq!(fit("1080p Multi.Subs AAC"), LangFit::Neutral);
        assert_eq!(
            fit("1080p Chinese Eng Subs"),
            LangFit::Reject("only another language's audio")
        );
        assert_eq!(fit("1080p ITA ENG SUB ITA"), LangFit::Preferred);
        assert_eq!(fit("1080p Dual Audio Hindi English"), LangFit::Preferred);
    }

    #[test]
    fn a_missing_plural_is_the_same_long_title_but_not_a_short_one() {
        let has = |rel: &str, t: &str| starts_with_title(&words(rel), t).is_some();
        assert!(has(
            "Jackie Chan and The 36 Crazy Fists (1977)",
            "Jackie Chan and the 36 Crazy Fist"
        ));
        assert!(!has("Kings 2026 1080p", "King"));
        assert!(!has("The Kings 2026 1080p", "The King"));
    }

    #[test]
    fn picks_preferred_resolution_then_seeders() {
        let q = Quality::default();
        let w = movie("Dune", 2021);
        let rs = vec![
            r("Dune 2021 2160p WEB", 20.0, 500),
            r("Dune 2021 1080p WEB", 9.0, 80),
            r("Dune 2021 720p WEB", 4.0, 900),
            r("Dune 2021 1080p BluRay", 12.0, 5),
        ];
        assert_eq!(
            pick(&rs, &w, &q, &[]).0.unwrap().title,
            "Dune 2021 1080p WEB"
        );
        let uhd = Quality {
            resolution: 2160,
            ..q.clone()
        };
        assert_eq!(
            pick(&rs, &w, &uhd, &[]).0.unwrap().title,
            "Dune 2021 2160p WEB"
        );
        assert_eq!(
            pick(&rs, &w, &q, &["Dune 2021 1080p WEB".into()])
                .0
                .unwrap()
                .title,
            "Dune 2021 1080p BluRay",
            "skips releases already tried"
        );
        let cam = [r("Dune 2021 HDCAM", 1.0, 9)];
        let (none, why) = pick(&cam, &w, &q, &[]);
        assert!(none.is_none());
        assert_eq!(
            why.as_deref(),
            Some("1 result found, none fit (1 cam, screener or sample)")
        );
        assert_eq!(
            pick(&[], &w, &q, &[]).1.as_deref(),
            Some("the indexer found nothing")
        );
    }

    #[test]
    fn magnets_and_queries() {
        assert!(
            magnet_from_hash("0123456789abcdef0123456789abcdef01234567", "A B")
                .unwrap()
                .starts_with(
                    "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=A%20B"
                )
        );
        assert_eq!(magnet_from_hash("nope", "x"), None);
        assert_eq!(
            query(&movie("Spider-Man: No Way Home", 2021)),
            "spider man no way home 2021"
        );
        assert_eq!(
            query(&Want::Season {
                title: "Grey's Anatomy".into(),
                alt: vec![],
                season: 3
            }),
            "greys anatomy S03"
        );
        assert_eq!(
            query(&Want::Episode {
                title: "Severance".into(),
                alt: vec![],
                season: 2,
                episode: 10
            }),
            "severance S02E10"
        );
    }

    #[test]
    fn names_in_another_script_are_passed_over() {
        let en = LangPref {
            preferred: vec!["en".into()],
            original: Some("en".into()),
        };
        assert!(foreign_script("傲慢与偏见 Pride and Prejudice S01 1080p", &en).is_some());
        assert!(foreign_script("Pride and Prejudice S01 1080p WEB-DL", &en).is_none());
        assert!(
            foreign_script("Amélie 2001 1080p", &en).is_none(),
            "accents are Latin"
        );
        let zh = LangPref {
            preferred: vec!["en".into()],
            original: Some("zh".into()),
        };
        assert!(
            foreign_script("卧虎藏龙 Crouching Tiger 2000", &zh).is_none(),
            "a Chinese film's own name"
        );
        let release = |t: &str| Release {
            title: t.into(),
            seeders: 50,
            size: 3_000_000_000,
            magnet: Some("magnet:?".into()),
            ..Default::default()
        };
        let rs = vec![
            release("傲慢与偏见 Pride and Prejudice S01 1080p WEB-DL"),
            release("Pride and Prejudice S01 1080p WEB-DL"),
        ];
        let want = Want::Season {
            title: "Pride and Prejudice".into(),
            alt: vec![],
            season: 1,
        };
        let (best, _) = pick_with(&rs, &want, &Quality::default(), &[], Some(&en));
        assert_eq!(
            best.map(|r| r.title.as_str()),
            Some("Pride and Prejudice S01 1080p WEB-DL")
        );
        let (none, why) = pick_with(&rs[..1], &want, &Quality::default(), &[], Some(&en));
        assert!(none.is_none() && why.is_some());
    }

    #[test]
    fn language_filter() {
        let q = Quality::default();
        let pref = LangPref {
            preferred: vec!["en".into()],
            original: Some("en".into()),
        };
        let w = movie("Dune", 2021);
        let fit = |n: &str| {
            let ws = words(n);
            lang_fit(&ws[title_len(&ws, &w)..], &pref)
        };
        assert_eq!(fit("Dune 2021 1080p WEB ENGLISH"), LangFit::Preferred);
        assert_eq!(fit("Dune.2021.1080p.WEB.EN.x264"), LangFit::Preferred);
        assert_eq!(fit("Dune 2021 MULTi 1080p"), LangFit::Multi);
        assert_eq!(fit("Dune 2021 1080p Dual Audio"), LangFit::Multi);
        assert_eq!(fit("Dune 2021 1080p BluRay"), LangFit::Neutral);
        assert_eq!(
            fit("Dune 2021 GERMAN 1080p"),
            LangFit::Reject("only German audio")
        );
        assert_eq!(
            fit("Dune 2021 TRUEFRENCH 1080p"),
            LangFit::Reject("only French audio")
        );
        assert_eq!(
            fit("Dune 2021 VFF 1080p"),
            LangFit::Reject("only French audio")
        );
        assert_eq!(
            fit("Dune 2021 iTALiAN 1080p"),
            LangFit::Reject("only Italian audio")
        );
        assert_eq!(
            fit("Dune 2021 SPANiSH 1080p"),
            LangFit::Reject("only Spanish audio")
        );
        assert_eq!(
            fit("Dune 2021 LATiNO 1080p"),
            LangFit::Reject("only Spanish audio")
        );
        assert_eq!(
            fit("Dune 2021 DUBBED 1080p"),
            LangFit::Reject("dubbed into an unknown language")
        );
        assert_eq!(
            fit("Dune 2021 GERMAN ENGLISH 1080p"),
            LangFit::Preferred,
            "an English tag rescues it"
        );
        // The title's own words aren't tags: "The German Doctor" is a title.
        let gw = movie("The German Doctor", 2013);
        let ws = words("The German Doctor 2013 1080p");
        assert_eq!(
            lang_fit(&ws[title_len(&ws, &gw)..], &pref),
            LangFit::Neutral
        );
        // The original language is fine for a foreign-language title; a German dub of it is not.
        let kr = LangPref {
            preferred: vec!["en".into()],
            original: Some("ko".into()),
        };
        assert_eq!(lang_fit(&words("KOREAN 1080p"), &kr), LangFit::Neutral);
        assert_eq!(
            lang_fit(&words("GERMAN 1080p"), &kr),
            LangFit::Reject("only German audio")
        );
        // pick prefers the explicit English release and refuses the German one.
        let rs = vec![
            r("Dune 2021 GERMAN 1080p WEB", 9.0, 900),
            r("Dune 2021 1080p WEB", 9.0, 100),
            r("Dune 2021 1080p WEB ENGLISH", 9.0, 20),
        ];
        assert_eq!(
            pick_with(&rs, &w, &q, &[], Some(&pref)).0.unwrap().title,
            "Dune 2021 1080p WEB ENGLISH"
        );
        let only = [r("Dune 2021 GERMAN 1080p WEB", 9.0, 900)];
        let (none, why) = pick_with(&only, &w, &q, &[], Some(&pref));
        assert!(none.is_none());
        assert_eq!(
            why.as_deref(),
            Some("1 result found, none fit (1 only German audio)")
        );
        assert!(
            pick_with(&only, &w, &q, &[], None).0.is_some(),
            "without a language preference nothing changes"
        );
    }
}
