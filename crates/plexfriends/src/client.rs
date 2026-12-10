//! A friend's Plex server as seen from Tachyon: polite (one request at a time for catalog work,
//! a pause between them, backing off when told to), honest about who is asking, and never
//! putting the token anywhere but a header.

use std::sync::Arc;
use std::time::{Duration, Instant};

use tachyon_metadata::plex::{self, Item, Page, PlexError, Section};

use crate::identity::Identity;

/// Items asked for per page when importing: modest, it is somebody else's server.
pub const PAGE: usize = 50;

#[derive(Clone)]
pub struct FriendClient {
    pub base: String,
    token: String,
    pub server_name: String,
    identity: Identity,
    http: reqwest::Client,
    /// When the last catalog request finished, so the next one waits `pause`.
    last: Arc<tokio::sync::Mutex<Option<Instant>>>,
    pub pause: Duration,
}

impl FriendClient {
    pub fn new(
        base: &str,
        token: &str,
        server_name: &str,
        identity: Identity,
    ) -> Result<Self, PlexError> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(6))
            .timeout(Duration::from_secs(25))
            .build()
            .map_err(|e| PlexError::Http(e.to_string()))?;
        Ok(Self {
            base: base.trim_end_matches('/').to_owned(),
            token: token.to_owned(),
            server_name: server_name.to_owned(),
            identity,
            http,
            last: Default::default(),
            pause: Duration::from_millis(400),
        })
    }

    pub fn device_name(&self) -> String {
        Identity::device_name(&self.server_name)
    }

    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    /// The headers a source or proxy sends to this server (token included).
    pub fn headers(&self) -> Vec<(String, String)> {
        self.identity
            .headers(&self.device_name(), Some(&self.token))
            .into_iter()
            .filter(|(k, _)| *k != "Accept")
            .map(|(k, v)| (k.to_owned(), v))
            .collect()
    }

    pub fn request(
        &self,
        method: reqwest::Method,
        path_and_query: &str,
    ) -> reqwest::RequestBuilder {
        let mut r = self
            .http
            .request(method, format!("{}{}", self.base, path_and_query));
        for (k, v) in self
            .identity
            .headers(&self.device_name(), Some(&self.token))
        {
            r = r.header(k, v);
        }
        r
    }

    /// One GET with the server's answer (any status), for the proxy.
    pub async fn get_raw(
        &self,
        path_and_query: &str,
        range: Option<&str>,
    ) -> Result<reqwest::Response, PlexError> {
        let mut r = self.request(reqwest::Method::GET, path_and_query);
        if let Some(rg) = range {
            r = r.header(reqwest::header::RANGE, rg);
        }
        r.send()
            .await
            .map_err(|e| PlexError::Http(e.without_url().to_string()))
    }

    async fn wait_turn(&self) {
        let mut last = self.last.lock().await;
        if let Some(t) = *last {
            let since = t.elapsed();
            if since < self.pause {
                tokio::time::sleep(self.pause - since).await;
            }
        }
        *last = Some(Instant::now());
    }

    /// A catalog GET: paced, retried on 5xx and 429 (honouring `Retry-After`), at most three tries.
    async fn get(&self, path_and_query: &str) -> Result<Vec<u8>, PlexError> {
        let mut last_err = PlexError::Http("no attempt".into());
        for attempt in 0..3u32 {
            self.wait_turn().await;
            match self
                .request(reqwest::Method::GET, path_and_query)
                .send()
                .await
            {
                Ok(r) if r.status().is_success() => {
                    return r
                        .bytes()
                        .await
                        .map(|b| b.to_vec())
                        .map_err(|e| PlexError::Http(e.without_url().to_string()));
                }
                Ok(r) if r.status().as_u16() == 429 || r.status().is_server_error() => {
                    let wait = r
                        .headers()
                        .get(reqwest::header::RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.parse::<u64>().ok())
                        .map(|s| Duration::from_secs(s.min(60)));
                    last_err = PlexError::Status(
                        r.status().as_u16(),
                        path_and_query.split('?').next().unwrap_or("").to_owned(),
                    );
                    tokio::time::sleep(wait.unwrap_or(Duration::from_secs(2u64.pow(attempt + 1))))
                        .await;
                }
                Ok(r) => {
                    return Err(PlexError::Status(
                        r.status().as_u16(),
                        path_and_query.split('?').next().unwrap_or("").to_owned(),
                    ))
                }
                Err(e) => {
                    last_err = PlexError::Http(e.without_url().to_string());
                    tokio::time::sleep(Duration::from_secs(1 + attempt as u64)).await;
                }
            }
        }
        Err(last_err)
    }

    /// `GET /identity`: whether the server answers, and how fast. Not paced and not retried.
    pub async fn ping(&self, timeout: Duration) -> Result<Duration, PlexError> {
        let t = Instant::now();
        let r = self
            .request(reqwest::Method::GET, "/identity")
            .timeout(timeout)
            .send()
            .await
            .map_err(|e| {
                PlexError::Http(if e.is_timeout() {
                    "timed out".into()
                } else {
                    e.without_url().to_string()
                })
            })?;
        if !r.status().is_success() {
            return Err(PlexError::Status(r.status().as_u16(), "/identity".into()));
        }
        Ok(t.elapsed())
    }

    pub async fn sections(&self) -> Result<Vec<Section>, PlexError> {
        plex::parse_sections(&self.get("/library/sections").await?)
    }

    /// One page of a section's items of a type. `updated_since` (unix seconds) asks only for items
    /// changed at or after it.
    pub async fn page(
        &self,
        section: &str,
        kind: u8,
        start: usize,
        updated_since: Option<i64>,
    ) -> Result<Page, PlexError> {
        let mut q = format!("/library/sections/{section}/all?type={kind}&includeGuids=1&X-Plex-Container-Start={start}&X-Plex-Container-Size={PAGE}");
        if let Some(t) = updated_since.filter(|t| *t > 0) {
            q.push_str(&format!("&updatedAt%3E%3E%3D={t}"));
        }
        plex::parse_page(&self.get(&q).await?)
    }

    /// One item with its media (`/library/metadata/{ratingKey}`).
    pub async fn item(&self, rating_key: &str) -> Result<Item, PlexError> {
        let rk: String = rating_key
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        let page = plex::parse_page(
            &self
                .get(&format!("/library/metadata/{rk}?includeGuids=1"))
                .await?,
        )?;
        page.items
            .into_iter()
            .next()
            .ok_or_else(|| PlexError::Status(404, format!("/library/metadata/{rk}")))
    }

    /// The universal transcoder's HLS start URL (a path-and-query on this server; the token goes in a header).
    pub fn transcode_start(&self, rating_key: &str, session: &str, p: &TranscodeParams) -> String {
        let rk: String = rating_key
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        let enc = |s: &str| {
            percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
        };
        let mut q: Vec<(String, String)> = vec![
            ("path".into(), format!("/library/metadata/{rk}")),
            ("mediaIndex".into(), "0".into()),
            ("partIndex".into(), "0".into()),
            ("protocol".into(), "hls".into()),
            ("fastSeek".into(), "1".into()),
            (
                "directPlay".into(),
                if p.direct_play { "1" } else { "0" }.into(),
            ),
            (
                "directStream".into(),
                if p.direct_stream { "1" } else { "0" }.into(),
            ),
            (
                "directStreamAudio".into(),
                if p.direct_stream { "1" } else { "0" }.into(),
            ),
            ("copyts".into(), "1".into()),
            ("offset".into(), format!("{}", p.offset_ms.max(0) / 1000)),
            ("session".into(), session.to_owned()),
            ("X-Plex-Session-Identifier".into(), session.to_owned()),
            ("subtitles".into(), "none".into()),
            ("audioBoost".into(), "100".into()),
        ];
        if let Some(kbps) = p.max_kbps {
            q.push(("maxVideoBitrate".into(), kbps.to_string()));
        }
        if let Some(h) = p.max_height {
            q.push((
                "videoResolution".into(),
                format!("{}x{}", (h * 16 / 9) & !1, h),
            ));
        }
        for (k, v) in self.identity.query(&self.device_name()) {
            q.push((k.into(), v));
        }
        q.push(("X-Plex-Client-Profile-Extra".into(), "add-transcode-target(type=videoProfile&context=streaming&protocol=hls&container=mpegts&videoCodec=h264&audioCodec=aac)".into()));
        let query: Vec<String> = q
            .iter()
            .map(|(k, v)| format!("{}={}", enc(k), enc(v)))
            .collect();
        format!(
            "/video/:/transcode/universal/start.m3u8?{}",
            query.join("&")
        )
    }

    /// Tells the server the transcode session is over, so it stops working for us.
    pub async fn stop_transcode(&self, session: &str) {
        let enc =
            percent_encoding::utf8_percent_encode(session, percent_encoding::NON_ALPHANUMERIC)
                .to_string();
        let _ = self
            .request(
                reqwest::Method::GET,
                &format!("/video/:/transcode/universal/stop?session={enc}"),
            )
            .timeout(Duration::from_secs(5))
            .send()
            .await;
    }
}

