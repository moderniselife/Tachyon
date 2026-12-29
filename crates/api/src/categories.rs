//! Categories: ways into the library the way the big services do it (Netflix's own list runs to
//! some 1,800). A category is a test on what Tachyon knows about a film or show: its genres,
//! TMDB's keywords (which include tone words: "suspenseful", "hilarious"), where it was made,
//! how long it is, when it came out, how it is rated and how much it is watched here.
//!
//! They show up as the Categories sheet (`GET /categories`), a page per category
//! (`GET /categories/{id}`) with what the library has and, for profiles that may request, what it
//! doesn't, and on Home: a row picked from the profile's taste, the mood tiles, the "Watch in one
//! weekend" band and a few more category rows, each with a line saying why.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use chrono::{NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

use crate::discover::{self, genre_index, Item, Signals, Universe};
use crate::discover_wanted::{self, RequestSuggestion};
use crate::dto::{Card, TitleCard};
use crate::queries::Q;
use crate::{ApiError, ApiState, Authed};

// ---- what we know about each title ----------------------------------------------------------

/// The tone of a title, from TMDB's tone keywords and its genres.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    FeelGood,
    MindBending,
    EdgeOfSeat,
    Witty,
    Heartfelt,
    Dark,
    Gritty,
    Quirky,
}

const MOODS: [Mood; 8] = [
    Mood::FeelGood,
    Mood::MindBending,
    Mood::EdgeOfSeat,
    Mood::Witty,
    Mood::Heartfelt,
    Mood::Dark,
    Mood::Gritty,
    Mood::Quirky,
];

fn mood_words(m: Mood) -> &'static [&'static str] {
    match m {
        Mood::FeelGood => &[
            "amused",
            "hilarious",
            "joyful",
            "lighthearted",
            "cheerful",
            "feel-good",
            "heartwarming",
            "whimsical",
            "comforting",
            "playful",
        ],
        Mood::MindBending => &[
            "mind-bending",
            "time travel",
            "time loop",
            "twist ending",
            "philosophical",
            "thought-provoking",
            "surreal",
            "dystopia",
            "artificial intelligence",
            "parallel world",
            "alternate reality",
            "multiverse",
            "simulated reality",
        ],
        Mood::EdgeOfSeat => &[
            "suspenseful",
            "intense",
            "tense",
            "thrilling",
            "survival",
            "heist",
            "hostage",
            "manhunt",
            "race against time",
        ],
        Mood::Witty => &[
            "witty",
            "satire",
            "dark comedy",
            "parody",
            "sarcastic",
            "mockumentary",
            "clever",
            "political satire",
        ],
        Mood::Heartfelt => &[
            "heartwarming",
            "emotional",
            "touching",
            "coming of age",
            "grief",
            "family relationships",
            "inspirational",
            "tearjerker",
            "sentimental",
        ],
        Mood::Dark => &[
            "dark",
            "grim",
            "serial killer",
            "revenge",
            "psychopath",
            "disturbing",
            "bleak",
            "horrified",
            "sinister",
            "ominous",
        ],
        Mood::Gritty => &[
            "gangster",
            "drug cartel",
            "organized crime",
            "police corruption",
            "gritty",
            "drug trafficking",
            "prison",
            "mafia",
            "mobster",
            "drug dealer",
        ],
        Mood::Quirky => &[
            "quirky",
            "absurd",
            "eccentric",
            "offbeat",
            "mockumentary",
            "whimsical",
            "surreal",
        ],
    }
}

/// Keyword groups: themes that a category or a "narrow it down" chip can ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Book,
    TrueStory,
    TrueCrime,
    Superhero,
    StandUp,
    Gangsters,
    Detectives,
    Heists,
    TimeTravel,
    SmallTown,
    Christmas,
    ComingOfAge,
    Space,
    Dystopia,
    SerialKiller,
    Miniseries,
    Period,
    Sports,
    Zombies,
    Ghosts,
    Monsters,
    Slashers,
    Spies,
    Legal,
    Medical,
    Whodunit,
    MartialArts,
    Western,
    War,
    Musical,
}

const THEMES: [Theme; 30] = [
    Theme::Book,
    Theme::TrueStory,
    Theme::TrueCrime,
    Theme::Superhero,
    Theme::StandUp,
    Theme::Gangsters,
    Theme::Detectives,
    Theme::Heists,
    Theme::TimeTravel,
    Theme::SmallTown,
    Theme::Christmas,
    Theme::ComingOfAge,
    Theme::Space,
    Theme::Dystopia,
    Theme::SerialKiller,
    Theme::Miniseries,
    Theme::Period,
    Theme::Sports,
    Theme::Zombies,
    Theme::Ghosts,
    Theme::Monsters,
    Theme::Slashers,
    Theme::Spies,
    Theme::Legal,
    Theme::Medical,
    Theme::Whodunit,
    Theme::MartialArts,
    Theme::Western,
    Theme::War,
    Theme::Musical,
];

fn theme_words(t: Theme) -> &'static [&'static str] {
    match t {
        Theme::Book => &["based on novel or book", "based on young adult novel"],
        Theme::TrueStory => &[
            "based on true story",
            "biography",
            "true crime",
            "based on real events",
        ],
        Theme::TrueCrime => &["true crime"],
        Theme::Superhero => &["superhero", "super power", "superhero team"],
        Theme::StandUp => &["stand-up comedy", "stand up comedy", "stand-up comedian"],
        Theme::Gangsters => &[
            "gangster",
            "mafia",
            "organized crime",
            "drug cartel",
            "mobster",
            "yakuza",
        ],
        Theme::Detectives => &[
            "detective",
            "police procedural",
            "investigation",
            "police detective",
            "private investigator",
        ],
        Theme::Heists => &[
            "heist",
            "bank robbery",
            "robbery",
            "con artist",
            "heist movie",
        ],
        Theme::TimeTravel => &["time travel", "time loop", "time machine"],
        Theme::SmallTown => &["small town", "village"],
        Theme::Christmas => &["christmas", "christmas party", "santa claus"],
        Theme::ComingOfAge => &[
            "coming of age",
            "high school",
            "teenager",
            "teenage protagonist",
        ],
        Theme::Space => &[
            "space",
            "outer space",
            "astronaut",
            "spacecraft",
            "space travel",
            "space opera",
        ],
        Theme::Dystopia => &[
            "dystopia",
            "post-apocalyptic future",
            "apocalypse",
            "post-apocalyptic",
        ],
        Theme::SerialKiller => &["serial killer", "psychopath"],
        Theme::Miniseries => &["miniseries"],
        Theme::Period => &[
            "period drama",
            "19th century",
            "18th century",
            "victorian england",
        ],
        Theme::Sports => &[
            "sports",
            "football",
            "boxing",
            "basketball",
            "baseball",
            "soccer",
        ],
        Theme::Zombies => &["zombie", "zombie apocalypse", "zombies"],
        Theme::Ghosts => &[
            "ghost",
            "haunted house",
            "haunting",
            "haunted",
            "poltergeist",
        ],
        Theme::Monsters => &[
            "monster",
            "giant monster",
            "kaiju",
            "creature",
            "sea monster",
        ],
        Theme::Slashers => &["slasher", "masked killer"],
        Theme::Spies => &[
            "spy",
            "espionage",
            "secret agent",
            "cia",
            "mi6",
            "spy thriller",
            "secret service",
        ],
        Theme::Legal => &[
            "lawyer",
            "courtroom",
            "legal drama",
            "trial",
            "attorney",
            "courtroom drama",
        ],
        Theme::Medical => &[
            "hospital",
            "doctor",
            "medical drama",
            "surgeon",
            "nurse",
            "medicine",
        ],
        Theme::Whodunit => &[
            "whodunit",
            "murder mystery",
            "cozy mystery",
            "locked room mystery",
            "amateur sleuth",
        ],
        Theme::MartialArts => &["martial arts", "kung fu", "karate", "wuxia"],
        Theme::Western => &["western", "cowboy", "wild west", "gunslinger"],
        Theme::War => &[
            "war",
            "world war ii",
            "world war i",
            "soldier",
            "military",
            "vietnam war",
            "battle",
        ],
        Theme::Musical => &[
            "musical",
            "singing",
            "concert",
            "broadway",
            "rock band",
            "musician",
        ],
    }
}

mod tree;

/// What a category can test: one film or show.
#[derive(Debug, Clone, Default)]
pub struct Facet {
    pub id: i64,
    pub show: bool,
    pub year: Option<i32>,
    /// Discover's genre bits (`discover::GENRES`).
    pub genres: u32,
    pub moods: u16,
    pub themes: u32,
    /// Where it was made: a country code (GB, KR); for a film with none, from its language.
    pub origin: Option<String>,
    /// Films: running time. Shows: an episode's.
    pub runtime_min: Option<i32>,
    pub episodes: Option<i32>,
    pub ended: bool,
    pub rating: Option<f32>,
    /// How many other titles here list it as similar: a popularity proxy.
    pub refs: u32,
    /// Profiles here that have watched any of it.
    pub watchers: u32,
    pub added_days: f32,
    /// Days since its last episode aired (shows still going).
    pub aired_days: Option<i64>,
    /// Its keywords, as numbers into `Index::slugs`.
    pub kw: Vec<u32>,
}

impl Facet {
    pub fn genre(&self, id: &str) -> bool {
        genre_index(id).is_some_and(|g| self.genres & (1 << g) != 0)
    }
    pub fn mood(&self, m: Mood) -> bool {
        self.moods & (1 << m as u16) != 0
    }
    pub fn theme(&self, t: Theme) -> bool {
        self.themes & (1 << t as u32) != 0
    }
    fn origin_in(&self, codes: &[&str]) -> bool {
        self.origin.as_deref().is_some_and(|o| codes.contains(&o))
    }
    fn rated(&self, at_least: f32) -> bool {
        self.rating.is_some_and(|r| r >= at_least)
    }
    /// Hours to watch all of a show.
    pub(crate) fn hours(&self) -> Option<f32> {
        Some(self.episodes? as f32 * self.runtime_min? as f32 / 60.0)
    }
    fn in_years(&self, from: i32, to: i32) -> bool {
        self.year.is_some_and(|y| (from..=to).contains(&y))
    }
}

