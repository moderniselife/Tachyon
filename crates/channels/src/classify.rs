//! Classification ladder and show typing (port of Syndicate's `classify.py`), driven by
//! Tachyon's metadata: TMDB genres, content ratings, keywords, studios/networks.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

pub const G: u8 = 0;
pub const PG: u8 = 1;
pub const M: u8 = 2;
pub const MA: u8 = 3;
pub const R: u8 = 4;

pub fn level_name(l: u8) -> &'static str {
    match l {
        G => "G",
        PG => "PG",
        M => "M",
        MA => "MA15+",
        _ => "R18+",
    }
}

/// A rating string ("TV-14", "au/M", "PG-13", "15") on the Australian ladder. Unknown or
/// missing ratings are M so they never land in kids slots.
pub fn rating_level(rating: Option<&str>) -> u8 {
    let Some(r) = rating else { return M };
    let mut r = r.trim().to_lowercase();
    if r.is_empty() {
        return M;
    }
    if let Some((_, rest)) = r.split_once('/') {
        r = rest.to_owned();
    }
    match r.as_str() {
        "tv-y" | "tv-y7" | "tv-y7-fv" | "tv-g" | "g" | "p" | "c" | "e" | "u" => G,
        "tv-pg" | "pg" => PG,
        "tv-14" | "pg-13" | "nr" | "unrated" | "not rated" | "m" | "12" | "12a" => M,
        "tv-ma" | "r" | "ma15+" | "ma 15+" | "av15+" | "15" => MA,
        "nc-17" | "x" | "r18+" | "x18+" | "18" => R,
        _ => M,
    }
}

/// The highest level that may air at local time `minutes` (since midnight) on a weekday
/// (`weekday` 0 = Monday).
pub fn allowed_level(style: &str, minutes: u32, weekday: u32) -> u8 {
    let t = minutes;
    let hm = |h: u32, m: u32| h * 60 + m;
    match style {
        "fta" => {
            if t >= hm(20, 30) || t < hm(5, 0) {
                MA
            } else if t >= hm(19, 30)
                || t < hm(6, 0)
                || (weekday < 5 && t >= hm(12, 0) && t < hm(15, 0))
            {
                M // 19:30-06:00, plus the school-day midday window
            } else {
                PG
            }
        }
        "subscription" => {
            if t >= hm(20, 30) || t < hm(5, 0) {
                MA
            } else {
                M
            }
        }
        "kids" => PG,
        _ => R,
    }
}

const KID_GENRES: [&str; 3] = ["children", "kids", "family"];

const PRIME_ANIMATION: &[&str] = &[
    "simpsons",
    "futurama",
    "kingofthehill",
    "bobsburgers",
    "familyguy",
    "americandad",
    "southpark",
    "rickandmorty",
    "clevelandshow",
    "bojackhorseman",
    "archer",
    "solaropposites",
    "fisforfamily",
    "bigmouth",
    "beavisandbutthead",
    "daria",
    "thecritic",
    "critic",
    "aquateenhungerforce",
    "robotchicken",
    "harveybirdmanattorneyatlaw",
    "sealab2021",
    "venturebros",
    "metalocalypse",
    "squidbillies",
    "smilingfriends",
    "centralpark",
    "duncanville",
    "greatnorth",
    "krapopolis",
    "insidejob",
    "disenchantment",
    "finalspace",
    "paradisepd",
    "brickleberry",
    "mrpickles",
    "uglyamericans",
    "boondocks",
    "homemovies",
    "clonehigh",
    "drawntogether",
    "moralorel",
    "superjail",
    "missionhill",
    "oblongs",
    "pjs",
    "harleyquinn",
    "velma",
    "koalaman",
    "hazbinhotel",
    "helluvaboss",
    "invincible",
    "spacecoasttocoast",
    "spaceghostcoasttocoast",
    "tuca&bertie",
    "tucabertie",
    "unsupervised",
    "napoleondynamite",
    "primal",
    "hitmonkey",
    "royalcrackers",
    "birdgirl",
    "frisky dingo",
    "friskydingo",
    "12ozmouse",
    "thesimpsons",
    "theboondocks",
    "thecritic",
    "theclevelandshow",
];
pub const PROCEDURAL_MIN_EPS: usize = 120;

