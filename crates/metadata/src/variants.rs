//! Search-query variants for titles the plain search could not match.
//!
//! The first variant is the cleaned title. The rest are cheap rewrites tried in order: the title in
//! its guessed language, each half of "A aka B" / "A - B" / "A-B" titles, each script of a mixed
//! "主君的太阳 The Master's Sun", and the title without a sequel number sitting mid-title
//! ("Pirates Of The Caribbean 3 At Worlds End"). Matches found through the rewrites are scored
//! lower than ones found by the cleaned title itself.

use tachyon_release_parser::{normalize_title, strip_list_index, tidy, tidy_title};

/// Most variants tried for one title, the cleaned title included.
pub const MAX_VARIANTS: usize = 7;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    /// TMDB `language` for the search (`ko`, `de`, ...).
    pub lang: Option<&'static str>,
    /// A rewrite of the title rather than the title itself.
    pub derived: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Script {
    Latin,
    Han,
    Kana,
    Hangul,
    Cyrillic,
}

fn script_of(c: char) -> Option<Script> {
    match c as u32 {
        0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => Some(Script::Kana),
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF => Some(Script::Han),
        0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x3130..=0x318F => Some(Script::Hangul),
        0x0400..=0x04FF => Some(Script::Cyrillic),
        _ if c.is_alphabetic() => Some(Script::Latin),
        _ => None,
    }
}

fn lang_for(scripts: &[Script]) -> Option<&'static str> {
    if scripts.contains(&Script::Hangul) {
        Some("ko")
    } else if scripts.contains(&Script::Kana) {
        Some("ja")
    } else if scripts.contains(&Script::Han) {
        Some("zh-CN")
    } else if scripts.contains(&Script::Cyrillic) {
        Some("ru")
    } else {
        None
    }
}

fn scripts_in(s: &str) -> Vec<Script> {
    let mut v: Vec<Script> = Vec::new();
    for sc in s.chars().filter_map(script_of) {
        if !v.contains(&sc) {
            v.push(sc);
        }
    }
    v
}

/// Function words that give away a Latin-script language. Only words that are rare in English.
const STOPWORDS: &[(&str, &[&str])] = &[
    (
        "de",
        &[
            "die", "der", "das", "und", "dich", "ein", "eine", "mit", "nicht", "ich", "zum", "zur",
            "von", "neun", "wie",
        ],
    ),
    (
        "fr",
        &[
            "le", "les", "des", "du", "et", "une", "premier", "pour", "dans", "sur", "avec", "aux",
            "au",
        ],
    ),
    (
        "es",
        &[
            "de", "del", "los", "las", "una", "para", "con", "alla", "por", "semana", "salvaje",
        ],
    ),
    ("it", &["il", "della", "dei", "gli", "per", "nel", "uno"]),
    ("pt", &["do", "dos", "uma", "para", "com", "nao"]),
];