/// Moods and themes from genres and keywords (lower case).
pub fn tone(genres: u32, keywords: &[String]) -> (u16, u32) {
    let has = |words: &[&str]| keywords.iter().any(|k| words.contains(&k.as_str()));
    let g = |id: &str| genre_index(id).is_some_and(|i| genres & (1 << i) != 0);
    let mut moods = 0u16;
    for m in MOODS {
        let by_words = has(mood_words(m));
        let by_genre = match m {
            Mood::FeelGood => {
                (g("comedy") || g("family") || g("romance"))
                    && !(g("horror") || g("thriller") || g("crime") || g("history"))
            }
            Mood::MindBending => g("scifi") && g("mystery"),
            Mood::EdgeOfSeat => g("thriller"),
            Mood::Witty => g("comedy") && has(&["sitcom", "satire", "dark comedy", "parody"]),
            Mood::Heartfelt => g("drama") && (g("romance") || g("family")),
            Mood::Dark => g("horror"),
            Mood::Gritty => {
                g("crime")
                    && (g("drama") || g("thriller"))
                    && has(&["violence", "murder", "police", "drugs"])
            }
            Mood::Quirky => false,
        };
        if by_words || by_genre {
            moods |= 1 << m as u16;
        }
    }
    let mut themes = 0u32;
    for t in THEMES {
        if has(theme_words(t)) {
            themes |= 1 << t as u32;
        }
    }
    (moods, themes)
}

/// A film's country when TMDB gave none: from its language, where that says it.
fn origin_from_language(lang: &str) -> Option<&'static str> {
    Some(match lang {
        "ko" => "KR",
        "ja" => "JP",
        "fr" => "FR",
        "hi" | "ta" | "te" | "ml" | "kn" => "IN",
        "da" => "DK",
        "sv" => "SE",
        "no" | "nb" => "NO",
        "fi" => "FI",
        "de" => "DE",
        "it" => "IT",
        "zh" | "cn" => "CN",
        "th" => "TH",
        "tr" => "TR",
        _ => return None,
    })
}

#[derive(Default)]
pub struct Index {
    pub facets: Vec<Facet>,
    by_id: HashMap<i64, usize>,
    /// Every keyword the library has (see `tree`), the titles that have it, and the nodes worked out so far.
    slugs: Vec<tree::Slug>,
    slug_ix: HashMap<String, u32>,
    memo: Mutex<HashMap<String, Arc<Vec<u32>>>>,
}

impl Index {
    pub fn get(&self, id: i64) -> Option<&Facet> {
        self.by_id.get(&id).map(|&i| &self.facets[i])
    }
}

type Extra = (
    i64,
    Vec<String>,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<i32>,
    Option<String>,
    Option<String>,
);

async fn build(pool: &PgPool, u: &Universe) -> Result<Index, sqlx::Error> {
    let ids: Vec<i64> = u.items.iter().map(|i| i.id).collect();
    let mut extra: HashMap<i64, Extra> = HashMap::new();
    for chunk in ids.chunks(10_000) {
        let rows: Vec<Extra> = sqlx::query_as(
            "SELECT id,
                    ARRAY(SELECT lower(k) FROM jsonb_array_elements_text(CASE WHEN jsonb_typeof(metadata->'keywords') = 'array' THEN metadata->'keywords' ELSE '[]'::jsonb END) k),
                    CASE WHEN jsonb_typeof(metadata->'originCountry') = 'array' THEN metadata->'originCountry'->>0 END,
                    metadata->>'originalLanguage',
                    CASE WHEN jsonb_typeof(metadata->'runtimeMs') = 'number' THEN (metadata->>'runtimeMs')::bigint END,
                    CASE WHEN jsonb_typeof(metadata->'tmdbEpisodes') = 'number' THEN (metadata->>'tmdbEpisodes')::int END,
                    metadata->>'status',
                    metadata->>'lastAirDate'
               FROM titles WHERE id = ANY($1)",
        )
        .bind(chunk)
        .fetch_all(pool)
        .await?;
        extra.extend(rows.into_iter().map(|r| (r.0, r)));
    }
    let today = Utc::now().date_naive();
    let mut idx = Index::default();
    for it in &u.items {
        let Some((_, kw, country, lang, runtime_ms, episodes, status, last_air)) =
            extra.remove(&it.id)
        else {
            continue;
        };
        let (moods, themes) = tone(it.genres, &kw);
        let kws = tree::intern(&mut idx, &kw);
        let origin = country.filter(|c| !c.is_empty()).or_else(|| {
            lang.as_deref()
                .and_then(origin_from_language)
                .map(str::to_string)
        });
        let runtime_min = runtime_ms
            .map(|ms| (ms / 60_000) as i32)
            .filter(|m| *m > 0)
            .or(it.runtime_min);
        let ended = matches!(status.as_deref(), Some("Ended" | "Canceled"));
        let aired_days = (!ended)
            .then(|| {
                last_air
                    .as_deref()
                    .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
            })
            .flatten()
            .map(|d| (today - d).num_days());
        idx.by_id.insert(it.id, idx.facets.len());
        idx.facets.push(Facet {
            id: it.id,
            show: it.show,
            year: it.year,
            genres: it.genres,
            moods,
            themes,
            origin,
            runtime_min,
            episodes,
            ended,
            rating: it.rating,
            refs: it.refs,
            watchers: it.watchers,
            added_days: it.added_days,
            aired_days,
            kw: kws,
        });
    }
    tree::finish(&mut idx);
    Ok(idx)
}

const INDEX_TTL: Duration = Duration::from_secs(600);

/// The index for this database, built from Discover's library and kept ten minutes.
pub async fn index(pool: &PgPool, u: &Universe) -> Result<Arc<Index>, ApiError> {
    type Cache = Mutex<HashMap<String, (Instant, Arc<Index>)>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let key = pool
        .connect_options()
        .get_database()
        .unwrap_or("")
        .to_string();
    let cache = CACHE.get_or_init(Default::default);
    if let Some((at, i)) = cache.lock().unwrap().get(&key) {
        if at.elapsed() < INDEX_TTL && i.facets.len() == u.items.len() {
            return Ok(i.clone());
        }
    }
    let i = Arc::new(build(pool, u).await?);
    cache
        .lock()
        .unwrap()
        .insert(key, (Instant::now(), i.clone()));
    Ok(i)
}

// ---- the categories ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Group {
    Genres,
    Moods,
    MadeIn,
    Length,
    Collections,
    /// Every keyword the library has, most titles first (see `tree`).
    Topics,
    Decades,
    /// Home rows and pages, not listed in the sheet.
    More,
}

impl Group {
    fn name(self) -> &'static str {
        match self {
            Group::Genres => "Genres",
            Group::Moods => "Moods",
            Group::MadeIn => "Made in",
            Group::Length => "How long you have",
            Group::Collections => "Collections",
            Group::Topics => "Topics",
            Group::Decades => "Decades",
            Group::More => "More",
        }
    }
}

/// Films only, shows only, or both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Only {
    Any,
    Films,
    Shows,
}

pub struct Category {
    pub id: &'static str,
    pub name: &'static str,
    pub group: Group,
    pub only: Only,
    /// The line under a row: why it's there.
    pub why: &'static str,
    /// The page's description.
    pub about: &'static str,
    pub test: fn(&Facet) -> bool,
    /// TMDB's discover for what the library lacks: genre chip ids (`discover::GENRES`) and a
    /// country, or nothing when TMDB can't say (moods, lengths).
    pub tmdb: (&'static [&'static str], Option<&'static str>),
}

macro_rules! cat {
    ($id:expr, $name:expr, $group:ident, $only:ident, $why:expr, $about:expr, $test:expr) => {
        cat!($id, $name, $group, $only, $why, $about, $test, (&[], None))
    };
    ($id:expr, $name:expr, $group:ident, $only:ident, $why:expr, $about:expr, $test:expr, $tmdb:expr) => {
        Category {
            id: $id,
            name: $name,
            group: Group::$group,
            only: Only::$only,
            why: $why,
            about: $about,
            test: $test,
            tmdb: $tmdb,
        }
    };
}

