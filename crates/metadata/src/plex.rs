//! Plex Media Server client and JSON model (the `/library` endpoints, with `includeGuids=1`).

use std::time::Duration;

use serde::Deserialize;

pub const PAGE_SIZE: usize = 200;

#[derive(Debug, thiserror::Error)]
pub enum PlexError {
    #[error("plex request failed: {0}")]
    Http(String),
    #[error("plex returned {0} for {1}")]
    Status(u16, String),
    #[error("bad plex response: {0}")]
    Parse(String),
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
struct Envelope<T> {
    #[serde(default)]
    media_container: T,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct SectionsContainer {
    #[serde(default, rename = "Directory")]
    directory: Vec<Section>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct Section {
    pub key: String,
    /// `movie`, `show`, `artist`, `photo`
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub title: String,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ItemsContainer {
    #[serde(default)]
    total_size: Option<usize>,
    #[serde(default)]
    size: usize,
    #[serde(default, rename = "Metadata")]
    metadata: Vec<Item>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct Tag {
    #[serde(default)]
    pub tag: String,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct GuidTag {
    #[serde(default)]
    pub id: String,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct Part {
    #[serde(default)]
    pub id: Option<i64>,
    /// `/library/parts/{id}/{changed-at}/{file}`: where the file is served from.
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub size: Option<i64>,
    #[serde(default)]
    pub container: Option<String>,
    #[serde(default)]
    pub duration: Option<i64>,
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Media {
    #[serde(default, rename = "Part")]
    pub parts: Vec<Part>,
    #[serde(default)]
    pub container: Option<String>,
    #[serde(default)]
    pub video_codec: Option<String>,
    #[serde(default)]
    pub audio_codec: Option<String>,
    /// `4k`, `1080`, `720`, `sd`, ...
    #[serde(default)]
    pub video_resolution: Option<String>,
    #[serde(default)]
    pub width: Option<i32>,
    #[serde(default)]
    pub height: Option<i32>,
    /// kbit/s.
    #[serde(default)]
    pub bitrate: Option<i64>,
    #[serde(default)]
    pub audio_channels: Option<i32>,
    #[serde(default)]
    pub duration: Option<i64>,
}

/// One Plex library item: a movie, show, season or episode.
#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub rating_key: String,
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub year: Option<i32>,
    #[serde(default)]
    pub originally_available_at: Option<String>,
    #[serde(default)]
    pub content_rating: Option<String>,
    #[serde(default)]
    pub studio: Option<String>,
    #[serde(default)]
    pub network: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub rating: Option<f64>,
    #[serde(default)]
    pub audience_rating: Option<f64>,
    /// Milliseconds.
    #[serde(default)]
    pub duration: Option<i64>,
    #[serde(default)]
    pub view_count: Option<i32>,
    #[serde(default)]
    pub view_offset: Option<i64>,
    /// Unix seconds.
    #[serde(default)]
    pub last_viewed_at: Option<i64>,
    #[serde(default)]
    pub updated_at: Option<i64>,
    #[serde(default)]
    pub thumb: Option<String>,
    #[serde(default)]
    pub art: Option<String>,
    /// Season/episode number within the parent.
    #[serde(default)]
    pub index: Option<i32>,
    #[serde(default)]
    pub parent_index: Option<i32>,
    #[serde(default)]
    pub parent_rating_key: Option<String>,
    #[serde(default)]
    pub parent_title: Option<String>,
    #[serde(default)]
    pub parent_thumb: Option<String>,
    #[serde(default)]
    pub grandparent_rating_key: Option<String>,
    #[serde(default)]
    pub grandparent_title: Option<String>,
    #[serde(default)]
    pub grandparent_thumb: Option<String>,
    #[serde(default)]
    pub grandparent_art: Option<String>,
    #[serde(default, rename = "Genre")]
    pub genres: Vec<Tag>,
    #[serde(default, rename = "Guid")]
    pub guids: Vec<GuidTag>,
    #[serde(default, rename = "Media")]
    pub media: Vec<Media>,
}

/// External ids from an item's guids (`tmdb://603`, `imdb://tt0133093`, `tvdb://78901`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ExternalIds {
    pub tmdb: Option<i64>,
    pub tvdb: Option<i64>,
    pub imdb: Option<String>,
}

impl Item {
    pub fn external_ids(&self) -> ExternalIds {
        let mut ids = ExternalIds::default();
        for g in &self.guids {
            let Some((scheme, v)) = g.id.split_once("://") else {
                continue;
            };
            match scheme {
                "tmdb" => ids.tmdb = v.parse().ok().filter(|&n: &i64| n > 0),
                "tvdb" => ids.tvdb = v.parse().ok().filter(|&n: &i64| n > 0),
                "imdb" if v.starts_with("tt") => ids.imdb = Some(v.to_owned()),
                _ => {}
            }
        }
        ids
    }

    /// File paths of every media part.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.media
            .iter()
            .flat_map(|m| m.parts.iter())
            .map(|p| p.file.as_str())
            .filter(|f| !f.is_empty())
    }

    pub fn genre_names(&self) -> Vec<String> {
        self.genres
            .iter()
            .map(|g| g.tag.clone())
            .filter(|t| !t.is_empty())
            .collect()
    }

    pub fn aired(&self) -> Option<chrono::NaiveDate> {
        self.originally_available_at
            .as_deref()
            .and_then(|d| chrono::NaiveDate::parse_from_str(d.get(..10)?, "%Y-%m-%d").ok())
    }
}

/// A page of items and how many exist in total.
#[derive(Debug, Default)]
pub struct Page {
    pub items: Vec<Item>,
    pub total: usize,
}

pub fn parse_sections(body: &[u8]) -> Result<Vec<Section>, PlexError> {
    let e: Envelope<SectionsContainer> =
        serde_json::from_slice(body).map_err(|e| PlexError::Parse(e.to_string()))?;
    Ok(e.media_container.directory)
}

pub fn parse_page(body: &[u8]) -> Result<Page, PlexError> {
    let e: Envelope<ItemsContainer> =
        serde_json::from_slice(body).map_err(|e| PlexError::Parse(e.to_string()))?;
    let c = e.media_container;
    let total = c.total_size.unwrap_or(c.size.max(c.metadata.len()));
    Ok(Page {
        items: c.metadata,
        total,
    })
}

/// Plex item types for `/library/sections/{key}/all?type=`.
pub const TYPE_MOVIE: u8 = 1;
pub const TYPE_SHOW: u8 = 2;
pub const TYPE_SEASON: u8 = 3;
pub const TYPE_EPISODE: u8 = 4;

#[derive(Clone)]
pub struct PlexClient {
    base: String,
    token: String,
    http: reqwest::Client,
}

impl PlexClient {
    pub fn new(base: &str, token: &str) -> Result<Self, PlexError> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| PlexError::Http(e.without_url().to_string()))?;
        Ok(Self {
            base: base.trim_end_matches('/').to_owned(),
            token: token.to_owned(),
            http,
        })
    }

    /// A URL on the server for an item's image path, carrying the token.
    pub fn image_url(&self, path: &str) -> String {
        format!(
            "{}{}{}X-Plex-Token={}",
            self.base,
            path,
            if path.contains('?') { "&" } else { "?" },
            self.token
        )
    }

    /// Identifies an image independent of the token, for the art store's download cache.
    pub fn image_cache_id(&self, path: &str) -> String {
        format!("plex:{}{}", self.base, path)
    }

    async fn get(&self, path_and_query: &str) -> Result<Vec<u8>, PlexError> {
        let url = format!("{}{}", self.base, path_and_query);
        let mut last = PlexError::Http("no attempt".into());
        for attempt in 0..4u32 {
            let res = self
                .http
                .get(&url)
                .header("Accept", "application/json")
                .header("X-Plex-Token", &self.token)
                .header("X-Plex-Client-Identifier", "tachyon-metadata")
                .header("X-Plex-Product", "Tachyon")
                .send()
                .await;
            match res {
                Ok(r) if r.status().is_success() => {
                    return r
                        .bytes()
                        .await
                        .map(|b| b.to_vec())
                        .map_err(|e| PlexError::Http(e.without_url().to_string()));
                }
                Ok(r) if r.status().is_server_error() || r.status().as_u16() == 429 => {
                    last = PlexError::Status(r.status().as_u16(), path_and_query.to_owned());
                }
                Ok(r) => {
                    return Err(PlexError::Status(
                        r.status().as_u16(),
                        path_and_query.to_owned(),
                    ))
                }
                Err(e) => last = PlexError::Http(e.without_url().to_string()),
            }
            tokio::time::sleep(Duration::from_millis(300 * 2u64.pow(attempt))).await;
        }
        Err(last)
    }

    pub async fn sections(&self) -> Result<Vec<Section>, PlexError> {
        parse_sections(&self.get("/library/sections").await?)
    }

    /// One page of a section's items of a type.
    pub async fn page(
        &self,
        section: &str,
        kind: u8,
        start: usize,
        size: usize,
    ) -> Result<Page, PlexError> {
        let q = format!(
            "/library/sections/{section}/all?type={kind}&includeGuids=1&X-Plex-Container-Start={start}&X-Plex-Container-Size={size}"
        );
        parse_page(&self.get(&q).await?)
    }
}