/// Every kind a pool can ask for.
pub const KINDS: &[&str] = &[
    "preschool",
    "kids",
    "cartoon",
    "kids_live_action",
    "sitcom",
    "family_animation",
    "prime_animation",
    "adult_animation",
    "anime",
    "drama",
    "crime",
    "procedural",
    "action",
    "reality",
    "doco",
    "talk",
    "soap",
    "general",
];

/// Per-show override (`[shows]` in Syndicate's config).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ShowOverride {
    pub kinds: Option<Vec<String>>,
    #[serde(default)]
    pub add_kinds: Vec<String>,
    pub mode: Option<String>,
    pub rating: Option<String>,
    pub weight: Option<f64>,
    #[serde(default)]
    pub disabled: bool,
}

/// What classification looks at.
#[derive(Debug, Clone, Default)]
pub struct ShowFacts<'a> {
    pub title: &'a str,
    pub genres: &'a [String],
    pub studios: &'a [String],
    pub keywords: &'a [String],
    pub original_language: Option<&'a str>,
    pub rating: Option<&'a str>,
    pub episodes: usize,
    pub avg_minutes: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Classified {
    pub kinds: BTreeSet<String>,
    pub mode: String,
    pub level: u8,
    pub weight: f64,
    pub disabled: bool,
}

pub fn norm_title(t: &str) -> String {
    let t = t.to_lowercase();
    let t = t.strip_prefix("the ").unwrap_or(&t).to_owned();
    // drop "(2009)"
    let mut out = String::new();
    let b: Vec<char> = t.chars().collect();
    let mut i = 0;
    while i < b.len() {
        if b[i] == '('
            && i + 5 < b.len()
            && b[i + 1..i + 5].iter().all(|c| c.is_ascii_digit())
            && b[i + 5] == ')'
        {
            i += 6;
            continue;
        }
        if b[i].is_ascii_alphanumeric() {
            out.push(b[i]);
        }
        i += 1;
    }
    out
}