pub static CATEGORIES: &[Category] = &[
    // genres
    cat!(
        "action",
        "Action",
        Genres,
        Any,
        "Big set pieces",
        "Chases, fights and big set pieces.",
        |f| f.genre("action"),
        (&["action"], None)
    ),
    cat!(
        "anime",
        "Anime",
        Genres,
        Any,
        "Made in Japan, drawn by hand",
        "Japanese animation, series and films.",
        |f| f.genre("animation") && f.origin_in(&["JP"]),
        (&["animation"], Some("JP"))
    ),
    cat!(
        "comedies",
        "Comedies",
        Genres,
        Any,
        "For a laugh",
        "Sitcoms, romcoms and everything in between.",
        |f| f.genre("comedy"),
        (&["comedy"], None)
    ),
    cat!(
        "crime",
        "Crime",
        Genres,
        Any,
        "Cops, crooks and cases",
        "Detectives, gangsters and the people who cross them.",
        |f| f.genre("crime"),
        (&["crime"], None)
    ),
    cat!(
        "documentaries",
        "Documentaries",
        Genres,
        Any,
        "True stories, told straight",
        "Real people, real events.",
        |f| f.genre("documentary"),
        (&["documentary"], None)
    ),
    cat!(
        "dramas",
        "Dramas",
        Genres,
        Any,
        "Stories with weight",
        "Stories with weight.",
        |f| f.genre("drama"),
        (&["drama"], None)
    ),
    cat!(
        "fantasy",
        "Fantasy",
        Genres,
        Any,
        "Other worlds",
        "Magic, myths and other worlds.",
        |f| f.genre("fantasy"),
        (&["fantasy"], None)
    ),
    cat!(
        "horror",
        "Horror",
        Genres,
        Any,
        "Lights off",
        "Scares, slashers and things that go bump.",
        |f| f.genre("horror"),
        (&["horror"], None)
    ),
    cat!(
        "kids",
        "Kids & family",
        Genres,
        Any,
        "Everyone on the couch",
        "For the whole family.",
        |f| f.genre("family"),
        (&["family"], None)
    ),
    cat!(
        "reality",
        "Reality",
        Genres,
        Shows,
        "Real people, real stakes",
        "Competitions, dating shows and real lives.",
        |f| f.genre("reality"),
        (&["reality"], None)
    ),
    cat!(
        "romance",
        "Romance",
        Genres,
        Any,
        "Love stories",
        "Love stories, happy endings optional.",
        |f| f.genre("romance"),
        (&["romance"], None)
    ),
    cat!(
        "scifi",
        "Sci-fi",
        Genres,
        Any,
        "The future, and further",
        "Space, time and the future.",
        |f| f.genre("scifi"),
        (&["scifi"], None)
    ),
    cat!(
        "thrillers",
        "Thrillers",
        Genres,
        Any,
        "Edge of your seat",
        "Tension from the first scene.",
        |f| f.genre("thriller"),
        (&["thriller"], None)
    ),
    // finer than a genre: sub-genres from keywords and genre pairs
    cat!(
        "rom-coms",
        "Rom-coms",
        Genres,
        Any,
        "Love, with laughs",
        "Romantic comedies.",
        |f| f.genre("romance") && f.genre("comedy")
    ),
    cat!(
        "action-comedies",
        "Action comedies",
        Genres,
        Any,
        "Explosions and one-liners",
        "Big action that doesn't take itself seriously.",
        |f| f.genre("action") && f.genre("comedy")
    ),
    cat!(
        "teen-dramas",
        "Teen dramas",
        Genres,
        Any,
        "Growing up, loudly",
        "Friendships, firsts and high school.",
        |f| f.theme(Theme::ComingOfAge) && f.genre("drama")
    ),
    cat!(
        "animation",
        "Animation",
        Genres,
        Any,
        "Drawn and rendered",
        "Animated films and series, anime aside.",
        |f| f.genre("animation") && !f.origin_in(&["JP"])
    ),
    cat!(
        "mysteries",
        "Whodunits",
        Genres,
        Any,
        "Who did it?",
        "Murder mysteries and puzzles to solve.",
        |f| f.theme(Theme::Whodunit) || (f.genre("mystery") && f.genre("crime"))
    ),
    cat!(
        "spies",
        "Spies",
        Genres,
        Any,
        "Secret agents and double crosses",
        "Espionage, spy games and secret services.",
        |f| f.theme(Theme::Spies)
    ),
    cat!(
        "legal",
        "Courtroom & legal",
        Genres,
        Any,
        "Order in the court",
        "Lawyers, trials and verdicts.",
        |f| f.theme(Theme::Legal)
    ),
    cat!(
        "medical",
        "Medical dramas",
        Genres,
        Any,
        "Life and death on the ward",
        "Hospitals, doctors and emergencies.",
        |f| f.theme(Theme::Medical)
    ),
    cat!(
        "war",
        "War & military",
        Genres,
        Any,
        "Soldiers and battlefields",
        "War stories and the military.",
        |f| f.theme(Theme::War)
    ),
    cat!(
        "westerns",
        "Westerns",
        Genres,
        Any,
        "Saddle up",
        "Cowboys, outlaws and the wild west.",
        |f| f.theme(Theme::Western)
    ),
    cat!(
        "musicals",
        "Musicals & music",
        Genres,
        Any,
        "Sing along",
        "Musicals, bands and concerts.",
        |f| f.theme(Theme::Musical)
    ),
    cat!(
        "martial-arts",
        "Martial arts",
        Genres,
        Any,
        "Fists and swords",
        "Kung fu, karate and fight choreography.",
        |f| f.theme(Theme::MartialArts)
    ),
    cat!(
        "zombies",
        "Zombies",
        Genres,
        Any,
        "The dead walk",
        "Zombie outbreaks and the people left.",
        |f| f.theme(Theme::Zombies)
    ),
    cat!(
        "ghosts",
        "Ghosts & hauntings",
        Genres,
        Any,
        "Something is in the house",
        "Haunted houses and restless spirits.",
        |f| f.theme(Theme::Ghosts)
    ),
    cat!(
        "slashers",
        "Slashers",
        Genres,
        Any,
        "Masks and knives",
        "Slasher horror.",
        |f| f.theme(Theme::Slashers)
    ),
    cat!(
        "monsters",
        "Monsters & creatures",
        Genres,
        Any,
        "Big, scaly and angry",
        "Monsters, kaiju and creature features.",
        |f| f.theme(Theme::Monsters)
    ),
    cat!(
        "space-adventures",
        "Space adventures",
        Genres,
        Any,
        "Out among the stars",
        "Spaceships, astronauts and other planets.",
        |f| f.theme(Theme::Space) && f.genre("scifi")
    ),
    // moods
    cat!(
        "feel-good",
        "Feel-good",
        Moods,
        Any,
        "Guaranteed to cheer you up",
        "Warm, funny and easy to love.",
        |f| f.mood(Mood::FeelGood)
    ),
    cat!(
        "gritty",
        "Gritty",
        Moods,
        Any,
        "Rough edges",
        "Hard-edged stories of crime and survival.",
        |f| f.mood(Mood::Gritty)
    ),
    cat!(
        "mind-bending",
        "Mind-bending",
        Moods,
        Any,
        "Twisty and clever",
        "Time loops, twists and big ideas.",
        |f| f.mood(Mood::MindBending)
    ),
    cat!(
        "witty",
        "Witty",
        Moods,
        Any,
        "Sharp and funny",
        "Sharp writing and dry humour.",
        |f| f.mood(Mood::Witty)
    ),
    cat!(
        "edge-of-your-seat",
        "Edge of your seat",
        Moods,
        Any,
        "Tense from the start",
        "Tense, fast and hard to stop.",
        |f| f.mood(Mood::EdgeOfSeat)
    ),
    cat!(
        "heartfelt",
        "Heartfelt",
        Moods,
        Any,
        "Bring tissues",
        "Stories that stay with you.",
        |f| f.mood(Mood::Heartfelt)
    ),
    cat!(
        "dark",
        "Dark",
        Moods,
        Any,
        "Not for the faint-hearted",
        "Bleak, sinister and gripping.",
        |f| f.mood(Mood::Dark)
    ),
    cat!(
        "quirky",
        "Quirky",
        Moods,
        Any,
        "A bit off-beat",
        "Odd, eccentric and charming.",
        |f| f.mood(Mood::Quirky)
    ),
    // made in
    cat!(
        "australia",
        "Australia",
        MadeIn,
        Any,
        "Made in Australia",
        "Made in Australia.",
        |f| f.origin_in(&["AU"]),
        (&[], Some("AU"))
    ),
    cat!(
        "britain",
        "Britain",
        MadeIn,
        Any,
        "Made in Britain",
        "Made in Britain.",
        |f| f.origin_in(&["GB"]),
        (&[], Some("GB"))
    ),
    cat!(
        "korea",
        "Korea",
        MadeIn,
        Any,
        "Made in Korea",
        "Made in South Korea.",
        |f| f.origin_in(&["KR"]),
        (&[], Some("KR"))
    ),
    cat!(
        "japan",
        "Japan",
        MadeIn,
        Any,
        "Made in Japan",
        "Made in Japan.",
        |f| f.origin_in(&["JP"]),
        (&[], Some("JP"))
    ),
    cat!(
        "spain",
        "Spain",
        MadeIn,
        Any,
        "Made in Spain",
        "Made in Spain.",
        |f| f.origin_in(&["ES"]),
        (&[], Some("ES"))
    ),
    cat!(
        "france",
        "France",
        MadeIn,
        Any,
        "Made in France",
        "Made in France.",
        |f| f.origin_in(&["FR"]),
        (&[], Some("FR"))
    ),
    cat!(
        "scandinavia",
        "Scandinavia",
        MadeIn,
        Any,
        "Nordic noir and more",
        "Made in Denmark, Sweden, Norway, Finland and Iceland.",
        |f| f.origin_in(&["DK", "SE", "NO", "FI", "IS"]),
        (&[], Some("DK|SE|NO|FI|IS"))
    ),
    cat!(
        "india",
        "India",
        MadeIn,
        Any,
        "Made in India",
        "Made in India.",
        |f| f.origin_in(&["IN"]),
        (&[], Some("IN"))
    ),
    // how long you have
    cat!(
        "under-90",
        "Movies under 90 minutes",
        Length,
        Films,
        "Short enough for a weeknight",
        "Films you can finish on a weeknight.",
        |f| !f.show && f.runtime_min.is_some_and(|m| (40..90).contains(&m))
    ),
    cat!(
        "over-2-hours",
        "Over 2 hours",
        Length,
        Films,
        "Settle in",
        "Films to settle in for.",
        |f| !f.show && f.runtime_min.is_some_and(|m| m >= 120)
    ),
    cat!(
        "30-minute-laughs",
        "30-minute laughs",
        Length,
        Shows,
        "Half an hour at a time",
        "Comedies in half-hour episodes.",
        |f| f.show && f.genre("comedy") && f.runtime_min.is_some_and(|m| m <= 35)
    ),
    cat!(
        "one-night",
        "Watch in one night",
        Length,
        Shows,
        "Start to finish tonight",
        "Whole series under five hours.",
        |f| f.show && f.ended && f.hours().is_some_and(|h| h <= 5.0)
    ),
    cat!(
        "one-weekend",
        "Watch in one weekend",
        Length,
        Shows,
        "Short series you can finish by Sunday night",
        "Short series you can finish by Sunday night.",
        |f| f.show && f.ended && f.hours().is_some_and(|h| h > 5.0 && h <= 14.0)
    ),
    cat!(
        "limited-series",
        "Limited series",
        Length,
        Shows,
        "One story, one season",
        "One story, told in one season.",
        |f| f.show
            && (f.theme(Theme::Miniseries) || (f.ended && f.episodes.is_some_and(|e| e <= 10)))
    ),
    // collections
    cat!(
        "80s",
        "Totally awesome '80s",
        Collections,
        Any,
        "Released 1980 to 1989",
        "Released 1980 to 1989.",
        |f| f.in_years(1980, 1989)
    ),
    cat!(
        "90s",
        "Nostalgic '90s",
        Collections,
        Any,
        "Released 1990 to 1999",
        "Released 1990 to 1999.",
        |f| f.in_years(1990, 1999)
    ),
    cat!(
        "book-adaptations",
        "Book adaptations",
        Collections,
        Any,
        "Read the book? Watch it too",
        "Films and shows based on books.",
        |f| f.theme(Theme::Book)
    ),
    cat!(
        "true-crime",
        "True crime",
        Collections,
        Any,
        "It really happened",
        "Real cases, real people.",
        |f| f.theme(Theme::TrueCrime) || (f.genre("documentary") && f.genre("crime")),
        (&["documentary", "crime"], None)
    ),
    cat!(
        "stand-up",
        "Stand-up",
        Collections,
        Any,
        "One mic, big laughs",
        "Stand-up comedy specials.",
        |f| f.theme(Theme::StandUp)
    ),
    cat!(
        "acclaimed",
        "Award winners",
        Collections,
        Any,
        "The ones critics loved",
        "Rated 8 or more, and loved by critics and viewers.",
        |f| f.rated(8.0) && f.refs >= 3
    ),
    cat!(
        "superheroes",
        "Superheroes",
        Collections,
        Any,
        "Capes optional",
        "Heroes with powers, and the villains who test them.",
        |f| f.theme(Theme::Superhero)
    ),
    cat!(
        "hidden-gems",
        "Hidden gems",
        Collections,
        Any,
        "Rated highly, never played here",
        "Rated highly, and nobody here has watched them yet.",
        |f| f.rated(7.3) && f.watchers == 0 && f.refs <= 6
    ),
    // more: Home rows and their pages
    cat!(
        "gritty-crime-dramas",
        "Gritty crime dramas",
        More,
        Any,
        "From your Crime and Drama picks",
        "Gangsters, detectives and the people who cross them.",
        |f| f.genre("crime") && f.genre("drama") && (f.mood(Mood::Gritty) || f.mood(Mood::Dark)),
        (&["crime"], None)
    ),
    cat!(
        "british-tv",
        "Binge-worthy British TV",
        More,
        Shows,
        "Made in Britain, rated well",
        "Made in Britain and rated well.",
        |f| f.show && f.origin_in(&["GB"]) && f.rated(7.3),
        (&[], Some("GB"))
    ),
    cat!(
        "mind-bending-scifi",
        "Mind-bending sci-fi",
        More,
        Any,
        "Twists, time and big ideas",
        "Sci-fi that bends your brain.",
        |f| f.genre("scifi") && f.mood(Mood::MindBending),
        (&["scifi"], None)
    ),
    cat!(
        "feel-good-comedies",
        "Feel-good comedies",
        More,
        Any,
        "Guaranteed to cheer you up",
        "Comedies that leave you smiling.",
        |f| f.genre("comedy") && f.mood(Mood::FeelGood),
        (&["comedy"], None)
    ),
    cat!(
        "dark-thrillers",
        "Dark thrillers",
        More,
        Any,
        "Lights off, phone down",
        "Thrillers with a dark streak.",
        |f| f.genre("thriller") && f.mood(Mood::Dark),
        (&["thriller"], None)
    ),
    cat!(
        "korean-dramas",
        "Korean dramas",
        More,
        Shows,
        "K-dramas worth the hype",
        "Drama series from South Korea.",
        |f| f.show && f.genre("drama") && f.origin_in(&["KR"]),
        (&["drama"], Some("KR"))
    ),
    cat!(
        "heartfelt-dramas",
        "Heartfelt dramas",
        More,
        Any,
        "Bring tissues",
        "Dramas that stay with you.",
        |f| f.genre("drama") && f.mood(Mood::Heartfelt),
        (&["drama"], None)
    ),
    cat!(
        "action-thrillers",
        "Edge-of-your-seat action",
        More,
        Any,
        "Tense from the start",
        "Action that doesn't let up.",
        |f| f.genre("action") && f.mood(Mood::EdgeOfSeat),
        (&["action"], None)
    ),
    cat!(
        "witty-sitcoms",
        "Witty sitcoms",
        More,
        Shows,
        "Sharp and funny",
        "Sitcoms with sharp writing.",
        |f| f.show && f.genre("comedy") && f.mood(Mood::Witty),
        (&["comedy"], None)
    ),
    cat!(
        "2000s",
        "Back to the 2000s",
        More,
        Any,
        "Released 2000 to 2009",
        "Released 2000 to 2009.",
        |f| f.in_years(2000, 2009)
    ),
];