#[derive(Debug, Clone, Default)]
pub struct TranscodeParams {
    pub offset_ms: i64,
    pub max_kbps: Option<i64>,
    pub max_height: Option<i64>,
    /// Let the server serve the file as it is when the client can play it (rarely wanted here: that is what the part URL is for).
    pub direct_play: bool,
    /// Let it copy the video and audio into HLS when it can, instead of re-encoding.
    pub direct_stream: bool,
}

/// What a friend's item offers for direct play: the part's address under `/library/parts/`.
pub fn part_of(item: &Item) -> Option<(String, &plex::Media, &plex::Part)> {
    for m in &item.media {
        for p in &m.parts {
            if let Some(k) = p
                .key
                .as_deref()
                .filter(|k| k.starts_with("/library/parts/"))
            {
                return Some((part_path(k), m, p));
            }
        }
    }
    None
}

/// `/library/parts/12/345/My Movie.mkv` becomes the source-relative path `12/345/My Movie.mkv`
/// (segments decoded, the source encodes them again).
pub fn part_path(key: &str) -> String {
    let rest = key.trim_start_matches("/library/parts/");
    rest.split('/')
        .map(|s| {
            percent_encoding::percent_decode_str(s)
                .decode_utf8_lossy()
                .into_owned()
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> FriendClient {
        FriendClient::new(
            "https://h.example:32400/",
            "SECRET",
            "Sam's Plex",
            Identity::new("tachyon-1"),
        )
        .unwrap()
    }

    #[test]
    fn the_transcode_url_has_no_token_and_says_who_is_asking() {
        let c = client();
        let u = c.transcode_start(
            "123",
            "sess1",
            &TranscodeParams {
                offset_ms: 90_500,
                max_kbps: Some(4000),
                max_height: Some(720),
                direct_play: false,
                direct_stream: true,
            },
        );
        assert!(u.starts_with(
            "/video/:/transcode/universal/start.m3u8?path=%2Flibrary%2Fmetadata%2F123&"
        ));
        assert!(!u.contains("SECRET") && !u.contains("Token"));
        assert!(
            u.contains("protocol=hls")
                && u.contains("offset=90")
                && u.contains("directPlay=0")
                && u.contains("directStream=1")
        );
        assert!(u.contains("maxVideoBitrate=4000") && u.contains("X%2DPlex%2DProduct=Tachyon"));
        assert!(u.contains("Tachyon%20%28Sam%27s%20Plex%29"));
        assert!(c
            .headers()
            .iter()
            .any(|(k, v)| k == "X-Plex-Token" && v == "SECRET"));
    }

    #[test]
    fn part_paths_drop_the_prefix_and_decode_segments() {
        assert_eq!(
            part_path("/library/parts/12/345/My%20Movie.mkv"),
            "12/345/My Movie.mkv"
        );
    }
}