pub fn classify_show(f: &ShowFacts, ov: Option<&ShowOverride>) -> Classified {
    let mut genres: BTreeSet<String> = f.genres.iter().map(|g| g.to_lowercase()).collect();
    let studios = f.studios.join(" ").to_lowercase();
    let keywords: Vec<String> = f.keywords.iter().map(|k| k.to_lowercase()).collect();
    let mins = f.avg_minutes;
    let mut level = rating_level(f.rating);

    let is_anim = genres.contains("animation") || genres.contains("anime");
    let is_anime = genres.contains("anime")
        || keywords.iter().any(|k| k == "anime")
        || (is_anim && f.original_language == Some("ja"))
        || (is_anim
            && [
                "toei",
                "sunrise",
                "madhouse",
                "bones",
                "mappa",
                "pierrot",
                "production i.g",
                "kyoto",
                "a-1",
                "wit studio",
                "ufotable",
                "tms",
                "shaft",
                "trigger",
                "aniplex",
                "tv tokyo",
                "fuji tv",
            ]
            .iter()
            .any(|j| studios.contains(j)));
    let mut kinds: BTreeSet<String> = BTreeSet::new();

    let nt = norm_title(f.title);
    let prime = PRIME_ANIMATION.contains(&nt.as_str())
        || PRIME_ANIMATION.contains(&format!("the{nt}").as_str());
    if prime {
        level = level.max(PG);
        for k in KID_GENRES {
            genres.remove(k);
        }
    }
    let has = |g: &str| genres.contains(g);
    let any = |gs: &[&str]| gs.iter().any(|g| genres.contains(*g));
    let kid_genre = any(&KID_GENRES);

    if is_anime {
        kinds.insert("anime".into());
    } else if prime {
        kinds.insert("adult_animation".into());
        if level <= M {
            kinds.insert("prime_animation".into());
        }
    } else if is_anim {
        if level >= M {
            kinds.insert("adult_animation".into());
        } else {
            kinds.insert("kids".into());
            kinds.insert("cartoon".into());
            let raw = f.rating.unwrap_or("").to_lowercase();
            let raw = raw.rsplit('/').next().unwrap_or("").to_owned();
            if level == G
                && kid_genre
                && (matches!(raw.as_str(), "tv-y" | "p" | "c") || mins <= 9.0)
            {
                kinds.insert("preschool".into());
            }
        }
    }
    if kid_genre && level <= PG && !is_anime {
        kinds.insert("kids".into());
        if !is_anim {
            kinds.insert("kids_live_action".into());
        }
    }
    if has("comedy") && !is_anim && mins < 36.0 {
        kinds.insert("sitcom".into());
    }
    if has("comedy") && is_anim && !is_anime && level >= PG && !prime {
        if level >= M {
            kinds.insert("adult_animation".into());
            kinds.remove("kids");
            kinds.remove("cartoon");
        } else {
            kinds.insert("family_animation".into());
        }
    }
    if any(&["drama", "crime", "mystery", "thriller", "war & politics"]) && mins >= 36.0 {
        kinds.insert("drama".into());
    }
    if any(&["crime", "mystery"]) {
        kinds.insert("crime".into());
    }
    if any(&[
        "action & adventure",
        "action",
        "sci-fi & fantasy",
        "science fiction",
        "adventure",
    ]) {
        kinds.insert("action".into());
    }
    if any(&["reality", "game show", "competition"]) {
        kinds.insert("reality".into());
    }
    if any(&["documentary", "history", "nature"]) {
        kinds.insert("doco".into());
    }
    if any(&["talk", "news"]) {
        kinds.insert("talk".into());
    }
    if has("soap") {
        kinds.insert("soap".into());
    }
    if kinds.is_empty() {
        kinds.insert("general".into());
    }

    let procedural = any(&["crime", "mystery"]) && f.episodes >= PROCEDURAL_MIN_EPS;
    if procedural {
        kinds.insert("procedural".into());
    }
    let mode = if is_anime
        || kinds.contains("reality")
        || kinds.contains("doco")
        || (kinds.contains("drama") && !kinds.contains("sitcom") && !procedural)
        || f.episodes < 13
    {
        "ordered"
    } else {
        "random"
    };
    let mut mode = mode.to_owned();
    let mut weight = 1.0 + (f.episodes.min(400) as f64) / 100.0;

    let mut disabled = false;
    if let Some(ov) = ov {
        if let Some(k) = &ov.kinds {
            kinds = k.iter().cloned().collect();
        }
        kinds.extend(ov.add_kinds.iter().cloned());
        if let Some(m) = &ov.mode {
            mode = m.clone();
        }
        if let Some(r) = &ov.rating {
            level = rating_level(Some(r));
        }
        if let Some(w) = ov.weight {
            weight = w;
        }
        disabled = ov.disabled;
    }
    Classified {
        kinds,
        mode,
        level,
        weight,
        disabled,
    }
}