pub fn by_id(id: &str) -> Option<&'static Category> {
    CATEGORIES.iter().find(|c| c.id == id)
}

/// The chips that narrow a category down: where it's from, themes and moods.
/// A chip: its id, its name and its test.
type Narrow = (&'static str, &'static str, fn(&Facet) -> bool);

static NARROW: &[Narrow] = &[
    ("british", "British", |f| f.origin_in(&["GB"])),
    ("american", "American", |f| f.origin_in(&["US"])),
    ("korean", "Korean", |f| f.origin_in(&["KR"])),
    ("australian", "Australian", |f| f.origin_in(&["AU"])),
    ("japanese", "Japanese", |f| f.origin_in(&["JP"])),
    ("gangsters", "Gangsters", |f| f.theme(Theme::Gangsters)),
    ("detectives", "Detectives", |f| f.theme(Theme::Detectives)),
    ("heists", "Heists", |f| f.theme(Theme::Heists)),
    ("true-events", "Based on true events", |f| {
        f.theme(Theme::TrueStory)
    }),
    ("books", "Based on books", |f| f.theme(Theme::Book)),
    ("small-towns", "Small towns", |f| f.theme(Theme::SmallTown)),
    ("time-travel", "Time travel", |f| f.theme(Theme::TimeTravel)),
    ("space", "Space", |f| f.theme(Theme::Space)),
    ("dystopia", "Dystopia", |f| f.theme(Theme::Dystopia)),
    ("serial-killers", "Serial killers", |f| {
        f.theme(Theme::SerialKiller)
    }),
    ("coming-of-age", "Coming of age", |f| {
        f.theme(Theme::ComingOfAge)
    }),
    ("period", "Period pieces", |f| f.theme(Theme::Period)),
    ("sports", "Sports", |f| f.theme(Theme::Sports)),
    ("christmas", "Christmas", |f| f.theme(Theme::Christmas)),
    ("dark", "Dark", |f| f.mood(Mood::Dark)),
    ("witty", "Witty", |f| f.mood(Mood::Witty)),
    ("feel-good", "Feel-good", |f| f.mood(Mood::FeelGood)),
];

/// "All", "Shows" or "Movies" in the apps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    All,
    Shows,
    Movies,
}

impl Kind {
    fn ok(self, f: &Facet) -> bool {
        match self {
            Kind::All => true,
            Kind::Shows => f.show,
            Kind::Movies => !f.show,
        }
    }
}

impl Category {
    pub fn matches(&self, f: &Facet) -> bool {
        match self.only {
            Only::Films if f.show => false,
            Only::Shows if !f.show => false,
            _ => (self.test)(f),
        }
    }
}

/// Best first: well rated, known here, a little of what's new, and a daily shuffle so the same
/// row doesn't open the same way every day.
pub fn score(f: &Facet, seed: u64) -> f32 {
    let rating = f.rating.unwrap_or(6.0);
    let known = (1.0 + f.refs as f32).ln() / 3.0;
    let fresh = if f.added_days < 30.0 { 0.4 } else { 0.0 };
    rating + known + fresh + discover::noise(f.id, seed) * 0.8
}

// ---- the sheet --------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CategoryRef {
    pub id: String,
    pub name: String,
    pub count: usize,
    /// There may be sub-categories to drill into (`GET /categories/tree?parent=<id>`).
    pub has_children: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CategoryGroup {
    pub id: Group,
    pub name: String,
    pub items: Vec<CategoryRef>,
}

/// Every listed category with how many titles this profile can see in it; empty ones left out.
pub fn sheet(idx: &Index, ok: &dyn Fn(i64) -> bool, kind: Kind) -> Vec<CategoryGroup> {
    let mut groups: Vec<CategoryGroup> = vec![];
    for c in CATEGORIES.iter().filter(|c| c.group != Group::More) {
        if (kind == Kind::Shows && c.only == Only::Films)
            || (kind == Kind::Movies && c.only == Only::Shows)
        {
            continue;
        }
        let count = idx
            .facets
            .iter()
            .filter(|f| kind.ok(f) && c.matches(f) && ok(f.id))
            .count();
        if count == 0 {
            continue;
        }
        let r = CategoryRef {
            id: c.id.into(),
            name: c.name.into(),
            count,
            has_children: count >= tree::MIN_TITLES * 2,
        };
        match groups.iter_mut().find(|g| g.id == c.group) {
            Some(g) => g.items.push(r),
            None => groups.push(CategoryGroup {
                id: c.group,
                name: c.group.name().into(),
                items: vec![r],
            }),
        }
    }
    groups
}

// ---- a category's page ------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sort {
    /// Best rated (the shuffle aside), the default.
    #[default]
    Best,
    Newest,
    Added,
    Name,
}