/// The Latin-script language a title seems to be in and the index of the first word giving it away.
fn guess_language(title: &str) -> Option<(&'static str, usize)> {
    let words: Vec<String> = title.split_whitespace().map(normalize_title).collect();
    let mut best: Option<(&'static str, usize, usize)> = None;
    let mut tie = false;
    for (lang, set) in STOPWORDS {
        let hits: Vec<usize> = words
            .iter()
            .enumerate()
            .filter(|(_, w)| set.contains(&w.as_str()))
            .map(|(i, _)| i)
            .collect();
        if hits.is_empty() {
            continue;
        }
        match best {
            Some((_, n, _)) if n > hits.len() => {}
            Some((_, n, _)) if n == hits.len() => tie = true,
            _ => {
                best = Some((lang, hits.len(), hits[0]));
                tie = false;
            }
        }
    }
    best.filter(|_| !tie).map(|(l, _, first)| (l, first))
}

/// Split around a standalone "aka" / "a.k.a." word.
fn split_aka(title: &str) -> Option<(&str, &str)> {
    let low = title.to_lowercase();
    for pat in [" aka ", " a.k.a. ", " a.k.a "] {
        if let Some(i) = low.find(pat) {
            // Lower-casing can change byte offsets for exotic letters: only trust ASCII-stable text.
            if low.len() == title.len() {
                return Some((&title[..i], &title[i + pat.len()..]));
            }
        }
    }
    None
}

/// A sequel number between words ("Pirates Of The Caribbean 3 At Worlds End"): the words before
/// it, the number, the words after.
fn mid_number(title: &str) -> Option<(String, String, String)> {
    let ws: Vec<&str> = title.split_whitespace().collect();
    (2..ws.len().saturating_sub(1))
        .find(|&i| ws[i].len() <= 2 && ws[i].bytes().all(|b| b.is_ascii_digit()))
        .map(|i| (ws[..i].join(" "), ws[i].to_string(), ws[i + 1..].join(" ")))
}

fn words(s: &str) -> usize {
    s.split_whitespace().count()
}

/// Halves of a title around "aka", " - " and "-". A half stands on its own as a title when it is
/// two or more words, or the separator was spaced ("A - B") and it is a single longer word.
fn halves(title: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |s: &str, spaced: bool| {
        let s = s.trim().trim_matches(['-', '–', ':']).trim();
        // "009-1: The End of the Beginning": the right half starts with the part number "1:".
        let s = match s.split_once(':') {
            Some((n, rest)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => {
                rest.trim()
            }
            _ => s,
        };
        let ok = words(s) >= 2 || (spaced && s.chars().count() >= 4);
        if ok && !out.iter().any(|o| o == s) {
            out.push(s.to_string());
        }
    };
    if let Some((l, r)) = split_aka(title) {
        push(l, true);
        push(r, true);
        return out;
    }
    for sep in [" - ", " – ", "- ", " -", "-"] {
        if let Some(i) = title.find(sep) {
            // "Spider-Man": a bare hyphen inside a word only splits when both sides are phrases.
            let spaced = sep != "-";
            let (l, r) = (&title[..i], &title[i + sep.len()..]);
            push(l, sep == " - " || sep == " – " || sep == " -");
            push(r, spaced);
            break;
        }
    }
    out
}

/// The title cut into per-script parts when it mixes scripts: "主君的太阳 The Master's Sun".
fn script_parts(title: &str) -> Vec<(String, Option<&'static str>)> {
    let mut parts: Vec<(String, Script)> = Vec::new();
    for tok in title.split_whitespace() {
        let sc = tok.chars().find_map(script_of);
        let Some(sc) = sc else { continue };
        let latin = sc == Script::Latin;
        match parts.last_mut() {
            Some((text, last)) if (*last == Script::Latin) == latin => {
                text.push(' ');
                text.push_str(tok);
                if !latin {
                    *last = sc;
                }
            }
            _ => parts.push((tok.to_string(), sc)),
        }
    }
    if parts.len() < 2 {
        return Vec::new();
    }
    parts
        .into_iter()
        .map(|(t, sc)| (t, lang_for(&[sc])))
        .collect()
}

/// Ordered query variants for a stored title name; the first is the cleaned title.
pub fn variants(name: &str) -> Vec<Query> {
    let mut out: Vec<Query> = Vec::new();
    let mut add = |text: &str, lang: Option<&'static str>, derived: bool| {
        let text = text.trim();
        let key = normalize_title(text);
        if key.is_empty()
            || out
                .iter()
                .any(|q| normalize_title(&q.text) == key && q.lang == lang)
        {
            return;
        }
        out.push(Query {
            text: text.to_string(),
            lang,
            derived,
        });
    };
    let primary = {
        let t = tidy_title(name);
        if t.is_empty() {
            name.trim().to_string()
        } else {
            t
        }
    };
    let scripts = scripts_in(&primary);
    let mixed = scripts.contains(&Script::Latin) && scripts.len() > 1;
    // A title wholly in another script is searched with that language.
    let primary_lang = if mixed { None } else { lang_for(&scripts) };
    add(&primary, primary_lang, false);
    // "010 Fight Club" from a numbered collection: the title without its index, searched after the
    // title as filed (so "21 Jump Street" is found as itself first). It is the title's own name
    // with junk removed, so it is not a derived guess.
    let unindexed = strip_list_index(&primary).map(|(_, rest)| rest.to_string());
    if let Some(rest) = &unindexed {
        add(rest, primary_lang, false);
    }

    if !scripts.contains(&Script::Latin) || scripts.len() == 1 {
        // Latin title in a foreign language: ask TMDB for that language's titles.
        if let Some((lang, first)) = guess_language(&primary).filter(|_| primary_lang.is_none()) {
            add(&primary, Some(lang), false);
            let ws: Vec<&str> = primary.split_whitespace().collect();
            if first >= 1 && ws.len() - first >= 2 {
                add(&ws[..first].join(" "), None, true);
                add(&ws[first..].join(" "), Some(lang), true);
            }
        }
    }
    for (part, lang) in script_parts(&primary) {
        add(&part, lang, true);
    }
    for h in halves(&primary) {
        let sc = scripts_in(&h);
        let lang = if sc.contains(&Script::Latin) {
            None
        } else {
            lang_for(&sc)
        };
        add(&h, lang, true);
        if lang.is_none() {
            if let Some((l, _)) = guess_language(&h) {
                add(&h, Some(l), true);
            }
        }
    }
    if let Some((before, n, after)) = mid_number(&primary) {
        add(&format!("{before} {after}"), primary_lang, true);
        add(&format!("{before} {n}"), primary_lang, true);
    }
    out.truncate(MAX_VARIANTS);
    out
}

/// Does a title's name suggest the parse could have mistaken a show for a film? True when the name
/// still carries an episode marker (an episode filed as a movie).
pub fn looks_like_episode(name: &str) -> bool {
    let t = tidy(name);
    t.season.is_some()
        || !t.episodes.is_empty()
        || t.absolute.is_some()
        || t.special
        || t.air_date.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(name: &str) -> Vec<(String, Option<&'static str>)> {
        variants(name)
            .into_iter()
            .map(|q| (q.text, q.lang))
            .collect()
    }

    #[test]
    fn first_variant_is_the_cleaned_title() {
        assert_eq!(texts("Becoming Witch S01E06")[0].0, "Becoming Witch");
        assert_eq!(texts("Queen Woo Censored")[0].0, "Queen Woo");
        assert_eq!(texts("Golden Kamuy 3rd Season")[0].0, "Golden Kamuy");
        assert_eq!(
            texts("Bad Guys 2 - Vile City - English subtitles")[0].0,
            "Bad Guys 2 - Vile City"
        );
    }

    #[test]
    fn sequel_number_in_the_middle_is_dropped_and_kept_as_a_prefix() {
        let v = texts("Pirates Of The Caribbean 3 At Worlds End");
        assert!(v.contains(&("Pirates Of The Caribbean At Worlds End".to_string(), None)));
        assert!(v.contains(&("Pirates Of The Caribbean 3".to_string(), None)));
        // A number at the end is the title's own.
        assert_eq!(texts("Apollo 13").len(), 1);
    }

    #[test]
    fn halves_of_aka_and_hyphen_titles() {
        let v = texts("Ging chaat goo si aka Police Story");
        assert!(v.iter().any(|(t, _)| t == "Police Story"));
        let v = texts("Race To Glory-Audi Vs Lancia");
        assert!(
            v.iter().any(|(t, _)| t == "Race To Glory")
                && v.iter().any(|(t, _)| t == "Audi Vs Lancia")
        );
        assert!(texts("Ginger- Kitty Foyle")
            .iter()
            .any(|(t, _)| t == "Kitty Foyle"));
        // Hyphenated words are not split.
        assert_eq!(texts("Spider-Man").len(), 1);
    }

    #[test]
    fn mixed_and_foreign_scripts_carry_their_language() {
        let v = texts("主君的太阳 The Master's Sun");
        assert!(v.contains(&("主君的太阳".to_string(), Some("zh-CN"))));
        assert!(v.contains(&("The Master's Sun".to_string(), None)));
        assert_eq!(
            texts("공주의 남자")[0],
            ("공주의 남자".to_string(), Some("ko"))
        );
        assert_eq!(texts("Рассвет мертвецов")[0].1, Some("ru"));
    }

    #[test]
    fn latin_titles_in_other_languages_get_a_language_search() {
        assert!(texts("Premier Contact").contains(&("Premier Contact".to_string(), Some("fr"))));
        let v = texts("Hidden Die Angst holt dich ein");
        assert!(
            v.contains(&("Die Angst holt dich ein".to_string(), Some("de")))
                && v.contains(&("Hidden".to_string(), None))
        );
        assert_eq!(texts("The Matrix").len(), 1);
    }

    #[test]
    fn list_index_is_a_second_query() {
        let v = texts("010 Fight Club");
        assert_eq!(v[0].0, "010 Fight Club");
        assert_eq!(v[1].0, "Fight Club");
        assert_eq!(texts("1917").len(), 1);
        assert_eq!(texts("$9 99").len(), 1);
        assert_eq!(texts("2001: A Space Odyssey").len(), 1);
        assert_eq!(texts("009 Re:Cyborg")[0].0, "009 Re:Cyborg");
        let v = texts("009-1: The End of the Beginning");
        assert!(
            !v.iter().any(|(t, _)| t.starts_with("1:"))
                && v.iter().any(|(t, _)| t == "The End of the Beginning")
        );
    }

    #[test]
    fn episode_looking_names_are_flagged() {
        assert!(
            looks_like_episode("Oshin 068")
                && looks_like_episode("GTO SP01")
                && looks_like_episode("Doubt S01E10")
        );
        assert!(!looks_like_episode("The Matrix") && !looks_like_episode("Wonder Woman 1984"));
    }
}
