//! OMDb (omdbapi.com): IMDb, Rotten Tomatoes and Metacritic ratings by IMDb id. Needs a (free) key.

use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use crate::tmdb::RateLimiter;

pub const DEFAULT_BASE: &str = "https://www.omdbapi.com";

#[derive(Debug, thiserror::Error)]
pub enum OmdbError {
    #[error("http: {0}")]
    Http(String),
    #[error("omdb: {0}")]
    Status(u16),
    /// The daily request limit of the key is used up.
    #[error("omdb request limit reached")]
    Limit,
    #[error("omdb: bad key")]
    BadKey,
    #[error("parse: {0}")]
    Parse(String),
}

/// What OMDb knows about a title's ratings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ratings {
    /// IMDb score out of 10.
    pub imdb: Option<f64>,
    pub imdb_votes: Option<i64>,
    /// Rotten Tomatoes critics' score, percent.
    pub rotten_tomatoes: Option<i32>,
    /// Metacritic score out of 100.
    pub metacritic: Option<i32>,
}

impl Ratings {
    pub fn is_empty(&self) -> bool {
        self.imdb.is_none() && self.rotten_tomatoes.is_none() && self.metacritic.is_none()
    }
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
struct Raw {
    #[serde(default)]
    response: String,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    ratings: Vec<RawRating>,
    #[serde(default, rename = "imdbRating")]
    imdb_rating: Option<String>,
    #[serde(default, rename = "imdbVotes")]
    imdb_votes: Option<String>,
    #[serde(default)]
    metascore: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
struct RawRating {
    #[serde(default)]
    source: String,
    #[serde(default)]
    value: String,
}

/// OMDb says "N/A" for anything it does not have.
fn number(s: &str) -> Option<f64> {
    let s = s.trim().trim_end_matches('%');
    let s = s.split('/').next()?.replace(',', "");
    s.trim().parse().ok()
}

/// `Ok(None)` when OMDb does not know the id.
pub fn parse_ratings(body: &[u8]) -> Result<Option<Ratings>, OmdbError> {
    let raw: Raw = serde_json::from_slice(body).map_err(|e| OmdbError::Parse(e.to_string()))?;
    if !raw.response.eq_ignore_ascii_case("true") {
        let e = raw.error.unwrap_or_default().to_lowercase();
        return if e.contains("limit") {
            Err(OmdbError::Limit)
        } else if e.contains("api key") {
            Err(OmdbError::BadKey)
        } else {
            Ok(None)
        };
    }
    let mut r = Ratings {
        imdb: raw.imdb_rating.as_deref().and_then(number),
        imdb_votes: raw.imdb_votes.as_deref().and_then(number).map(|v| v as i64),
        metacritic: raw.metascore.as_deref().and_then(number).map(|v| v as i32),
        ..Default::default()
    };
    for x in &raw.ratings {
        match x.source.as_str() {
            "Internet Movie Database" if r.imdb.is_none() => r.imdb = number(&x.value),
            "Rotten Tomatoes" => r.rotten_tomatoes = number(&x.value).map(|v| v as i32),
            "Metacritic" if r.metacritic.is_none() => {
                r.metacritic = number(&x.value).map(|v| v as i32)
            }
            _ => {}
        }
    }
    Ok(Some(r))
}

impl Ratings {
    pub fn to_json(&self) -> Value {
        let mut m = serde_json::Map::new();
        if let Some(v) = self.imdb {
            m.insert("imdb".into(), v.into());
        }
        if let Some(v) = self.imdb_votes {
            m.insert("imdbVotes".into(), v.into());
        }
        if let Some(v) = self.rotten_tomatoes {
            m.insert("rottenTomatoes".into(), v.into());
        }
        if let Some(v) = self.metacritic {
            m.insert("metacritic".into(), v.into());
        }
        Value::Object(m)
    }
}

#[derive(Clone)]
pub struct OmdbClient {
    base: String,
    key: String,
    http: reqwest::Client,
    limiter: RateLimiter,
}

impl OmdbClient {
    pub fn new(key: &str, base: Option<&str>) -> Result<Self, OmdbError> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| OmdbError::Http(e.without_url().to_string()))?;
        Ok(Self {
            base: base
                .unwrap_or(DEFAULT_BASE)
                .trim_end_matches('/')
                .to_owned(),
            key: key.to_owned(),
            http,
            limiter: RateLimiter::per_second(2),
        })
    }

    /// The raw response for an IMDb id (what the cache stores).
    pub async fn fetch(&self, imdb_id: &str) -> Result<Value, OmdbError> {
        self.limiter.wait().await;
        let r = self
            .http
            .get(format!("{}/", self.base))
            .query(&[("apikey", self.key.as_str()), ("i", imdb_id)])
            .send()
            .await
            .map_err(|e| OmdbError::Http(e.without_url().to_string()))?;
        let status = r.status().as_u16();
        let body = r
            .bytes()
            .await
            .map_err(|e| OmdbError::Http(e.without_url().to_string()))?;
        // The limit and a bad key are 401 with a JSON body; read it before judging the status.
        match serde_json::from_slice::<Value>(&body) {
            Ok(v) => {
                parse_ratings(&body)?;
                Ok(v)
            }
            Err(_) if status == 401 => Err(OmdbError::BadKey),
            Err(e) => Err(OmdbError::Parse(e.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MATRIX: &str = include_str!("../tests/fixtures/omdb_matrix.json");

    #[test]
    fn parses_all_three_ratings() {
        let r = parse_ratings(MATRIX.as_bytes()).unwrap().unwrap();
        assert_eq!(r.imdb, Some(8.7));
        assert_eq!(r.imdb_votes, Some(2_100_000));
        assert_eq!(r.rotten_tomatoes, Some(83));
        assert_eq!(r.metacritic, Some(73));
        assert_eq!(r.to_json()["rottenTomatoes"], 83);
    }

    #[test]
    fn na_values_are_skipped() {
        let body = br#"{"Response":"True","imdbRating":"N/A","imdbVotes":"N/A","Metascore":"N/A","Ratings":[{"Source":"Rotten Tomatoes","Value":"91%"}]}"#;
        let r = parse_ratings(body).unwrap().unwrap();
        assert_eq!(
            (r.imdb, r.metacritic, r.rotten_tomatoes),
            (None, None, Some(91))
        );
    }

    #[test]
    fn errors_are_told_apart() {
        assert!(matches!(
            parse_ratings(br#"{"Response":"False","Error":"Request limit reached!"}"#),
            Err(OmdbError::Limit)
        ));
        assert!(matches!(
            parse_ratings(br#"{"Response":"False","Error":"Invalid API key!"}"#),
            Err(OmdbError::BadKey)
        ));
        assert_eq!(
            parse_ratings(br#"{"Response":"False","Error":"Incorrect IMDb ID."}"#).unwrap(),
            None
        );
    }
}
