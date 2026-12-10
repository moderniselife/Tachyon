//! Optional online lookups for missing artwork: MusicBrainz + Cover Art Archive for albums,
//! Open Library for books. One request per second across everything, an honest User-Agent, and
//! a clean [`LookupError::Offline`] when the network is not there (callers back off, nothing breaks).

use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::Mutex;
use tokio::time::Instant;

#[derive(Debug, thiserror::Error)]
pub enum LookupError {
    /// No connection (or a timeout): try again much later.
    #[error("offline: {0}")]
    Offline(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, LookupError>;

#[derive(Debug, Clone)]
pub struct LookupConfig {
    pub musicbrainz: String,
    pub cover_art_archive: String,
    pub open_library: String,
    pub open_library_covers: String,
    /// Smallest gap between two requests.
    pub interval: Duration,
}

impl Default for LookupConfig {
    fn default() -> Self {
        Self {
            musicbrainz: "https://musicbrainz.org".into(),
            cover_art_archive: "https://coverartarchive.org".into(),
            open_library: "https://openlibrary.org".into(),
            open_library_covers: "https://covers.openlibrary.org".into(),
            interval: Duration::from_secs(1),
        }
    }
}

#[derive(Clone)]
pub struct Lookup {
    http: reqwest::Client,
    cfg: LookupConfig,
    last: Arc<Mutex<Option<Instant>>>,
}

/// What MusicBrainz found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub mbid: String,
}

const MAX_COVER: usize = 12 << 20;

impl Lookup {
    /// `user_agent` should name the app and a way to reach its author, as MusicBrainz asks
    /// (`Tachyon/0.1 (+https://github.com/moderniselife/tachyon)`).
    pub fn new(user_agent: &str, cfg: LookupConfig) -> reqwest::Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(user_agent)
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(8))
            .build()?;
        Ok(Self {
            http,
            cfg,
            last: Arc::new(Mutex::new(None)),
        })
    }

    async fn get(&self, url: &str, query: &[(&str, &str)]) -> Result<reqwest::Response> {
        {
            let mut last = self.last.lock().await;
            if let Some(at) = *last {
                let next = at + self.cfg.interval;
                if next > Instant::now() {
                    tokio::time::sleep_until(next).await;
                }
            }
            *last = Some(Instant::now());
        }
        self.http.get(url).query(query).send().await.map_err(|e| {
            if e.is_connect() || e.is_timeout() {
                LookupError::Offline(e.to_string())
            } else {
                LookupError::Other(e.to_string())
            }
        })
    }

    async fn json(&self, url: &str, query: &[(&str, &str)]) -> Result<Option<Value>> {
        let res = self.get(url, query).await?;
        match res.status().as_u16() {
            200 => {
                let b = res
                    .bytes()
                    .await
                    .map_err(|e| LookupError::Offline(e.to_string()))?;
                serde_json::from_slice(&b)
                    .map(Some)
                    .map_err(|e| LookupError::Other(e.to_string()))
            }
            404 => Ok(None),
            503 | 429 => Err(LookupError::Offline(format!(
                "{} answered {}",
                url,
                res.status()
            ))),
            s => Err(LookupError::Other(format!("{url} answered {s}"))),
        }
    }

    async fn image(&self, url: &str, query: &[(&str, &str)]) -> Result<Option<Vec<u8>>> {
        let res = self.get(url, query).await?;
        match res.status().as_u16() {
            200 => {
                let bytes = res
                    .bytes()
                    .await
                    .map_err(|e| LookupError::Offline(e.to_string()))?;
                Ok(Some(bytes.to_vec()).filter(|b| !b.is_empty() && b.len() <= MAX_COVER))
            }
            404 => Ok(None),
            503 | 429 => Err(LookupError::Offline(format!(
                "{url} answered {}",
                res.status()
            ))),
            s => Err(LookupError::Other(format!("{url} answered {s}"))),
        }
    }

    /// The best MusicBrainz release for an artist and album title.
    pub async fn find_release(&self, artist: &str, album: &str) -> Result<Option<Release>> {
        let clean = |s: &str| s.replace(['"', '\\'], " ");
        let q = format!(
            "release:\"{}\" AND artist:\"{}\"",
            clean(album),
            clean(artist)
        );
        let url = format!(
            "{}/ws/2/release/",
            self.cfg.musicbrainz.trim_end_matches('/')
        );
        let Some(v) = self
            .json(&url, &[("query", &q), ("fmt", "json"), ("limit", "3")])
            .await?
        else {
            return Ok(None);
        };
        Ok(v.get("releases")
            .and_then(Value::as_array)
            .and_then(|a| {
                a.iter()
                    .find(|r| r.get("score").and_then(Value::as_u64).unwrap_or(0) >= 90)
            })
            .and_then(|r| r.get("id").and_then(Value::as_str))
            .map(|id| Release {
                mbid: id.to_string(),
            }))
    }

    /// Front cover of a MusicBrainz release from the Cover Art Archive (500 px).
    pub async fn caa_front(&self, mbid: &str) -> Result<Option<Vec<u8>>> {
        let url = format!(
            "{}/release/{}/front-500",
            self.cfg.cover_art_archive.trim_end_matches('/'),
            mbid
        );
        self.image(&url, &[]).await
    }

    /// Cover art for an album by name: MusicBrainz, then the Cover Art Archive.
    pub async fn album_cover(
        &self,
        artist: &str,
        album: &str,
    ) -> Result<Option<(String, Vec<u8>)>> {
        let Some(rel) = self.find_release(artist, album).await? else {
            return Ok(None);
        };
        Ok(self.caa_front(&rel.mbid).await?.map(|b| (rel.mbid, b)))
    }

    /// Cover of a book from Open Library, by title and (optional) author.
    pub async fn book_cover(&self, title: &str, author: Option<&str>) -> Result<Option<Vec<u8>>> {
        let url = format!(
            "{}/search.json",
            self.cfg.open_library.trim_end_matches('/')
        );
        let mut q = vec![
            ("title", title),
            ("limit", "1"),
            ("fields", "cover_i,title"),
        ];
        if let Some(a) = author {
            q.push(("author", a));
        }
        let Some(v) = self.json(&url, &q).await? else {
            return Ok(None);
        };
        let Some(id) = v
            .get("docs")
            .and_then(Value::as_array)
            .and_then(|d| d.first())
            .and_then(|d| d.get("cover_i"))
            .and_then(Value::as_i64)
        else {
            return Ok(None);
        };
        let url = format!(
            "{}/b/id/{}-L.jpg",
            self.cfg.open_library_covers.trim_end_matches('/'),
            id
        );
        self.image(&url, &[("default", "false")]).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn offline_is_reported_not_fatal() {
        let cfg = LookupConfig {
            musicbrainz: "http://127.0.0.1:1".into(),
            cover_art_archive: "http://127.0.0.1:1".into(),
            open_library: "http://127.0.0.1:1".into(),
            open_library_covers: "http://127.0.0.1:1".into(),
            interval: Duration::from_millis(1),
        };
        let l = Lookup::new("Tachyon-test/0 (+https://example.invalid)", cfg).unwrap();
        assert!(matches!(
            l.album_cover("a", "b").await,
            Err(LookupError::Offline(_))
        ));
        assert!(matches!(
            l.book_cover("t", None).await,
            Err(LookupError::Offline(_))
        ));
    }
}
