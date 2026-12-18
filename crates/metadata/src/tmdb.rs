//! TMDB v3 client (rate limited, retrying) and the JSON model, plus absolute-number mapping.

use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use tokio::sync::Mutex;
use tokio::time::Instant;

pub const DEFAULT_BASE: &str = "https://api.themoviedb.org/3";
pub const DEFAULT_IMAGE_BASE: &str = "https://image.tmdb.org/t/p";
/// Requests per second we allow ourselves (TMDB tolerates about 40).
pub const RATE_PER_SEC: u64 = 20;

#[derive(Debug, thiserror::Error)]
pub enum TmdbError {
    #[error("tmdb request failed: {0}")]
    Http(String),
    #[error("tmdb returned {0} for {1}")]
    Status(u16, String),
    #[error("bad tmdb response: {0}")]
    Parse(String),
}

impl TmdbError {
    pub fn is_not_found(&self) -> bool {
        matches!(self, TmdbError::Status(404, _))
    }
}

// ---- model ------------------------------------------------------------------------------

#[derive(Debug, Deserialize, Default, Clone)]
pub struct SearchHit {
    pub id: i64,
    /// Movies.
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub original_title: Option<String>,
    /// Shows.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub original_name: Option<String>,
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default)]
    pub first_air_date: Option<String>,
    #[serde(default)]
    pub popularity: f64,
    #[serde(default)]
    pub overview: Option<String>,
    #[serde(default)]
    pub poster_path: Option<String>,
}

impl SearchHit {
    pub fn names(&self) -> Vec<&str> {
        [
            &self.title,
            &self.original_title,
            &self.name,
            &self.original_name,
        ]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect()
    }

    pub fn year(&self) -> Option<i32> {
        year_of(
            self.release_date
                .as_deref()
                .or(self.first_air_date.as_deref()),
        )
    }
}

pub fn year_of(date: Option<&str>) -> Option<i32> {
    date?.get(..4)?.parse().ok()
}

#[derive(Debug, Deserialize, Default)]
struct SearchResults {
    #[serde(default)]
    results: Vec<SearchHit>,
}

pub fn parse_search(body: &[u8]) -> Result<Vec<SearchHit>, TmdbError> {
    serde_json::from_slice::<SearchResults>(body)
        .map(|r| r.results)
        .map_err(|e| TmdbError::Parse(e.to_string()))
}

#[derive(Debug, Deserialize, Default)]
struct FindResults {
    #[serde(default)]
    movie_results: Vec<SearchHit>,
    #[serde(default)]
    tv_results: Vec<SearchHit>,
}

/// TMDB's `/find` answer: the films and the shows that carry the external id.
pub fn parse_find(body: &[u8]) -> Result<(Vec<SearchHit>, Vec<SearchHit>), TmdbError> {
    serde_json::from_slice::<FindResults>(body)
        .map(|r| (r.movie_results, r.tv_results))
        .map_err(|e| TmdbError::Parse(e.to_string()))
}