#[derive(Deserialize, Default)]
struct PageQuery {
    #[serde(default)]
    kind: Kind,
    /// A narrow-it-down chip's id.
    with: Option<String>,
    #[serde(default)]
    sort: Sort,
    limit: Option<usize>,
    cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryPage {
    pub id: String,
    pub name: String,
    pub description: String,
    /// The library's count with the filters, and what TMDB has that it doesn't (an estimate).
    pub library_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_count: Option<i64>,
    /// Shows or films only (no All/Shows/Movies switch then).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub only: Option<&'static str>,
    pub narrow: Vec<CategoryRef>,
    pub items: Vec<TitleCard>,
    pub next_cursor: Option<String>,
    /// First page only: popular titles in this category the library doesn't have.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub to_request: Vec<RequestSuggestion>,
}

/// The ids in a category for this profile, best first (or by `sort`), with what may narrow it.
#[allow(clippy::too_many_arguments)]
fn members(
    idx: &Index,
    c: &Category,
    ok: &dyn Fn(i64) -> bool,
    kind: Kind,
    with: Option<&str>,
    sort: Sort,
    seed: u64,
    names: &HashMap<i64, String>,
) -> (Vec<i64>, Vec<CategoryRef>) {
    let all: Vec<&Facet> = idx
        .facets
        .iter()
        .filter(|f| kind.ok(f) && c.matches(f) && ok(f.id))
        .collect();
    // chips that split it in a useful way: at least 4 titles, and not all of them
    let mut narrow: Vec<CategoryRef> = NARROW
        .iter()
        .filter_map(|(id, name, test)| {
            let n = all.iter().filter(|f| test(f)).count();
            (n >= 4 && n < all.len()).then(|| CategoryRef {
                id: (*id).into(),
                name: (*name).into(),
                count: n,
                has_children: false,
            })
        })
        .collect();
    narrow.sort_by(|a, b| b.count.cmp(&a.count).then(a.name.cmp(&b.name)));
    narrow.truncate(8);
    let test = with
        .and_then(|w| NARROW.iter().find(|n| n.0 == w))
        .map(|n| n.2);
    let chosen: Vec<&Facet> = all
        .into_iter()
        .filter(|f| test.is_none_or(|t| t(f)))
        .collect();
    (sorted_ids(chosen, sort, seed, names), narrow)
}

/// Titles in the order a page asks for.
fn sorted_ids(
    mut chosen: Vec<&Facet>,
    sort: Sort,
    seed: u64,
    names: &HashMap<i64, String>,
) -> Vec<i64> {
    match sort {
        Sort::Best => chosen.sort_by(|a, b| score(b, seed).total_cmp(&score(a, seed))),
        Sort::Newest => chosen.sort_by(|a, b| b.year.cmp(&a.year).then(b.id.cmp(&a.id))),
        Sort::Added => chosen.sort_by(|a, b| a.added_days.total_cmp(&b.added_days)),
        Sort::Name => chosen.sort_by(|a, b| {
            let n = |f: &Facet| {
                names
                    .get(&f.id)
                    .map(|s| s.to_lowercase())
                    .unwrap_or_default()
            };
            n(a).cmp(&n(b))
        }),
    }
    chosen.into_iter().map(|f| f.id).collect()
}

/// Popular titles in a category that the library lacks (TMDB's discover), for profiles that may
/// request; with how many TMDB knows of.
async fn to_request(
    state: &ApiState,
    a: &Authed,
    c: &Category,
    kind: Kind,
    u: &Universe,
    seen: &HashSet<(bool, i64)>,
) -> Result<(Vec<RequestSuggestion>, Option<i64>), ApiError> {
    let (genres, country) = c.tmdb;
    if genres.is_empty() && country.is_none() {
        return Ok((vec![], None));
    }
    let (movies, series) = crate::requests::requestable_kinds(state, a).await?;
    let films = movies && c.only != Only::Shows && kind != Kind::Shows;
    let shows = series && c.only != Only::Films && kind != Kind::Movies;
    let mut out = vec![];
    let mut total = 0i64;
    for tv in [false, true] {
        if (tv && !shows) || (!tv && !films) {
            continue;
        }
        let ids: Vec<&str> = genres
            .iter()
            .filter_map(|g| {
                let (m, t) = discover_wanted::tmdb_genres(g);
                if tv {
                    t
                } else {
                    m
                }
            })
            .collect();
        if !genres.is_empty() && ids.is_empty() {
            continue;
        }
        let with = ids.join(",");
        let mut q: Vec<(&str, &str)> = vec![
            ("sort_by", "popularity.desc"),
            ("vote_count.gte", if tv { "100" } else { "200" }),
        ];
        if !with.is_empty() {
            q.push(("with_genres", &with));
        }
        if let Some(cn) = country {
            q.push(("with_origin_country", cn));
        }
        let path = if tv {
            "/discover/tv"
        } else {
            "/discover/movie"
        };
        let Some(v) = discover_wanted::tmdb_get(state, path, &q).await else {
            continue;
        };
        total += v
            .get("total_results")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0);
        out.push(discover_wanted::suggestions(state, &v, Some(tv)));
    }
    let mut picked: Vec<RequestSuggestion> = vec![];
    let mut taken = HashSet::new();
    let mut lists: Vec<std::vec::IntoIter<RequestSuggestion>> =
        out.into_iter().map(Vec::into_iter).collect();
    // take turns between films and shows
    while picked.len() < 15 && !lists.is_empty() {
        lists.retain_mut(|l| match l.next() {
            Some(s) => {
                let key = (s.media_type == "tv", s.tmdb_id);
                if !u.has_tmdb(key.0, key.1) && !seen.contains(&key) && taken.insert(key) {
                    picked.push(s);
                }
                true
            }
            None => false,
        });
    }
    Ok((picked, (total > 0).then_some(total)))
}

async fn page(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Query(pq): Query<PageQuery>,
) -> Result<Json<CategoryPage>, ApiError> {
    let q = state.qa(&a).await?;
    let u = discover::universe(q.pool).await?;
    let idx = index(q.pool, &u).await?;
    let allowed = discover::allowed_fn(&q);
    let ok = |id: i64| u.get(id).is_some_and(&allowed);
    let limit = pq.limit.unwrap_or(60).clamp(1, 200);
    let offset: usize = match pq.cursor.as_deref() {
        None | Some("") => 0,
        Some(c) => c.parse().map_err(|_| ApiError::bad_request("bad cursor"))?,
    };
    let names: HashMap<i64, String> = if pq.sort == Sort::Name {
        sqlx::query_as::<_, (i64, String)>(
            "SELECT id, sort_name FROM titles WHERE kind IN ('movie', 'show')",
        )
        .fetch_all(q.pool)
        .await?
        .into_iter()
        .collect()
    } else {
        HashMap::new()
    };
    let seed = discover::day_seed(a.profile);
    let Some(c) = by_id(&id) else {
        // a narrower node (`action.kw-heist`), a topic or a decade: its titles are the ones in all of its parts
        let set =
            tree::members(&idx, &id).ok_or_else(|| ApiError::not_found("no such category"))?;
        let (name, path) =
            tree::describe(&idx, &id).ok_or_else(|| ApiError::not_found("no such category"))?;
        let chosen: Vec<&Facet> = set
            .iter()
            .map(|&p| &idx.facets[p as usize])
            .filter(|f| pq.kind.ok(f) && ok(f.id))
            .collect();
        let ids = sorted_ids(chosen, pq.sort, seed, &names);
        let slice: Vec<i64> = ids.iter().skip(offset).take(limit).copied().collect();
        let items = q.title_cards(&slice, a.profile).await?;
        let more = ids.len() > offset + limit;
        let about = path
            .iter()
            .map(|p| p.1.as_str())
            .chain(std::iter::once(name.as_str()))
            .collect::<Vec<_>>()
            .join(" > ");
        return Ok(Json(CategoryPage {
            id,
            name,
            description: about,
            library_count: ids.len(),
            request_count: None,
            only: None,
            narrow: vec![],
            items,
            next_cursor: more.then(|| (offset + limit).to_string()),
            to_request: vec![],
        }));
    };
    let (ids, narrow) = members(
        &idx,
        c,
        &ok,
        pq.kind,
        pq.with.as_deref(),
        pq.sort,
        seed,
        &names,
    );
    let slice: Vec<i64> = ids.iter().skip(offset).take(limit).copied().collect();
    let items = q.title_cards(&slice, a.profile).await?;
    let more = ids.len() > offset + limit;
    let (to_request, request_count) = if offset == 0 && state.enricher.is_some() {
        let sig = discover::signals(q.pool, a.profile).await?;
        to_request(&state, &a, c, pq.kind, &u, &sig.outside_seen).await?
    } else {
        (vec![], None)
    };
    Ok(Json(CategoryPage {
        id: c.id.into(),
        name: c.name.into(),
        description: c.about.into(),
        library_count: ids.len(),
        request_count,
        only: match c.only {
            Only::Any => None,
            Only::Films => Some("movies"),
            Only::Shows => Some("shows"),
        },
        narrow,
        items,
        next_cursor: more.then(|| (offset + limit).to_string()),
        to_request,
    }))
}

#[derive(Deserialize, Default)]
struct SheetQuery {
    #[serde(default)]
    kind: Kind,
}