/// "Part 1/2", "(1)", "Pt. 2" style episode titles: two-parters air together.
pub fn is_part_title(title: &str) -> bool {
    use std::sync::OnceLock;
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"(?i)\bpart\s*(\d+|one|two|three|i{1,3})\b|\(\d\)\s*$|\bpt\.?\s*\d\b")
            .expect("regex")
    })
    .is_match(title)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn ratings_map_and_unknown_is_m() {
        assert_eq!(rating_level(Some("TV-Y7")), G);
        assert_eq!(rating_level(Some("au/MA15+")), MA);
        assert_eq!(rating_level(Some("PG-13")), M);
        assert_eq!(rating_level(Some("R")), MA);
        assert_eq!(rating_level(Some("NC-17")), R);
        assert_eq!(rating_level(None), M);
        assert_eq!(rating_level(Some("weird")), M);
    }

    #[test]
    fn fta_zones() {
        // Tuesday
        assert_eq!(allowed_level("fta", 10 * 60, 1), PG);
        assert_eq!(allowed_level("fta", 13 * 60, 1), M);
        assert_eq!(allowed_level("fta", 13 * 60, 5), PG);
        assert_eq!(allowed_level("fta", 19 * 60 + 29, 1), PG);
        assert_eq!(allowed_level("fta", 19 * 60 + 30, 1), M);
        assert_eq!(allowed_level("fta", 20 * 60 + 30, 1), MA);
        assert_eq!(allowed_level("fta", 2 * 60, 1), MA);
        assert_eq!(allowed_level("fta", 5 * 60 + 30, 1), M);
        assert_eq!(allowed_level("subscription", 19 * 60, 1), M);
        assert_eq!(allowed_level("subscription", 21 * 60, 1), MA);
        assert_eq!(allowed_level("kids", 22 * 60, 1), PG);
        assert_eq!(allowed_level("none", 12 * 60, 1), R);
    }

    #[test]
    fn simpsons_is_prime_animation_not_kids() {
        let g = s(&["Animation", "Comedy", "Family"]);
        let f = ShowFacts {
            title: "The Simpsons",
            genres: &g,
            rating: Some("TV-PG"),
            episodes: 700,
            avg_minutes: 22.0,
            ..Default::default()
        };
        let c = classify_show(&f, None);
        assert!(c.kinds.contains("prime_animation"));
        assert!(!c.kinds.contains("kids"));
        assert_eq!(c.mode, "random");
    }

    #[test]
    fn bluey_is_preschool_sitcom_and_anime_detected_by_language() {
        let g = s(&["Animation", "Kids"]);
        let f = ShowFacts {
            title: "Bluey",
            genres: &g,
            rating: Some("TV-Y"),
            episodes: 150,
            avg_minutes: 7.0,
            ..Default::default()
        };
        let c = classify_show(&f, None);
        assert!(c.kinds.contains("preschool") && c.kinds.contains("kids"));
        let g = s(&["Animation", "Action & Adventure"]);
        let f = ShowFacts {
            title: "Naruto",
            genres: &g,
            rating: Some("TV-14"),
            original_language: Some("ja"),
            episodes: 220,
            avg_minutes: 23.0,
            ..Default::default()
        };
        let c = classify_show(&f, None);
        assert!(c.kinds.contains("anime"));
        assert_eq!(c.mode, "ordered");
    }

    #[test]
    fn modes_procedural_drama_and_miniseries() {
        let g = s(&["Crime", "Drama"]);
        let ncis = ShowFacts {
            title: "NCIS",
            genres: &g,
            rating: Some("TV-14"),
            episodes: 400,
            avg_minutes: 43.0,
            ..Default::default()
        };
        let c = classify_show(&ncis, None);
        assert!(c.kinds.contains("procedural"));
        // drama kind + procedural -> shuffled
        assert_eq!(c.mode, "random");
        let ser = ShowFacts {
            title: "Bosch",
            genres: &g,
            episodes: 60,
            avg_minutes: 50.0,
            ..Default::default()
        };
        assert_eq!(classify_show(&ser, None).mode, "ordered");
        let g2 = s(&["Comedy"]);
        let mini = ShowFacts {
            title: "Mini",
            genres: &g2,
            episodes: 6,
            avg_minutes: 22.0,
            ..Default::default()
        };
        assert_eq!(classify_show(&mini, None).mode, "ordered");
    }

    #[test]
    fn overrides_apply() {
        let g = s(&["Comedy"]);
        let f = ShowFacts {
            title: "Frasier",
            genres: &g,
            episodes: 264,
            avg_minutes: 22.0,
            ..Default::default()
        };
        let ov = ShowOverride {
            mode: Some("ordered".into()),
            rating: Some("MA15+".into()),
            add_kinds: vec!["preschool".into()],
            disabled: true,
            ..Default::default()
        };
        let c = classify_show(&f, Some(&ov));
        assert_eq!(c.mode, "ordered");
        assert_eq!(c.level, MA);
        assert!(c.kinds.contains("preschool") && c.kinds.contains("sitcom"));
        assert!(c.disabled);
    }

    #[test]
    fn part_titles_and_norm() {
        assert!(is_part_title("The Big Story (Part 1)"));
        assert!(is_part_title("Foo, Pt. 2"));
        assert!(is_part_title("Cliffhanger (2)"));
        assert!(!is_part_title("Apart"));
        assert_eq!(norm_title("The Office (2005)"), "office");
        assert_eq!(norm_title("Bob's Burgers"), "bobsburgers");
    }
}