/// A language or country entry of a TMDB detail (`iso_639_1` / `iso_3166_1`).
#[derive(Debug, Deserialize, Default, Clone)]
pub struct IsoRef {
    #[serde(default)]
    pub iso_639_1: Option<String>,
    #[serde(default)]
    pub iso_3166_1: Option<String>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct Named {
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct CastMember {
    #[serde(default)]
    pub id: Option<i64>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub character: Option<String>,
    #[serde(default)]
    pub profile_path: Option<String>,
    #[serde(default)]
    pub order: Option<i32>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct Credits {
    #[serde(default)]
    pub cast: Vec<CastMember>,
    #[serde(default)]
    pub crew: Vec<CrewMember>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct CrewMember {
    #[serde(default)]
    pub id: Option<i64>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub job: Option<String>,
    #[serde(default)]
    pub profile_path: Option<String>,
}

/// A TMDB person reference (show creators).
#[derive(Debug, Deserialize, Default, Clone)]
pub struct PersonRef {
    #[serde(default)]
    pub id: Option<i64>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub profile_path: Option<String>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct CollectionRef {
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub poster_path: Option<String>,
    #[serde(default)]
    pub backdrop_path: Option<String>,
}

/// Movies list keywords under `keywords`, shows under `results`.
#[derive(Debug, Deserialize, Default, Clone)]
pub struct Keywords {
    #[serde(default)]
    pub keywords: Vec<Named>,
    #[serde(default)]
    pub results: Vec<Named>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct Video {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub site: String,
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub official: bool,
    #[serde(default)]
    pub iso_639_1: Option<String>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct Videos {
    #[serde(default)]
    pub results: Vec<Video>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct IdList {
    #[serde(default)]
    pub results: Vec<IdOnly>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct IdOnly {
    pub id: i64,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct TranslationData {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub overview: Option<String>,
    #[serde(default)]
    pub tagline: Option<String>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct Translation {
    #[serde(default)]
    pub iso_639_1: String,
    #[serde(default)]
    pub iso_3166_1: String,
    #[serde(default)]
    pub data: TranslationData,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct Translations {
    #[serde(default)]
    pub translations: Vec<Translation>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct ImageRef {
    pub file_path: String,
    #[serde(default)]
    pub iso_639_1: Option<String>,
    #[serde(default)]
    pub vote_average: f64,
    #[serde(default)]
    pub width: u32,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct Images {
    #[serde(default)]
    pub posters: Vec<ImageRef>,
    #[serde(default)]
    pub backdrops: Vec<ImageRef>,
    #[serde(default)]
    pub logos: Vec<ImageRef>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct ExternalIds {
    #[serde(default)]
    pub imdb_id: Option<String>,
    #[serde(default)]
    pub tvdb_id: Option<i64>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct ReleaseCountry {
    #[serde(default)]
    pub iso_3166_1: String,
    #[serde(default)]
    pub release_dates: Vec<ReleaseDate>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct ReleaseDate {
    #[serde(default)]
    pub certification: String,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct ReleaseDates {
    #[serde(default)]
    pub results: Vec<ReleaseCountry>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct ContentRating {
    #[serde(default)]
    pub iso_3166_1: String,
    #[serde(default)]
    pub rating: String,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct ContentRatings {
    #[serde(default)]
    pub results: Vec<ContentRating>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct NextEpisode {
    #[serde(default)]
    pub air_date: Option<String>,
}

/// A movie or show (fields are a union; the ones that do not apply are empty).
#[derive(Debug, Deserialize, Default, Clone)]
pub struct Details {
    pub id: i64,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub overview: Option<String>,
    #[serde(default)]
    pub tagline: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default)]
    pub first_air_date: Option<String>,
    #[serde(default)]
    pub last_air_date: Option<String>,
    /// Shows: regular episodes TMDB lists (specials aside).
    #[serde(default)]
    pub number_of_episodes: Option<i64>,
    /// Shows: the next episode announced, if any.
    #[serde(default)]
    pub next_episode_to_air: Option<NextEpisode>,
    /// Minutes (movies).
    #[serde(default)]
    pub runtime: Option<i64>,
    /// Minutes (shows; usually one entry).
    #[serde(default)]
    pub episode_run_time: Vec<i64>,
    #[serde(default)]
    pub vote_average: Option<f64>,
    #[serde(default)]
    pub genres: Vec<Named>,
    #[serde(default)]
    pub networks: Vec<Named>,
    #[serde(default)]
    pub production_companies: Vec<Named>,
    /// Languages spoken in the title (in the same detail response as everything else).
    #[serde(default)]
    pub spoken_languages: Vec<IsoRef>,
    /// Shows: origin countries (ISO 3166-1).
    #[serde(default)]
    pub origin_country: Vec<String>,
    /// Movies: production countries.
    #[serde(default)]
    pub production_countries: Vec<IsoRef>,
    #[serde(default)]
    pub poster_path: Option<String>,
    #[serde(default)]
    pub backdrop_path: Option<String>,
    #[serde(default)]
    pub imdb_id: Option<String>,
    #[serde(default)]
    pub seasons: Vec<SeasonSummary>,
    #[serde(default)]
    pub credits: Option<Credits>,
    #[serde(default)]
    pub images: Option<Images>,
    #[serde(default)]
    pub external_ids: Option<ExternalIds>,
    #[serde(default)]
    pub release_dates: Option<ReleaseDates>,
    #[serde(default)]
    pub content_ratings: Option<ContentRatings>,
    #[serde(default)]
    pub original_title: Option<String>,
    #[serde(default)]
    pub original_name: Option<String>,
    #[serde(default)]
    pub original_language: Option<String>,
    #[serde(default)]
    pub belongs_to_collection: Option<CollectionRef>,
    #[serde(default)]
    pub created_by: Vec<PersonRef>,
    #[serde(default)]
    pub keywords: Option<Keywords>,
    #[serde(default)]
    pub videos: Option<Videos>,
    #[serde(default)]
    pub recommendations: Option<IdList>,
    #[serde(default)]
    pub similar: Option<IdList>,
    #[serde(default)]
    pub translations: Option<Translations>,
}

/// Roles a crew job counts as in Tachyon's credits.
pub fn crew_role(job: &str) -> Option<&'static str> {
    match job {
        "Director" => Some("director"),
        "Writer" | "Screenplay" | "Story" | "Novel" | "Teleplay" => Some("writer"),
        _ => None,
    }
}

/// Where `Details::certification` looks, in order: the configured country, then AU, then US.
pub fn country_order(prefer: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in prefer.into_iter().chain(["AU", "US"]) {
        let c = c.trim().to_uppercase();
        if !c.is_empty() && !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

fn valid_youtube_key(k: &str) -> bool {
    (6..=20).contains(&k.len())
        && k.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

impl Details {
    /// Languages spoken in the title, lowercase ISO 639-1.
    pub fn spoken_language_codes(&self) -> Vec<String> {
        self.spoken_languages
            .iter()
            .filter_map(|l| l.iso_639_1.as_deref())
            .filter(|c| !c.is_empty() && *c != "xx")
            .map(str::to_ascii_lowercase)
            .collect()
    }

    /// Origin / production countries, upper-case ISO 3166-1.
    pub fn country_codes(&self) -> Vec<String> {
        let mut v: Vec<String> = self.origin_country.clone();
        v.extend(
            self.production_countries
                .iter()
                .filter_map(|c| c.iso_3166_1.clone()),
        );
        v.iter_mut().for_each(|c| *c = c.to_ascii_uppercase());
        v.sort();
        v.dedup();
        v
    }

    pub fn display_name(&self) -> &str {
        self.title.as_deref().or(self.name.as_deref()).unwrap_or("")
    }

    pub fn date(&self) -> Option<&str> {
        self.release_date
            .as_deref()
            .or(self.first_air_date.as_deref())
            .filter(|d| !d.is_empty())
    }

    pub fn imdb(&self) -> Option<String> {
        self.imdb_id
            .clone()
            .or_else(|| self.external_ids.as_ref().and_then(|e| e.imdb_id.clone()))
            .filter(|s| s.starts_with("tt"))
    }

    pub fn tvdb(&self) -> Option<i64> {
        self.external_ids
            .as_ref()
            .and_then(|e| e.tvdb_id)
            .filter(|&n| n > 0)
    }

    pub fn runtime_ms(&self) -> Option<i64> {
        self.runtime
            .filter(|&m| m > 0)
            .or_else(|| self.episode_run_time.first().copied().filter(|&m| m > 0))
            .map(|m| m * 60_000)
    }

    /// Certification of every country TMDB lists (first non-empty one per country).
    pub fn certifications(&self) -> std::collections::BTreeMap<String, String> {
        let mut out = std::collections::BTreeMap::new();
        if let Some(rd) = &self.release_dates {
            for c in &rd.results {
                if let Some(cert) = c
                    .release_dates
                    .iter()
                    .map(|r| r.certification.trim())
                    .find(|s| !s.is_empty())
                {
                    out.entry(c.iso_3166_1.to_uppercase())
                        .or_insert_with(|| cert.to_owned());
                }
            }
        }
        if let Some(cr) = &self.content_ratings {
            for c in cr.results.iter().filter(|c| !c.rating.trim().is_empty()) {
                out.entry(c.iso_3166_1.to_uppercase())
                    .or_insert_with(|| c.rating.trim().to_owned());
            }
        }
        out
    }

    /// The certification of the first of `countries` that has one, else any (US first).
    pub fn certification_for(&self, countries: &[String]) -> Option<String> {
        let all = self.certifications();
        countries
            .iter()
            .find_map(|c| all.get(c))
            .cloned()
            .or_else(|| all.get("US").cloned())
            .or_else(|| all.values().next().cloned())
    }

    /// US certification where there is one, else the first non-empty.
    pub fn certification(&self) -> Option<String> {
        self.certification_for(&["US".to_owned()])
    }

    pub fn keyword_names(&self) -> Vec<String> {
        let Some(k) = &self.keywords else {
            return Vec::new();
        };
        let mut out: Vec<String> = Vec::new();
        for n in k
            .keywords
            .iter()
            .chain(k.results.iter())
            .map(|n| n.name.trim())
            .filter(|n| !n.is_empty())
        {
            if !out.iter().any(|o| o.eq_ignore_ascii_case(n)) {
                out.push(n.to_owned());
            }
        }
        out
    }

    /// YouTube trailers and teasers, trailers first, official first, at most `n`.
    pub fn trailers(&self, n: usize) -> Vec<&Video> {
        let mut v: Vec<&Video> = self
            .videos
            .iter()
            .flat_map(|v| v.results.iter())
            .filter(|v| {
                v.site.eq_ignore_ascii_case("YouTube")
                    && valid_youtube_key(&v.key)
                    && matches!(v.kind.as_str(), "Trailer" | "Teaser")
            })
            .collect();
        v.sort_by_key(|v| (v.kind != "Trailer", !v.official));
        v.truncate(n);
        v
    }

    pub fn recommended_ids(&self) -> Vec<i64> {
        self.recommendations
            .iter()
            .flat_map(|r| r.results.iter())
            .map(|r| r.id)
            .collect()
    }

    pub fn similar_ids(&self) -> Vec<i64> {
        self.similar
            .iter()
            .flat_map(|r| r.results.iter())
            .map(|r| r.id)
            .collect()
    }

    /// The translation for a language (`en`, or `en-AU` which prefers the region), if there is one.
    pub fn translation(&self, lang: &str) -> Option<&TranslationData> {
        let (l, region) = match lang.split_once('-') {
            Some((l, r)) => (l.to_lowercase(), Some(r.to_uppercase())),
            None => (lang.to_lowercase(), None),
        };
        let all = &self.translations.as_ref()?.translations;
        let mut same = all.iter().filter(|t| t.iso_639_1.to_lowercase() == l);
        let first = same.clone().next();
        region
            .and_then(|r| same.find(|t| t.iso_3166_1.to_uppercase() == r))
            .or(first)
            .map(|t| &t.data)
    }

    pub fn original_display_name(&self) -> Option<&str> {
        self.original_title
            .as_deref()
            .or(self.original_name.as_deref())
            .filter(|s| !s.is_empty())
    }

    pub fn top_cast(&self, n: usize) -> Vec<&CastMember> {
        let mut cast: Vec<&CastMember> = self
            .credits
            .iter()
            .flat_map(|c| c.cast.iter())
            .filter(|c| !c.name.is_empty())
            .collect();
        cast.sort_by_key(|c| c.order.unwrap_or(i32::MAX));
        cast.truncate(n);
        cast
    }
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct SeasonSummary {
    pub season_number: i32,
    #[serde(default)]
    pub episode_count: i32,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub overview: Option<String>,
    #[serde(default)]
    pub air_date: Option<String>,
    #[serde(default)]
    pub poster_path: Option<String>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct EpisodeInfo {
    pub episode_number: i32,
    #[serde(default)]
    pub season_number: i32,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub overview: Option<String>,
    #[serde(default)]
    pub air_date: Option<String>,
    #[serde(default)]
    pub runtime: Option<i64>,
    #[serde(default)]
    pub still_path: Option<String>,
    #[serde(default)]
    pub vote_average: Option<f64>,
    #[serde(default)]
    pub vote_count: Option<i64>,
    #[serde(default)]
    pub crew: Vec<CrewMember>,
    #[serde(default)]
    pub guest_stars: Vec<CastMember>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct SeasonDetails {
    #[serde(default)]
    pub season_number: i32,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub overview: Option<String>,
    #[serde(default)]
    pub air_date: Option<String>,
    #[serde(default)]
    pub poster_path: Option<String>,
    #[serde(default)]
    pub episodes: Vec<EpisodeInfo>,
}

/// One credit on a person's page (`combined_credits`).
#[derive(Debug, Deserialize, Default, Clone)]
pub struct PersonCredit {
    pub id: i64,
    #[serde(default)]
    pub media_type: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default)]
    pub first_air_date: Option<String>,
    #[serde(default)]
    pub character: Option<String>,
    #[serde(default)]
    pub job: Option<String>,
    #[serde(default)]
    pub poster_path: Option<String>,
    #[serde(default)]
    pub popularity: f64,
}

impl PersonCredit {
    pub fn display_name(&self) -> &str {
        self.title.as_deref().or(self.name.as_deref()).unwrap_or("")
    }

    pub fn year(&self) -> Option<i32> {
        year_of(
            self.release_date
                .as_deref()
                .or(self.first_air_date.as_deref()),
        )
    }
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct CombinedCredits {
    #[serde(default)]
    pub cast: Vec<PersonCredit>,
    #[serde(default)]
    pub crew: Vec<PersonCredit>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct PersonDetails {
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub biography: Option<String>,
    #[serde(default)]
    pub birthday: Option<String>,
    #[serde(default)]
    pub deathday: Option<String>,
    #[serde(default)]
    pub place_of_birth: Option<String>,
    #[serde(default)]
    pub profile_path: Option<String>,
    #[serde(default)]
    pub known_for_department: Option<String>,
    #[serde(default)]
    pub combined_credits: Option<CombinedCredits>,
}

/// A film in a TMDB collection.
#[derive(Debug, Deserialize, Default, Clone)]
pub struct CollectionPart {
    pub id: i64,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub overview: Option<String>,
    #[serde(default)]
    pub release_date: Option<String>,
    #[serde(default)]
    pub poster_path: Option<String>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct CollectionDetails {
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub overview: Option<String>,
    #[serde(default)]
    pub poster_path: Option<String>,
    #[serde(default)]
    pub backdrop_path: Option<String>,
    #[serde(default)]
    pub parts: Vec<CollectionPart>,
}

pub fn parse_person(body: &[u8]) -> Result<PersonDetails, TmdbError> {
    serde_json::from_slice(body).map_err(|e| TmdbError::Parse(e.to_string()))
}

pub fn parse_collection(body: &[u8]) -> Result<CollectionDetails, TmdbError> {
    serde_json::from_slice(body).map_err(|e| TmdbError::Parse(e.to_string()))
}

pub fn parse_details(body: &[u8]) -> Result<Details, TmdbError> {
    serde_json::from_slice(body).map_err(|e| TmdbError::Parse(e.to_string()))
}

pub fn parse_season(body: &[u8]) -> Result<SeasonDetails, TmdbError> {
    serde_json::from_slice(body).map_err(|e| TmdbError::Parse(e.to_string()))
}

/// The best image preferring English or language-neutral ones, by vote then size.
pub fn best_image(images: &[ImageRef]) -> Option<&ImageRef> {
    let pref = |i: &&ImageRef| matches!(i.iso_639_1.as_deref(), None | Some("en") | Some(""));
    let score = |a: &&ImageRef, b: &&ImageRef| {
        a.vote_average
            .total_cmp(&b.vote_average)
            .then(a.width.cmp(&b.width))
    };
    images.iter().filter(pref).max_by(score)
}

// ---- absolute numbering -----------------------------------------------------------------

/// Where an absolute episode number lands in TMDB's season layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EpisodeSlot {
    pub season: i32,
    pub episode: i32,
}

/// Maps absolute episode numbers (1, 2, 3 … across the whole series) onto TMDB's seasons using
/// each season's episode count. Specials (season 0) are not part of the absolute order.
#[derive(Debug, Clone, Default)]
pub struct AbsoluteMap {
    /// `(season, episode_count)` in season order, season 0 excluded.
    seasons: Vec<(i32, i32)>,
}

impl AbsoluteMap {
    pub fn new(seasons: &[SeasonSummary]) -> Self {
        let mut s: Vec<(i32, i32)> = seasons
            .iter()
            .filter(|s| s.season_number > 0 && s.episode_count > 0)
            .map(|s| (s.season_number, s.episode_count))
            .collect();
        s.sort_by_key(|x| x.0);
        Self { seasons: s }
    }

    pub fn total(&self) -> i32 {
        self.seasons.iter().map(|s| s.1).sum()
    }

    pub fn count_of(&self, season: i32) -> Option<i32> {
        self.seasons.iter().find(|s| s.0 == season).map(|s| s.1)
    }

    /// The slot of absolute number `n` (1-based), if within the series.
    pub fn slot(&self, n: i32) -> Option<EpisodeSlot> {
        if n < 1 {
            return None;
        }
        let mut left = n;
        for &(season, count) in &self.seasons {
            if left <= count {
                return Some(EpisodeSlot {
                    season,
                    episode: left,
                });
            }
            left -= count;
        }
        None
    }

    /// True when the library numbers season 1 absolutely: its highest episode number is more than
    /// TMDB's season 1 length (and TMDB has later seasons to spill into).
    pub fn is_absolute(&self, season1_max_episode: i32) -> bool {
        match self.seasons.first() {
            Some(&(_, count)) => self.seasons.len() > 1 && season1_max_episode > count,
            None => false,
        }
    }
}

// ---- client -----------------------------------------------------------------------------

/// Spaces requests at least `interval` apart across all tasks sharing the limiter.
#[derive(Clone)]
pub struct RateLimiter {
    next: Arc<Mutex<Instant>>,
    interval: Duration,
}

impl RateLimiter {
    pub fn per_second(n: u64) -> Self {
        Self {
            next: Arc::new(Mutex::new(Instant::now())),
            interval: Duration::from_micros(1_000_000 / n.max(1)),
        }
    }

    pub async fn wait(&self) {
        let at = {
            let mut next = self.next.lock().await;
            let now = Instant::now();
            let at = (*next).max(now);
            *next = at + self.interval;
            at
        };
        tokio::time::sleep_until(at).await;
    }
}

#[derive(Clone)]
pub struct TmdbClient {
    base: String,
    image_base: String,
    key: String,
    http: reqwest::Client,
    limiter: RateLimiter,
    /// `language` sent with detail requests (`en-US`, `de`, ...); TMDB's default when empty.
    language: String,
}

impl TmdbClient {
    pub fn new(
        api_key: &str,
        base: Option<&str>,
        image_base: Option<&str>,
    ) -> Result<Self, TmdbError> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| TmdbError::Http(e.without_url().to_string()))?;
        Ok(Self {
            base: base
                .unwrap_or(DEFAULT_BASE)
                .trim_end_matches('/')
                .to_owned(),
            image_base: image_base
                .unwrap_or(DEFAULT_IMAGE_BASE)
                .trim_end_matches('/')
                .to_owned(),
            key: api_key.to_owned(),
            http,
            limiter: RateLimiter::per_second(RATE_PER_SEC),
            language: String::new(),
        })
    }

    /// Ask for titles, overviews and artwork in this language (`metadata_language`).
    pub fn with_language(mut self, language: &str) -> Self {
        self.language = language.trim().to_owned();
        self
    }

    pub fn language(&self) -> &str {
        &self.language
    }

    /// The language's two-letter code (`en` from `en-AU`), `en` when none is set.
    pub fn language_code(&self) -> String {
        self.language
            .split('-')
            .next()
            .filter(|l| !l.is_empty())
            .unwrap_or("en")
            .to_lowercase()
    }

    fn image_languages(&self) -> String {
        let code = self.language_code();
        if code == "en" {
            "en,null".to_owned()
        } else {
            format!("{code},en,null")
        }
    }

    /// `https://image.tmdb.org/t/p/<size>/<file>` for a TMDB image path.
    pub fn image_url(&self, size: &str, path: &str) -> String {
        format!(
            "{}/{}{}",
            self.image_base,
            size,
            if path.starts_with('/') {
                path.to_owned()
            } else {
                format!("/{path}")
            }
        )
    }

    async fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Vec<u8>, TmdbError> {
        // A v4 read token is a JWT; a v3 key goes in the query string.
        let bearer = self.key.starts_with("eyJ");
        let mut url = format!("{}{}", self.base, path);
        let mut sep = '?';
        for (k, v) in query {
            url.push(sep);
            sep = '&';
            url.push_str(k);
            url.push('=');
            url.push_str(
                &percent_encoding::utf8_percent_encode(v, percent_encoding::NON_ALPHANUMERIC)
                    .to_string(),
            );
        }
        if !bearer {
            url.push(sep);
            url.push_str("api_key=");
            url.push_str(&self.key);
        }
        let mut last = TmdbError::Http("no attempt".into());
        for attempt in 0..5u32 {
            self.limiter.wait().await;
            let mut req = self.http.get(&url).header("Accept", "application/json");
            if bearer {
                req = req.bearer_auth(&self.key);
            }
            match req.send().await {
                Ok(r) if r.status().is_success() => {
                    return r
                        .bytes()
                        .await
                        .map(|b| b.to_vec())
                        .map_err(|e| TmdbError::Http(e.without_url().to_string()));
                }
                Ok(r) if r.status().as_u16() == 429 || r.status().is_server_error() => {
                    let wait = r
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.parse::<u64>().ok())
                        .map(|s| Duration::from_secs(s.min(30)))
                        .unwrap_or(Duration::from_millis(500 * 2u64.pow(attempt)));
                    last = TmdbError::Status(r.status().as_u16(), path.to_owned());
                    tokio::time::sleep(wait).await;
                }
                Ok(r) => return Err(TmdbError::Status(r.status().as_u16(), path.to_owned())),
                Err(e) => {
                    last = TmdbError::Http(e.without_url().to_string());
                    tokio::time::sleep(Duration::from_millis(500 * 2u64.pow(attempt))).await;
                }
            }
        }
        Err(last)
    }

    pub async fn search_movie(
        &self,
        query: &str,
        year: Option<i32>,
    ) -> Result<Vec<SearchHit>, TmdbError> {
        self.search_movie_in(query, year, None).await
    }

    pub async fn search_tv(
        &self,
        query: &str,
        year: Option<i32>,
    ) -> Result<Vec<SearchHit>, TmdbError> {
        self.search_tv_in(query, year, None).await
    }

    /// [`Self::search_movie`] with TMDB's `language` set (`ko`, `de`, ...), so hits carry the title
    /// in that language: a film filed under its Korean or German name matches by that name.
    pub async fn search_movie_in(
        &self,
        query: &str,
        year: Option<i32>,
        language: Option<&str>,
    ) -> Result<Vec<SearchHit>, TmdbError> {
        let y = year.map(|y| y.to_string());
        let mut q = vec![("query", query)];
        if let Some(y) = &y {
            q.push(("year", y));
        }
        if let Some(l) = language {
            q.push(("language", l));
        }
        parse_search(&self.get("/search/movie", &q).await?)
    }

    pub async fn search_tv_in(
        &self,
        query: &str,
        year: Option<i32>,
        language: Option<&str>,
    ) -> Result<Vec<SearchHit>, TmdbError> {
        let y = year.map(|y| y.to_string());
        let mut q = vec![("query", query)];
        if let Some(y) = &y {
            q.push(("first_air_date_year", y));
        }
        if let Some(l) = language {
            q.push(("language", l));
        }
        parse_search(&self.get("/search/tv", &q).await?)
    }

    /// Looks a title up by its IMDb id (`tt0133093`): `(films, shows)`.
    pub async fn find_imdb(
        &self,
        imdb_id: &str,
    ) -> Result<(Vec<SearchHit>, Vec<SearchHit>), TmdbError> {
        let mut q = vec![("external_source", "imdb_id")];
        self.with_lang(&mut q);
        parse_find(&self.get(&format!("/find/{imdb_id}"), &q).await?)
    }

    fn with_lang<'a>(&'a self, q: &mut Vec<(&'a str, &'a str)>) {
        if !self.language.is_empty() {
            q.push(("language", &self.language));
        }
    }

    /// Any TMDB v3 GET as JSON (discover, watch providers, videos ...).
    pub async fn get_json(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<serde_json::Value, TmdbError> {
        let body = self.get(path, query).await?;
        serde_json::from_slice(&body).map_err(|e| TmdbError::Parse(e.to_string()))
    }

    pub async fn movie(&self, id: i64) -> Result<Details, TmdbError> {
        let (img, vid) = (self.image_languages(), self.image_languages());
        let mut q = vec![
            ("append_to_response", "credits,release_dates,images,external_ids,keywords,videos,recommendations,similar,translations"),
            ("include_image_language", img.as_str()),
            ("include_video_language", vid.as_str()),
        ];
        self.with_lang(&mut q);
        parse_details(&self.get(&format!("/movie/{id}"), &q).await?)
    }

    pub async fn tv(&self, id: i64) -> Result<Details, TmdbError> {
        let (img, vid) = (self.image_languages(), self.image_languages());
        let mut q = vec![
            ("append_to_response", "credits,content_ratings,images,external_ids,keywords,videos,recommendations,similar,translations"),
            ("include_image_language", img.as_str()),
            ("include_video_language", vid.as_str()),
        ];
        self.with_lang(&mut q);
        parse_details(&self.get(&format!("/tv/{id}"), &q).await?)
    }

    /// A person with their whole filmography.
    pub async fn person(&self, id: i64) -> Result<PersonDetails, TmdbError> {
        let mut q = vec![("append_to_response", "combined_credits")];
        self.with_lang(&mut q);
        parse_person(&self.get(&format!("/person/{id}"), &q).await?)
    }

    /// A collection with all its films.
    pub async fn collection(&self, id: i64) -> Result<CollectionDetails, TmdbError> {
        let mut q = Vec::new();
        self.with_lang(&mut q);
        parse_collection(&self.get(&format!("/collection/{id}"), &q).await?)
    }

    /// Every poster, backdrop and logo TMDB has for a title (English and language-neutral).
    pub async fn images(&self, is_show: bool, id: i64) -> Result<Images, TmdbError> {
        let langs = self.image_languages();
        let q = vec![("include_image_language", langs.as_str())];
        let body = self
            .get(
                &format!("/{}/{id}/images", if is_show { "tv" } else { "movie" }),
                &q,
            )
            .await?;
        serde_json::from_slice(&body).map_err(|e| TmdbError::Parse(e.to_string()))
    }

    pub async fn season(&self, show: i64, season: i32) -> Result<SeasonDetails, TmdbError> {
        parse_season(
            &self
                .get(&format!("/tv/{show}/season/{season}"), &[])
                .await?,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOVIE: &str = include_str!("../tests/fixtures/tmdb_movie.json");
    const TV: &str = include_str!("../tests/fixtures/tmdb_tv.json");
    const SEARCH: &str = include_str!("../tests/fixtures/tmdb_search_movie.json");
    const SEASON: &str = include_str!("../tests/fixtures/tmdb_season.json");

    #[test]
    fn parses_search() {
        let hits = parse_search(SEARCH.as_bytes()).unwrap();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].id, 603);
        assert_eq!(hits[0].year(), Some(1999));
        assert!(hits[0].names().contains(&"The Matrix"));
    }

    #[test]
    fn parses_find() {
        let body = br#"{"movie_results":[],"person_results":[],"tv_results":[{"id":291074,"name":"Ted: The Animated Series","first_air_date":"2026-01-01","popularity":12.5}]}"#;
        let (movies, shows) = parse_find(body).unwrap();
        assert!(movies.is_empty());
        assert_eq!(shows[0].id, 291074);
        assert_eq!(shows[0].year(), Some(2026));
        assert_eq!(shows[0].names(), ["Ted: The Animated Series"]);
        assert!(parse_find(b"{}").unwrap().0.is_empty());
        assert!(parse_find(b"nope").is_err());
    }

    #[test]
    fn parses_movie_details() {
        let d = parse_details(MOVIE.as_bytes()).unwrap();
        assert_eq!(d.display_name(), "The Matrix");
        assert_eq!(d.runtime_ms(), Some(136 * 60_000));
        assert_eq!(d.imdb().as_deref(), Some("tt0133093"));
        assert_eq!(d.certification().as_deref(), Some("R"));
        assert_eq!(
            d.genres.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(),
            ["Action", "Science Fiction"]
        );
        let cast = d.top_cast(20);
        assert_eq!(cast[0].name, "Keanu Reeves");
        assert_eq!(
            cast[0].character.as_deref(),
            Some("Thomas A. Anderson / Neo")
        );
        let imgs = d.images.as_ref().unwrap();
        // Prefers the English poster with the best votes over the French one with more.
        assert_eq!(
            best_image(&imgs.posters).unwrap().file_path,
            "/en_poster.jpg"
        );
        assert_eq!(best_image(&imgs.logos).unwrap().file_path, "/logo_en.png");
    }

    #[test]
    fn parses_tv_details() {
        let d = parse_details(TV.as_bytes()).unwrap();
        assert_eq!(d.display_name(), "One Piece");
        assert_eq!(d.status.as_deref(), Some("Returning Series"));
        assert_eq!(d.tvdb(), Some(81797));
        assert_eq!(d.runtime_ms(), Some(24 * 60_000));
        assert_eq!(d.certification().as_deref(), Some("TV-14"));
        assert_eq!(d.networks[0].name, "Fuji TV");
        assert_eq!(d.seasons.len(), 4);
    }

    #[test]
    fn parses_season() {
        let s = parse_season(SEASON.as_bytes()).unwrap();
        assert_eq!(s.season_number, 1);
        assert_eq!(s.episodes.len(), 3);
        assert_eq!(
            s.episodes[0].name.as_deref(),
            Some("I'm Luffy! The Man Who's Gonna Be King of the Pirates!")
        );
        assert_eq!(s.episodes[0].still_path.as_deref(), Some("/still1.jpg"));
    }

    fn seasons(counts: &[(i32, i32)]) -> Vec<SeasonSummary> {
        counts
            .iter()
            .map(|&(s, c)| SeasonSummary {
                season_number: s,
                episode_count: c,
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn absolute_numbers_spill_across_seasons() {
        let m = AbsoluteMap::new(&seasons(&[(0, 5), (1, 61), (2, 16), (3, 14)]));
        assert_eq!(m.total(), 91);
        assert_eq!(
            m.slot(1),
            Some(EpisodeSlot {
                season: 1,
                episode: 1
            })
        );
        assert_eq!(
            m.slot(61),
            Some(EpisodeSlot {
                season: 1,
                episode: 61
            })
        );
        assert_eq!(
            m.slot(62),
            Some(EpisodeSlot {
                season: 2,
                episode: 1
            })
        );
        assert_eq!(
            m.slot(77),
            Some(EpisodeSlot {
                season: 2,
                episode: 16
            })
        );
        assert_eq!(
            m.slot(78),
            Some(EpisodeSlot {
                season: 3,
                episode: 1
            })
        );
        assert_eq!(
            m.slot(91),
            Some(EpisodeSlot {
                season: 3,
                episode: 14
            })
        );
        assert_eq!(m.slot(92), None);
        assert_eq!(m.slot(0), None);
    }

    #[test]
    fn detects_absolute_numbering() {
        let m = AbsoluteMap::new(&seasons(&[(1, 61), (2, 16)]));
        assert!(m.is_absolute(500));
        assert!(!m.is_absolute(61));
        assert!(
            !AbsoluteMap::new(&seasons(&[(1, 12)])).is_absolute(500),
            "one season has nowhere to spill"
        );
    }

    #[tokio::test]
    async fn limiter_spaces_requests() {
        let l = RateLimiter::per_second(100);
        let t = std::time::Instant::now();
        for _ in 0..6 {
            l.wait().await;
        }
        assert!(
            t.elapsed() >= Duration::from_millis(45),
            "{:?}",
            t.elapsed()
        );
    }
}