async fn list(
    State(state): State<ApiState>,
    a: Authed,
    Query(sq): Query<SheetQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let q = state.qa(&a).await?;
    let u = discover::universe(q.pool).await?;
    let idx = index(q.pool, &u).await?;
    let allowed = discover::allowed_fn(&q);
    let ok = |id: i64| u.get(id).is_some_and(&allowed);
    let mut groups = sheet(&idx, &ok, sq.kind);
    for (g, nodes) in tree::extra_groups(&idx, (&ok, sq.kind)) {
        groups.push(CategoryGroup {
            id: g,
            name: g.name().into(),
            items: nodes
                .into_iter()
                .map(|n| CategoryRef {
                    id: n.id,
                    name: n.name,
                    count: n.count,
                    has_children: n.has_children,
                })
                .collect(),
        });
    }
    Ok(Json(serde_json::json!({ "groups": groups })))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct TreeQuery {
    #[serde(default)]
    kind: Kind,
    /// A group (`genres`, `topics`, `decades` ...) or a node id; nothing lists the groups.
    parent: Option<String>,
    q: Option<String>,
    cursor: Option<String>,
    limit: Option<usize>,
}

/// The tree a level at a time: no `parent` lists the groups with their first categories (the sheet), a group id lists
/// everything in it, a node id lists its sub-categories. Every node says whether it is hidden (by itself or above).
async fn tree_level(
    State(state): State<ApiState>,
    a: Authed,
    Query(tq): Query<TreeQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let q = state.qa(&a).await?;
    let u = discover::universe(q.pool).await?;
    let idx = index(q.pool, &u).await?;
    let allowed = discover::allowed_fn(&q);
    let ok = |id: i64| u.get(id).is_some_and(&allowed);
    let hidden: HashSet<String> = hidden_categories(q.pool, a.profile.0)
        .await?
        .into_iter()
        .collect();
    let vis: (&dyn Fn(i64) -> bool, Kind) = (&ok, tq.kind);
    let limit = tq.limit.unwrap_or(100).clamp(1, 500);
    let offset: usize = match tq.cursor.as_deref() {
        None | Some("") => 0,
        Some(c) => c.parse().map_err(|_| ApiError::bad_request("bad cursor"))?,
    };
    let page = |items: Vec<tree::Node>| {
        let total = items.len();
        let slice: Vec<tree::Node> = items.into_iter().skip(offset).take(limit).collect();
        let next = (total > offset + limit).then(|| (offset + limit).to_string());
        (slice, next)
    };
    if let Some(text) = tq.q.as_deref().filter(|t| !t.trim().is_empty()) {
        let found = tree::search(&idx, text, vis, &hidden, limit);
        return Ok(Json(serde_json::json!({ "items": found })));
    }
    let Some(parent) = tq.parent.as_deref().filter(|p| !p.is_empty()) else {
        // the groups: the sheet's, with the Topics and Decades first few
        let mut groups: Vec<serde_json::Value> = vec![];
        for g in sheet(&idx, &ok, tq.kind) {
            let items: Vec<tree::Node> = g
                .items
                .iter()
                .filter_map(|c| tree::node_for(&idx, &c.id, c.count, &hidden))
                .collect();
            groups.push(serde_json::json!({ "id": g.id, "name": g.name, "items": items }));
        }
        for (g, nodes) in tree::extra_groups(&idx, vis) {
            let items: Vec<tree::Node> = nodes
                .into_iter()
                .filter_map(|n| tree::node_for(&idx, &n.id, n.count, &hidden))
                .collect();
            groups.push(serde_json::json!({ "id": g, "name": g.name(), "items": items }));
        }
        return Ok(Json(serde_json::json!({ "groups": groups })));
    };
    let group = [
        Group::Genres,
        Group::Moods,
        Group::MadeIn,
        Group::Length,
        Group::Collections,
        Group::Topics,
        Group::Decades,
    ]
    .into_iter()
    .find(|g| {
        serde_json::to_value(g)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            == Some(parent.to_string())
            && by_id(parent).is_none()
    });
    if let Some(g) = group {
        let items: Vec<tree::Node> = match g {
            Group::Topics => tree::topics(&idx, vis, &hidden),
            Group::Decades => tree::decades(&idx, vis, &hidden),
            _ => sheet(&idx, &ok, tq.kind)
                .into_iter()
                .filter(|s| s.id == g)
                .flat_map(|s| s.items)
                .filter_map(|c| tree::node_for(&idx, &c.id, c.count, &hidden))
                .collect(),
        };
        let (items, next) = page(items);
        return Ok(Json(
            serde_json::json!({ "parent": { "id": g, "name": g.name() }, "items": items, "nextCursor": next }),
        ));
    }
    let (name, path) =
        tree::describe(&idx, parent).ok_or_else(|| ApiError::not_found("no such category"))?;
    let (items, total) = tree::children(&idx, parent, vis, &hidden, offset, limit)
        .ok_or_else(|| ApiError::not_found("no such category"))?;
    let count = tree::members(&idx, parent)
        .map(|m| tree::visible_count(&idx, &m, vis))
        .unwrap_or(0);
    let next = (total > offset + limit).then(|| (offset + limit).to_string());
    let (own, above) = tree::hidden_flags(&hidden, parent);
    Ok(Json(serde_json::json!({
        "parent": {
            "id": parent, "name": name, "count": count, "hidden": own, "hiddenAbove": above,
            "path": path.iter().map(|(id, n)| serde_json::json!({ "id": id, "name": n })).collect::<Vec<_>>(),
        },
        "items": items,
        "nextCursor": next,
    })))
}

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/categories", get(list))
        .route("/categories/hidden", get(hidden_list).put(hidden_set))
        .route("/categories/tree", get(tree_level))
        .route("/categories/:id", get(page))
}

// ---- hiding categories ------------------------------------------------------------------------

/// Titles a profile has hidden: what the profile's hide list matches, for `Q` to leave out of
/// Home, the libraries, search and every other list. `None` when nothing is hidden.
#[derive(Debug, Default)]
pub struct Hidden {
    pub ids: HashSet<i64>,
    /// ` AND t.id <> ALL('{..}')` for the SQL that lists titles as `t`.
    pub sql: String,
}

/// Only these can be hidden: a "Movies under 90 minutes" or a collection isn't a taste.
fn hideable(c: &Category) -> bool {
    matches!(c.group, Group::Genres | Group::Moods | Group::MadeIn)
}

/// The ids this profile has hidden, as stored: a sheet category (`anime`), a topic (`kw-heist`), a decade, or anything
/// narrower (`thrillers.kw-heist`). Ones the library no longer has a keyword for hide nothing and stay stored.
pub async fn hidden_categories(pool: &PgPool, profile: i64) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT category_id FROM profile_hidden_categories WHERE profile_id = $1 ORDER BY category_id",
    )
    .bind(profile)
    .fetch_all(pool)
    .await
}

/// Every film and show in any of these nodes (a parent holds all that is under it).
fn in_any(idx: &Index, ids: &[String]) -> HashSet<i64> {
    let mut out = HashSet::new();
    for id in ids {
        if !tree::hideable_node(idx, id) {
            continue;
        }
        if let Some(set) = tree::members(idx, id) {
            out.extend(set.iter().map(|&p| idx.facets[p as usize].id));
        }
    }
    out
}

pub async fn hidden_titles(pool: &PgPool, profile: i64) -> Result<Option<Arc<Hidden>>, ApiError> {
    let ids = hidden_categories(pool, profile).await?;
    if ids.is_empty() {
        return Ok(None);
    }
    let u = discover::universe(pool).await?;
    let idx = index(pool, &u).await?;
    let set = in_any(&idx, &ids);
    if set.is_empty() {
        return Ok(None);
    }
    let mut sorted: Vec<i64> = set.iter().copied().collect();
    sorted.sort_unstable();
    let list: Vec<String> = sorted.iter().map(i64::to_string).collect();
    let sql = format!(" AND t.id <> ALL('{{{}}}'::bigint[])", list.join(","));
    Ok(Some(Arc::new(Hidden { ids: set, sql })))
}

/// How several picked categories combine: a title in all of them (the default: very specific) or in any of
/// them (Horror or Rom-com).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Match {
    #[default]
    All,
    Any,
}

impl Match {
    /// `match=all|any` as the apps send it; left out means all.
    pub fn parse(s: Option<&str>) -> Result<Match, ApiError> {
        match s.map(str::trim).unwrap_or("") {
            "" | "all" => Ok(Match::All),
            "any" => Ok(Match::Any),
            _ => Err(ApiError::bad_request("match is all or any")),
        }
    }
}

/// The titles in these categories, in all or any of them by `how` (the ids come from the apps: unknown ones
/// are an error), for narrowing a library or a search.
pub async fn titles_in(
    pool: &PgPool,
    wanted: &[String],
    how: Match,
) -> Result<HashSet<i64>, ApiError> {
    let u = discover::universe(pool).await?;
    let idx = index(pool, &u).await?;
    let mut sets = vec![];
    for w in wanted {
        sets.push(tree::members(&idx, w).ok_or_else(|| ApiError::bad_request("no such category"))?);
    }
    Ok(combine_positions(&sets, how)
        .into_iter()
        .map(|p| idx.facets[p as usize].id)
        .collect())
}

/// The positions in all (or any) of these sorted sets.
fn combine_positions(sets: &[Arc<Vec<u32>>], how: Match) -> HashSet<u32> {
    match how {
        Match::Any => sets.iter().flat_map(|s| s.iter().copied()).collect(),
        Match::All => {
            let Some((first, rest)) = sets.split_first() else {
                return HashSet::new();
            };
            first
                .iter()
                .copied()
                .filter(|p| rest.iter().all(|s| s.binary_search(p).is_ok()))
                .collect()
        }
    }
}

