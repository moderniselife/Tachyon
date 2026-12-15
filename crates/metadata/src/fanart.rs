//! fanart.tv: clear logos, clear art and banners. Needs a (free) personal API key.

use std::time::Duration;

use serde::Deserialize;

use crate::tmdb::RateLimiter;

pub const DEFAULT_BASE: &str = "https://webservice.fanart.tv";

#[derive(Debug, thiserror::Error)]
pub enum FanartError {
    #[error("http: {0}")]
    Http(String),
    #[error("fanart.tv: status {0}")]
    Status(u16),
    #[error("parse: {0}")]
    Parse(String),
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct FanImage {
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub lang: String,
    /// fanart.tv sends the like count as a string.
    #[serde(default)]
    pub likes: String,
}

/// Movie and show responses use different key names; both are read into one struct.
#[derive(Debug, Deserialize, Default, Clone)]
pub struct Raw {
    #[serde(default)]
    pub hdmovielogo: Vec<FanImage>,
    #[serde(default)]
    pub movielogo: Vec<FanImage>,
    #[serde(default)]
    pub hdmovieclearart: Vec<FanImage>,
    #[serde(default)]
    pub movieart: Vec<FanImage>,
    #[serde(default)]
    pub moviebanner: Vec<FanImage>,
    #[serde(default)]
    pub hdtvlogo: Vec<FanImage>,
    #[serde(default)]
    pub clearlogo: Vec<FanImage>,
    #[serde(default)]
    pub hdclearart: Vec<FanImage>,
    #[serde(default)]
    pub clearart: Vec<FanImage>,
    #[serde(default)]
    pub tvbanner: Vec<FanImage>,
}

/// The pictures chosen for a title.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Artwork {
    pub clearlogo: Option<String>,
    pub clearart: Option<String>,
    pub banner: Option<String>,
}

impl Artwork {
    pub fn is_empty(&self) -> bool {
        self.clearlogo.is_none() && self.clearart.is_none() && self.banner.is_none()
    }
}

/// Best of the lists in order of preference: the language (or `en`, or none) first, then likes.
fn pick(lists: &[&[FanImage]], lang: &str) -> Option<String> {
    let rank = |i: &FanImage| -> u8 {
        let l = i.lang.to_lowercase();
        if l == lang {
            0
        } else if l == "en" {
            1
        } else if l.is_empty() || l == "00" {
            2
        } else {
            3
        }
    };
    for list in lists {
        let best = list
            .iter()
            .filter(|i| i.url.starts_with("http"))
            .min_by_key(|i| {
                (
                    rank(i),
                    std::cmp::Reverse(i.likes.parse::<i64>().unwrap_or(0)),
                )
            });
        if let Some(b) = best {
            return Some(b.url.clone());
        }
    }
    None
}

pub fn parse_artwork(body: &[u8], lang: &str) -> Result<Artwork, FanartError> {
    let r: Raw = serde_json::from_slice(body).map_err(|e| FanartError::Parse(e.to_string()))?;
    let lang = lang.to_lowercase();
    Ok(Artwork {
        clearlogo: pick(
            &[&r.hdmovielogo, &r.hdtvlogo, &r.movielogo, &r.clearlogo],
            &lang,
        ),
        clearart: pick(
            &[&r.hdmovieclearart, &r.hdclearart, &r.movieart, &r.clearart],
            &lang,
        ),
        banner: pick(&[&r.moviebanner, &r.tvbanner], &lang),
    })
}

#[derive(Clone)]
pub struct FanartClient {
    base: String,
    key: String,
    http: reqwest::Client,
    limiter: RateLimiter,
}

impl FanartClient {
    pub fn new(key: &str, base: Option<&str>) -> Result<Self, FanartError> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| FanartError::Http(e.without_url().to_string()))?;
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

    /// Raw body for a film (by TMDB id) or show (by TVDB id); `None` when fanart.tv has nothing.
    pub async fn fetch(&self, movie: bool, id: i64) -> Result<Option<Vec<u8>>, FanartError> {
        for attempt in 0..3u32 {
            self.limiter.wait().await;
            let url = format!(
                "{}/v3/{}/{id}",
                self.base,
                if movie { "movies" } else { "tv" }
            );
            let r = self
                .http
                .get(url)
                .query(&[("api_key", self.key.as_str())])
                .send()
                .await
                .map_err(|e| FanartError::Http(e.without_url().to_string()))?;
            match r.status().as_u16() {
                200 => {
                    return r
                        .bytes()
                        .await
                        .map(|b| Some(b.to_vec()))
                        .map_err(|e| FanartError::Http(e.without_url().to_string()))
                }
                404 => return Ok(None),
                429 | 500..=599 if attempt < 2 => {
                    tokio::time::sleep(Duration::from_millis(1000 * 2u64.pow(attempt))).await
                }
                s => return Err(FanartError::Status(s)),
            }
        }
        Err(FanartError::Status(429))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOVIE: &str = include_str!("../tests/fixtures/fanart_movie.json");
    const TV: &str = include_str!("../tests/fixtures/fanart_tv.json");

    #[test]
    fn picks_hd_english_most_liked_for_a_film() {
        let a = parse_artwork(MOVIE.as_bytes(), "en").unwrap();
        assert_eq!(
            a.clearlogo.as_deref(),
            Some("https://assets.fanart.tv/fanart/movies/603/hdmovielogo/matrix-en-best.png")
        );
        assert_eq!(
            a.clearart.as_deref(),
            Some("https://assets.fanart.tv/fanart/movies/603/hdmovieclearart/matrix-art.png")
        );
        assert_eq!(
            a.banner.as_deref(),
            Some("https://assets.fanart.tv/fanart/movies/603/moviebanner/matrix-banner.jpg")
        );
    }

    #[test]
    fn prefers_the_configured_language() {
        let a = parse_artwork(MOVIE.as_bytes(), "de").unwrap();
        assert_eq!(
            a.clearlogo.as_deref(),
            Some("https://assets.fanart.tv/fanart/movies/603/hdmovielogo/matrix-de.png")
        );
    }

    #[test]
    fn reads_the_show_key_names() {
        let a = parse_artwork(TV.as_bytes(), "en").unwrap();
        assert_eq!(
            a.clearlogo.as_deref(),
            Some("https://assets.fanart.tv/fanart/tv/81797/hdtvlogo/op-logo.png")
        );
        assert_eq!(
            a.clearart.as_deref(),
            Some("https://assets.fanart.tv/fanart/tv/81797/hdclearart/op-art.png")
        );
        assert_eq!(
            a.banner.as_deref(),
            Some("https://assets.fanart.tv/fanart/tv/81797/tvbanner/op-banner.jpg")
        );
        assert!(parse_artwork(b"{}", "en").unwrap().is_empty());
    }
}
