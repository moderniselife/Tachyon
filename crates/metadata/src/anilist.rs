//! AniList (GraphQL, no key): romaji / English titles of anime and the season chain that gives
//! absolute episode numbers.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tachyon_release_parser::normalize_title;

use crate::tmdb::RateLimiter;

pub const DEFAULT_URL: &str = "https://graphql.anilist.co";
/// Longest chain of sequels followed (each step is one request).
const MAX_CHAIN: usize = 12;

#[derive(Debug, thiserror::Error)]
pub enum AniListError {
    #[error("http: {0}")]
    Http(String),
    #[error("anilist: status {0}")]
    Status(u16),
    #[error("parse: {0}")]
    Parse(String),
}

#[derive(Debug, Deserialize, Serialize, Default, Clone, PartialEq)]
pub struct Titles {
    #[serde(default)]
    pub romaji: Option<String>,
    #[serde(default)]
    pub english: Option<String>,
    #[serde(default)]
    pub native: Option<String>,
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    pub id: i64,
    #[serde(default)]
    pub format: Option<String>,
    #[serde(default)]
    pub episodes: Option<i32>,
    #[serde(default)]
    pub season_year: Option<i32>,
    #[serde(default)]
    pub start_date: Option<Date>,
    #[serde(default)]
    pub title: Titles,
    #[serde(default)]
    pub synonyms: Vec<String>,
    #[serde(default)]
    pub relations: Option<Relations>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct Date {
    #[serde(default)]
    pub year: Option<i32>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct Relations {
    #[serde(default)]
    pub edges: Vec<Edge>,
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Edge {
    #[serde(default)]
    pub relation_type: String,
    pub node: Media,
}

/// One TV entry of the chain: AniList lists each cour or season as its own entry.
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
pub struct Season {
    pub id: i64,
    pub episodes: Option<i32>,
}

#[derive(Debug, Deserialize, Serialize, Clone, PartialEq)]
pub struct Anime {
    pub id: i64,
    pub titles: Titles,
    /// First entry first.
    pub seasons: Vec<Season>,
}

impl Media {
    fn year(&self) -> Option<i32> {
        self.start_date
            .as_ref()
            .and_then(|d| d.year)
            .or(self.season_year)
    }

    fn names(&self) -> Vec<&str> {
        [&self.title.romaji, &self.title.english, &self.title.native]
            .into_iter()
            .flatten()
            .map(String::as_str)
            .chain(self.synonyms.iter().map(String::as_str))
            .collect()
    }

    fn is_series(&self) -> bool {
        matches!(
            self.format.as_deref(),
            Some("TV") | Some("TV_SHORT") | Some("ONA")
        )
    }

    fn related(&self, kind: &str) -> Option<&Media> {
        self.relations
            .as_ref()?
            .edges
            .iter()
            .find(|e| e.relation_type == kind && e.node.is_series())
            .map(|e| &e.node)
    }
}

/// The search result that is this anime: a series whose title or synonym matches, within a year
/// of the title's year when both are known.
pub fn pick_match<'a>(hits: &'a [Media], name: &str, year: Option<i32>) -> Option<&'a Media> {
    let want = normalize_title(name);
    if want.is_empty() {
        return None;
    }
    hits.iter().filter(|m| m.is_series()).find(|m| {
        m.names().iter().any(|n| normalize_title(n) == want)
            && match (year, m.year()) {
                (Some(y), Some(my)) => (y - my).abs() <= 1,
                _ => true,
            }
    })
}

/// Absolute episode number of `episode` in AniList entry number `season` (1-based).
pub fn absolute_number(seasons: &[Season], season: i32, episode: i32) -> Option<i32> {
    if season < 1 || episode < 1 {
        return None;
    }
    let idx = (season - 1) as usize;
    let this = seasons.get(idx)?;
    if this.episodes.is_some_and(|n| episode > n) {
        return None;
    }
    let before: i32 = seasons[..idx]
        .iter()
        .map(|s| s.episodes)
        .sum::<Option<i32>>()?;
    Some(before + episode)
}

pub fn parse_page(body: &[u8]) -> Result<Vec<Media>, AniListError> {
    #[derive(Deserialize)]
    struct R {
        data: Option<D>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct D {
        page: Option<P>,
    }
    #[derive(Deserialize)]
    struct P {
        #[serde(default)]
        media: Vec<Media>,
    }
    let r: R = serde_json::from_slice(body).map_err(|e| AniListError::Parse(e.to_string()))?;
    Ok(r.data
        .and_then(|d| d.page)
        .map(|p| p.media)
        .unwrap_or_default())
}

pub fn parse_media(body: &[u8]) -> Result<Option<Media>, AniListError> {
    #[derive(Deserialize)]
    struct R {
        data: Option<D>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct D {
        media: Option<Media>,
    }
    let r: R = serde_json::from_slice(body).map_err(|e| AniListError::Parse(e.to_string()))?;
    Ok(r.data.and_then(|d| d.media))
}

const FIELDS: &str = "id format episodes seasonYear startDate { year } title { romaji english native } synonyms
    relations { edges { relationType node { id format episodes seasonYear startDate { year } title { romaji english native } } } }";

#[derive(Clone)]
pub struct AniListClient {
    url: String,
    http: reqwest::Client,
    limiter: RateLimiter,
}

impl AniListClient {
    pub fn new(url: Option<&str>) -> Result<Self, AniListError> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| AniListError::Http(e.without_url().to_string()))?;
        // AniList allows 90 requests a minute; stay well under.
        Ok(Self {
            url: url.unwrap_or(DEFAULT_URL).to_owned(),
            http,
            limiter: RateLimiter::per_second(1),
        })
    }

    async fn post(&self, query: &str, vars: Value) -> Result<Vec<u8>, AniListError> {
        for attempt in 0..4u32 {
            self.limiter.wait().await;
            let r = self
                .http
                .post(&self.url)
                .header("Content-Type", "application/json")
                .header("Accept", "application/json")
                .body(json!({"query": query, "variables": vars}).to_string())
                .send()
                .await
                .map_err(|e| AniListError::Http(e.without_url().to_string()))?;
            let status = r.status().as_u16();
            match status {
                200 => {
                    return r
                        .bytes()
                        .await
                        .map(|b| b.to_vec())
                        .map_err(|e| AniListError::Http(e.without_url().to_string()))
                }
                404 => return Ok(br#"{"data":null}"#.to_vec()),
                429 | 500..=599 if attempt < 3 => {
                    let wait = r
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.parse::<u64>().ok())
                        .map(|s| s.min(60))
                        .unwrap_or(2u64.pow(attempt + 1));
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                }
                s => return Err(AniListError::Status(s)),
            }
        }
        Err(AniListError::Status(429))
    }

    pub async fn search(&self, name: &str) -> Result<Vec<Media>, AniListError> {
        let q = format!("query ($s: String) {{ Page(perPage: 8) {{ media(search: $s, type: ANIME, sort: SEARCH_MATCH) {{ {FIELDS} }} }} }}");
        parse_page(&self.post(&q, json!({"s": name})).await?)
    }

    pub async fn media(&self, id: i64) -> Result<Option<Media>, AniListError> {
        let q = format!("query ($id: Int) {{ Media(id: $id, type: ANIME) {{ {FIELDS} }} }}");
        parse_media(&self.post(&q, json!({"id": id})).await?)
    }

    /// Find the anime and follow prequels back and sequels forward into the season chain.
    pub async fn lookup(
        &self,
        name: &str,
        year: Option<i32>,
    ) -> Result<Option<Anime>, AniListError> {
        let hits = self.search(name).await?;
        let Some(found) = pick_match(&hits, name, year).cloned() else {
            return Ok(None);
        };
        // Back to the first entry.
        let mut first = found;
        for _ in 0..MAX_CHAIN {
            let Some(prev) = first.related("PREQUEL").map(|m| m.id) else {
                break;
            };
            match self.media(prev).await? {
                Some(m) => first = m,
                None => break,
            }
        }
        // Forward through the sequels.
        let mut seasons = vec![Season {
            id: first.id,
            episodes: first.episodes,
        }];
        let mut cur = first.clone();
        while seasons.len() < MAX_CHAIN {
            let Some(next) = cur.related("SEQUEL").map(|m| m.id) else {
                break;
            };
            if seasons.iter().any(|s| s.id == next) {
                break;
            }
            let Some(m) = self.media(next).await? else {
                break;
            };
            seasons.push(Season {
                id: m.id,
                episodes: m.episodes,
            });
            cur = m;
        }
        Ok(Some(Anime {
            id: first.id,
            titles: first.title.clone(),
            seasons,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH: &str = include_str!("../tests/fixtures/anilist_search.json");
    const SEQUEL: &str = include_str!("../tests/fixtures/anilist_media_sequel.json");

    #[test]
    fn parses_search_and_picks_the_series() {
        let hits = parse_page(SEARCH.as_bytes()).unwrap();
        assert_eq!(hits.len(), 3);
        // The movie of the same name is skipped; the year picks the right one.
        let m = pick_match(&hits, "Attack on Titan", Some(2013)).unwrap();
        assert_eq!(m.id, 16498);
        assert_eq!(m.title.romaji.as_deref(), Some("Shingeki no Kyojin"));
        assert_eq!(m.title.english.as_deref(), Some("Attack on Titan"));
        // Romaji and synonyms match too.
        assert_eq!(
            pick_match(&hits, "Shingeki no Kyojin", None).map(|m| m.id),
            Some(16498)
        );
        assert!(pick_match(&hits, "Attack on Titan", Some(1990)).is_none());
        assert_eq!(m.related("SEQUEL").map(|m| m.id), Some(25777));
    }

    #[test]
    fn parses_a_media_with_no_sequel() {
        let m = parse_media(SEQUEL.as_bytes()).unwrap().unwrap();
        assert_eq!((m.id, m.episodes), (25777, Some(12)));
        assert!(m.related("SEQUEL").is_none());
        assert!(parse_media(br#"{"data":null}"#).unwrap().is_none());
    }

    #[test]
    fn absolute_numbers_continue_across_entries() {
        let s = [
            Season {
                id: 1,
                episodes: Some(25),
            },
            Season {
                id: 2,
                episodes: Some(12),
            },
            Season {
                id: 3,
                episodes: Some(22),
            },
        ];
        assert_eq!(absolute_number(&s, 1, 1), Some(1));
        assert_eq!(absolute_number(&s, 2, 1), Some(26));
        assert_eq!(absolute_number(&s, 3, 22), Some(59));
        // Past the entry's own count, or an unknown entry: no answer.
        assert_eq!(absolute_number(&s, 2, 13), None);
        assert_eq!(absolute_number(&s, 4, 1), None);
        // An airing entry with an unknown count can only be the last.
        let open = [
            Season {
                id: 1,
                episodes: None,
            },
            Season {
                id: 2,
                episodes: Some(5),
            },
        ];
        assert_eq!(absolute_number(&open, 1, 3), Some(3));
        assert_eq!(absolute_number(&open, 2, 1), None);
    }
}