/// `categories=action,british` as the apps send it.
pub fn parse_list(s: Option<&str>) -> Vec<String> {
    s.unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(str::to_string)
        .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HideRow {
    id: String,
    name: String,
    group: String,
    hidden: bool,
}

async fn hide_rows(pool: &PgPool, profile: i64) -> Result<Json<serde_json::Value>, ApiError> {
    let hidden = hidden_categories(pool, profile).await?;
    let mut rows: Vec<HideRow> = CATEGORIES
        .iter()
        .filter(|c| hideable(c))
        .map(|c| HideRow {
            id: c.id.into(),
            name: c.name.into(),
            group: c.group.name().into(),
            hidden: hidden.iter().any(|h| h == c.id),
        })
        .collect();
    // hidden ones that aren't in that list (a topic, a decade, something narrower), named with what they sit under
    let u = discover::universe(pool).await?;
    let idx = index(pool, &u).await?;
    for h in hidden.iter().filter(|h| by_id(h).is_none()) {
        if let Some((name, path)) = tree::describe(&idx, h).filter(|_| tree::hideable_node(&idx, h))
        {
            let full: Vec<&str> = path
                .iter()
                .map(|p| p.1.as_str())
                .chain([name.as_str()])
                .collect();
            rows.push(HideRow {
                id: h.clone(),
                name: full.join(" > "),
                group: "Narrower".into(),
                hidden: true,
            });
        }
    }
    Ok(Json(serde_json::json!({ "categories": rows })))
}

/// Everything a profile may hide, and what it has hidden.
async fn hidden_list(
    State(state): State<ApiState>,
    a: Authed,
) -> Result<Json<serde_json::Value>, ApiError> {
    hide_rows(state.catalog.pool(), a.profile.0).await
}

#[derive(Deserialize)]
struct HiddenBody {
    ids: Vec<String>,
}

/// Replace the hide list.
async fn hidden_set(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<HiddenBody>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let pool = state.catalog.pool();
    let u = discover::universe(pool).await?;
    let idx = index(pool, &u).await?;
    for i in &b.ids {
        if !tree::hideable_node(&idx, i) {
            return Err(ApiError::bad_request("that category can't be hidden"));
        }
    }
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM profile_hidden_categories WHERE profile_id = $1")
        .bind(a.profile.0)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO profile_hidden_categories (profile_id, category_id)
         SELECT $1, c FROM unnest($2::text[]) c ON CONFLICT DO NOTHING",
    )
    .bind(a.profile.0)
    .bind(&b.ids)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    hide_rows(pool, a.profile.0).await
}

// ---- Home -------------------------------------------------------------------------------------

/// Extra things about a Home row the apps can show: the line under its title, the category its
/// title opens, short labels on some cards (a running time, "New season"), and a title or two
/// the library doesn't have, marked Request.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RowAbout {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Card id → its label.
    #[serde(skip_serializing_if = "HashMap::is_empty", default)]
    pub tags: HashMap<String, String>,
    /// Shown among the row's cards, marked Request (after the third).
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub requests: Vec<RequestSuggestion>,
}

/// One "In the mood for something…" tile.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MoodTile {
    pub category: String,
    pub name: String,
    /// The tile's colour (#RRGGBB).
    pub color: String,
    pub art: Option<crate::dto::Art>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Moods {
    /// The row it comes after.
    pub after: String,
    pub title: String,
    pub tiles: Vec<MoodTile>,
}

/// A collection shown big ("Watch in one weekend"), with its own backdrop.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Band {
    pub after: String,
    pub eyebrow: String,
    pub title: String,
    pub subtitle: String,
    pub category: String,
    pub backdrop: Option<String>,
    pub items: Vec<Card>,
    /// Card id → "8 episodes · 7 h".
    pub details: HashMap<String, String>,
}

/// What Home adds after its recommendations.
pub struct HomeExtras {
    pub rows: Vec<crate::dto::Row>,
    pub about: HashMap<String, RowAbout>,
    pub moods: Option<Moods>,
    pub band: Option<Band>,
}

const MOOD_TILES: [(&str, &str, &str); 6] = [
    ("feel-good", "Feel-good", "#2B3B2E"),
    ("mind-bending", "Mind-bending", "#2B2F4A"),
    ("edge-of-your-seat", "Edge of your seat", "#47302A"),
    ("witty", "Witty", "#3D3A24"),
    ("heartfelt", "Heartfelt", "#46283A"),
    ("dark", "Dark", "#25262C"),
];

/// The rows that can follow the taste row, in the order they're tried; four are shown.
const HOME_ROWS: [&str; 10] = [
    "under-90",
    "british-tv",
    "hidden-gems",
    "80s",
    "korean-dramas",
    "mind-bending-scifi",
    "feel-good-comedies",
    "90s",
    "book-adaptations",
    "true-crime",
];
/// Rows Home tries for the profile's taste: the one most of what it watches falls into.
const TASTE_ROWS: [&str; 8] = [
    "gritty-crime-dramas",
    "mind-bending-scifi",
    "feel-good-comedies",
    "dark-thrillers",
    "heartfelt-dramas",
    "action-thrillers",
    "witty-sitcoms",
    "korean-dramas",
];
const ROW_SIZE: usize = 15;
const ROW_MIN: usize = 6;

pub(crate) fn hours_label(f: &Facet) -> Option<String> {
    let eps = f.episodes?;
    let h = f.hours()?.round().max(1.0) as i64;
    Some(format!("{eps} episodes \u{00B7} {h} h"))
}

/// The genre names most of a profile's liked titles in a category share: "Crime and Drama".
fn taste_line(idx: &Index, c: &Category, seeds: &[(i64, f32)]) -> Option<String> {
    let mut counts = [0f32; 32];
    for (id, w) in seeds.iter().filter(|s| s.1 > 0.0) {
        let Some(f) = idx.get(*id) else { continue };
        if !c.matches(f) {
            continue;
        }
        for (g, n) in counts.iter_mut().enumerate().take(discover::GENRES.len()) {
            if f.genres & (1 << g) != 0 {
                *n += w;
            }
        }
    }
    let mut best: Vec<(usize, f32)> = counts
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, n)| *n > 0.0)
        .collect();
    best.sort_by(|a, b| b.1.total_cmp(&a.1));
    let name = |g: usize| discover::GENRES[g].1;
    match best.as_slice() {
        [] => None,
        [one] => Some(format!("From your {} picks", name(one.0))),
        [a, b, ..] => Some(format!("From your {} and {} picks", name(a.0), name(b.0))),
    }
}

/// Category rows, mood tiles and the weekend band for Home. `taken`: titles Home already shows.
pub(crate) async fn home_extras(
    state: &ApiState,
    a: &Authed,
    q: &Q<'_>,
    sig: &Signals,
    taken: &HashSet<i64>,
    kid_profile: bool,
) -> Result<HomeExtras, ApiError> {
    let u = discover::universe(q.pool).await?;
    let idx = index(q.pool, &u).await?;
    let allowed = discover::allowed_fn(q);
    let seed = discover::day_seed(a.profile);
    let fresh = |f: &Facet| {
        u.get(f.id)
            .is_some_and(|it: &Item| allowed(it) && it.backdrop)
            && !sig.exclude.contains(&f.id)
            && !taken.contains(&f.id)
            && !(sig.no_kids && f.genre("family") && f.genre("animation"))
    };
    let pick = |c: &Category, used: &HashSet<i64>| -> Vec<&Facet> {
        let mut v: Vec<&Facet> = idx
            .facets
            .iter()
            .filter(|f| c.matches(f) && fresh(f) && !used.contains(&f.id))
            .collect();
        v.sort_by(|x, y| score(y, seed).total_cmp(&score(x, seed)));
        v.truncate(ROW_SIZE);
        v
    };
    let mut used: HashSet<i64> = HashSet::new();
    let mut planned: Vec<(&Category, Vec<i64>, Option<String>)> = vec![];

    // the taste row: the category most of what it likes falls into
    if !kid_profile {
        let mut best: Option<(&Category, f32)> = None;
        for id in TASTE_ROWS {
            let Some(c) = by_id(id) else { continue };
            let w: f32 = sig
                .seeds
                .iter()
                .filter(|s| s.1 > 0.0)
                .filter(|s| idx.get(s.0).is_some_and(|f| c.matches(f)))
                .map(|s| s.1)
                .sum();
            if w > 0.0 && best.is_none_or(|b| w > b.1) {
                best = Some((c, w));
            }
        }
        if let Some((c, _)) = best {
            let items = pick(c, &used);
            if items.len() >= ROW_MIN {
                used.extend(items.iter().map(|f| f.id));
                planned.push((
                    c,
                    items.iter().map(|f| f.id).collect(),
                    taste_line(&idx, c, &sig.seeds),
                ));
            }
        }
    }
    // the band: short series to finish by Sunday
    let band_cat = by_id("one-weekend").expect("one-weekend");
    let band_items: Vec<&Facet> = if kid_profile {
        vec![]
    } else {
        pick(band_cat, &used)
    };
    if band_items.len() >= 3 {
        used.extend(band_items.iter().map(|f| f.id));
    }
    // four more rows, in their order, skipping any that's too small
    let mut rows_b = 0;
    for id in HOME_ROWS {
        if rows_b == 4 || kid_profile {
            break;
        }
        let Some(c) = by_id(id) else { continue };
        if planned.iter().any(|p| p.0.id == c.id) {
            continue;
        }
        let items = pick(c, &used);
        if items.len() < ROW_MIN {
            continue;
        }
        used.extend(items.iter().map(|f| f.id));
        planned.push((c, items.iter().map(|f| f.id).collect(), None));
        rows_b += 1;
    }

    // cards for all of it at once
    let mut all: Vec<i64> = planned.iter().flat_map(|p| p.1.iter().copied()).collect();
    if band_items.len() >= 3 {
        all.extend(band_items.iter().map(|f| f.id));
    }
    let cards: HashMap<String, TitleCard> = q
        .title_cards(&all, a.profile)
        .await?
        .into_iter()
        .map(|c| (c.id.clone(), c))
        .collect();
    let to_cards = |ids: &[i64]| -> Vec<Card> {
        ids.iter()
            .filter_map(|id| cards.get(&id.to_string()).cloned().map(Card::Title))
            .collect()
    };

    // one title to request in the taste row and in Hidden gems, for profiles that may request
    let may_request = !kid_profile && state.enricher.is_some();
    let mut rows = vec![];
    let mut about = HashMap::new();
    for (n, (c, ids, line)) in planned.iter().enumerate() {
        let row_id = format!("category:{}", c.id);
        let mut tags = HashMap::new();
        for id in ids {
            let Some(f) = idx.get(*id) else { continue };
            if c.id == "under-90" {
                if let Some(m) = f.runtime_min {
                    tags.insert(id.to_string(), format!("{m} min"));
                }
            } else if f.show && f.aired_days.is_some_and(|d| (0..=21).contains(&d)) {
                tags.insert(id.to_string(), "New episodes".into());
            }
        }
        let requests = if may_request && (n == 0 || c.id == "hidden-gems") {
            let (mut r, _) = to_request(state, a, c, Kind::All, &u, &sig.outside_seen).await?;
            r.truncate(1);
            r
        } else {
            vec![]
        };
        rows.push(crate::dto::Row {
            id: row_id.clone(),
            title: c.name.into(),
            style: "poster".into(),
            items: to_cards(ids),
        });
        about.insert(
            row_id,
            RowAbout {
                subtitle: Some(line.clone().unwrap_or_else(|| c.why.into())),
                category: Some(c.id.into()),
                tags,
                requests,
            },
        );
    }

    // mood tiles: each with the poster of its best title here
    let mood_top: Vec<(&str, &str, &str, Option<i64>)> = if kid_profile {
        vec![]
    } else {
        MOOD_TILES
            .iter()
            .filter_map(|(id, name, color)| {
                let top = pick(by_id(id)?, &HashSet::new());
                (top.len() >= 4).then(|| (*id, *name, *color, top.first().map(|f| f.id)))
            })
            .collect()
    };
    let mood_ids: Vec<i64> = mood_top.iter().filter_map(|m| m.3).collect();
    let mood_cards: HashMap<String, TitleCard> = q
        .title_cards(&mood_ids, a.profile)
        .await?
        .into_iter()
        .map(|c| (c.id.clone(), c))
        .collect();
    let moods = (mood_top.len() >= 4).then(|| Moods {
        after: rows.first().map(|r| r.id.clone()).unwrap_or_default(),
        title: "In the mood for something\u{2026}".into(),
        tiles: mood_top
            .iter()
            .map(|(id, name, color, top)| MoodTile {
                category: (*id).into(),
                name: (*name).into(),
                color: (*color).into(),
                art: top
                    .and_then(|t| mood_cards.get(&t.to_string()))
                    .map(|c| c.art.clone()),
            })
            .collect(),
    });

    let band = (band_items.len() >= 3).then(|| {
        let ids: Vec<i64> = band_items.iter().map(|f| f.id).collect();
        let items = to_cards(&ids);
        let backdrop = items.iter().find_map(|c| match c {
            Card::Title(t) => t.art.backdrop.clone(),
            Card::Episode(_) => None,
        });
        Band {
            after: rows.first().map(|r| r.id.clone()).unwrap_or_default(),
            eyebrow: "Collection".into(),
            title: band_cat.name.into(),
            subtitle: band_cat.why.into(),
            category: band_cat.id.into(),
            backdrop,
            items,
            details: band_items
                .iter()
                .filter_map(|f| hours_label(f).map(|l| (f.id.to_string(), l)))
                .collect(),
        }
    });
    Ok(HomeExtras {
        rows,
        about,
        moods,
        band,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Facet {
        Facet {
            id: 1,
            rating: Some(7.5),
            ..Facet::default()
        }
    }

    #[test]
    fn several_categories_match_all_or_any() {
        let horror = Arc::new(vec![1, 3, 5]);
        let romcom = Arc::new(vec![3, 4]);
        let both = [horror.clone(), romcom];
        let sorted = |h: HashSet<u32>| {
            let mut v: Vec<u32> = h.into_iter().collect();
            v.sort_unstable();
            v
        };
        assert_eq!(sorted(combine_positions(&both, Match::All)), [3]);
        assert_eq!(sorted(combine_positions(&both, Match::Any)), [1, 3, 4, 5]);
        assert_eq!(combine_positions(&[horror], Match::All).len(), 3);
        assert!(combine_positions(&[], Match::Any).is_empty());
        assert_eq!(Match::parse(None).unwrap(), Match::All);
        assert_eq!(Match::parse(Some("any")).unwrap(), Match::Any);
        assert!(Match::parse(Some("some")).is_err());
    }

    #[test]
    fn tone_comes_from_keywords_and_genres() {
        let crime = 1 << genre_index("crime").unwrap();
        let drama = 1 << genre_index("drama").unwrap();
        let (moods, themes) = tone(
            crime | drama,
            &["gangster".into(), "based on novel or book".into()],
        );
        let f = Facet {
            moods,
            themes,
            genres: crime | drama,
            ..base()
        };
        assert!(f.mood(Mood::Gritty));
        assert!(f.theme(Theme::Gangsters) && f.theme(Theme::Book));
        assert!(by_id("gritty-crime-dramas").unwrap().matches(&f));
        let comedy = 1 << genre_index("comedy").unwrap();
        let (moods, _) = tone(comedy, &[]);
        assert!(
            Facet { moods, ..base() }.mood(Mood::FeelGood),
            "a comedy without darker genres is feel-good"
        );
    }

    #[test]
    fn lengths_and_kinds() {
        let film = Facet {
            runtime_min: Some(84),
            ..base()
        };
        assert!(by_id("under-90").unwrap().matches(&film));
        let show = Facet {
            show: true,
            ended: true,
            episodes: Some(8),
            runtime_min: Some(55),
            ..base()
        };
        assert!(
            by_id("one-weekend").unwrap().matches(&show),
            "8 x 55 min is about 7 hours"
        );
        assert!(!by_id("under-90").unwrap().matches(&show), "films only");
        assert_eq!(
            hours_label(&show).as_deref(),
            Some("8 episodes \u{00B7} 7 h")
        );
        let going = Facet {
            ended: false,
            ..show
        };
        assert!(
            !by_id("one-weekend").unwrap().matches(&going),
            "still going: you can't finish it"
        );
    }

    #[test]
    fn every_category_id_is_unique_and_found() {
        let ids: HashSet<&str> = CATEGORIES.iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), CATEGORIES.len());
        for id in HOME_ROWS
            .iter()
            .chain(TASTE_ROWS.iter())
            .chain(MOOD_TILES.iter().map(|m| &m.0))
        {
            assert!(by_id(id).is_some(), "{id}");
        }
    }

    #[test]
    fn the_sheet_counts_what_the_profile_may_see() {
        let mut idx = Index::default();
        let crime = 1 << genre_index("crime").unwrap();
        for (id, show, genres, origin) in [
            (1, true, crime, "GB"),
            (2, false, crime, "US"),
            (3, true, 0, "GB"),
        ] {
            idx.by_id.insert(id, idx.facets.len());
            idx.facets.push(Facet {
                id,
                show,
                genres,
                origin: Some(origin.into()),
                ..base()
            });
        }
        let all = sheet(&idx, &|_| true, Kind::All);
        let count = |g: &[CategoryGroup], id: &str| {
            g.iter()
                .flat_map(|g| &g.items)
                .find(|c| c.id == id)
                .map(|c| c.count)
        };
        assert_eq!(count(&all, "crime"), Some(2));
        assert_eq!(count(&all, "britain"), Some(2));
        let shows = sheet(&idx, &|id| id != 1, Kind::Shows);
        assert_eq!(
            count(&shows, "crime"),
            None,
            "the only crime show is hidden from this profile"
        );
        assert_eq!(count(&shows, "britain"), Some(1));
        assert!(all.iter().all(|g| g.id != Group::More));
    }

    #[test]
    fn finer_categories_come_from_keywords_and_genre_pairs() {
        let g = |ids: &[&str]| {
            ids.iter()
                .fold(0u32, |a, i| a | 1 << genre_index(i).unwrap())
        };
        let facet = |genres: u32, kw: &[&str]| {
            let kw: Vec<String> = kw.iter().map(|k| k.to_string()).collect();
            let (moods, themes) = tone(genres, &kw);
            Facet {
                genres,
                moods,
                themes,
                ..base()
            }
        };
        let undead = facet(g(&["horror"]), &["zombie apocalypse"]);
        assert!(by_id("zombies").unwrap().matches(&undead));
        assert!(!by_id("ghosts").unwrap().matches(&undead));
        assert!(!by_id("slashers").unwrap().matches(&undead));
        let romcom = facet(g(&["romance", "comedy"]), &[]);
        assert!(by_id("rom-coms").unwrap().matches(&romcom));
        assert!(!by_id("action-comedies").unwrap().matches(&romcom));
        let spy = facet(g(&["thriller"]), &["espionage"]);
        assert!(by_id("spies").unwrap().matches(&spy));
        let who = facet(g(&["mystery", "crime"]), &[]);
        assert!(by_id("mysteries").unwrap().matches(&who));
        let toon = Facet {
            origin: Some("US".into()),
            ..facet(g(&["animation"]), &[])
        };
        assert!(by_id("animation").unwrap().matches(&toon));
        assert!(!by_id("anime").unwrap().matches(&toon));
    }

    #[test]
    fn only_tastes_can_be_hidden_and_a_hidden_category_takes_all_its_titles() {
        assert!(hideable(by_id("anime").unwrap()));
        assert!(hideable(by_id("britain").unwrap()));
        assert!(hideable(by_id("dark").unwrap()));
        assert!(!hideable(by_id("under-90").unwrap()));
        assert!(!hideable(by_id("80s").unwrap()));
        let mut idx = Index::default();
        let animation = 1 << genre_index("animation").unwrap();
        let comedy = 1 << genre_index("comedy").unwrap();
        for (id, genres, origin) in [
            (1, animation, "JP"),
            (2, animation | comedy, "JP"),
            (3, comedy, "GB"),
        ] {
            idx.by_id.insert(id, idx.facets.len());
            idx.facets.push(Facet {
                id,
                genres,
                origin: Some(origin.into()),
                ..base()
            });
        }
        let anime = "anime".to_string();
        assert_eq!(
            in_any(&idx, std::slice::from_ref(&anime)),
            HashSet::from([1, 2])
        );
        let britain = "britain".to_string();
        assert_eq!(in_any(&idx, &[anime, britain]), HashSet::from([1, 2, 3]));
        assert!(in_any(&idx, &[]).is_empty());
        assert_eq!(
            parse_list(Some(" anime, british ,,")),
            vec!["anime".to_string(), "british".to_string()]
        );
    }
}
