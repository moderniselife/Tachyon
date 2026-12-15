//! A loopback HTTP server that ffmpeg reads YouTube's files through. YouTube slows a plain
//! request for a whole file down to about playback speed, but answers requests for pieces of up
//! to ~10 MB (`&range=a-b` in the address) at full speed, which is how yt-dlp downloads. This turns
//! ffmpeg's one long (and Range-seekable) request into those pieces, two in flight at a time.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use bytes::Bytes;
use futures::{stream, StreamExt, TryStreamExt};

use crate::model::Stream;

/// The first piece is small so ffmpeg starts quickly; the rest are big.
const FIRST: u64 = 1 << 20;
const PIECE: u64 = 8 << 20;

#[derive(Default)]
pub(crate) struct Targets {
    map: Mutex<HashMap<String, Arc<Stream>>>,
}

impl Targets {
    pub fn add(&self, token: String, s: Stream) {
        self.map.lock().unwrap().insert(token, Arc::new(s));
    }
    pub fn remove(&self, token: &str) {
        self.map.lock().unwrap().remove(token);
    }
    fn get(&self, token: &str) -> Option<Arc<Stream>> {
        self.map.lock().unwrap().get(token).cloned()
    }
}

#[derive(Clone)]
struct Ctx {
    targets: Arc<Targets>,
    http: reqwest::Client,
}

/// `bytes=a-` / `bytes=a-b` → (a, b inclusive), clamped to the file.
pub(crate) fn parse_range(h: Option<&str>, size: u64) -> Option<(u64, u64)> {
    let r = h?.trim().strip_prefix("bytes=")?;
    let (a, b) = r.split_once('-')?;
    if a.is_empty() {
        // a suffix (last n bytes)
        let n: u64 = b.parse().ok()?;
        return (n > 0 && size > 0).then(|| (size.saturating_sub(n), size - 1));
    }
    let a: u64 = a.parse().ok()?;
    let b: u64 = if b.is_empty() {
        size.saturating_sub(1)
    } else {
        b.parse().ok()?
    };
    (a < size && a <= b).then(|| (a, b.min(size - 1)))
}

/// The pieces covering `start..=end`.
pub(crate) fn pieces(start: u64, end: u64) -> Vec<(u64, u64)> {
    let mut out = vec![];
    let mut pos = start;
    let mut first = true;
    while pos <= end {
        let len = if first { FIRST } else { PIECE };
        first = false;
        let e = (pos + len - 1).min(end);
        out.push((pos, e));
        pos = e + 1;
    }
    out
}

fn with_range(url: &str, a: u64, b: u64) -> String {
    let sep = if url.contains('?') { '&' } else { '?' };
    format!("{url}{sep}range={a}-{b}")
}

fn request(http: &reqwest::Client, s: &Stream, url: &str) -> reqwest::RequestBuilder {
    let mut r = http.get(url).timeout(Duration::from_secs(60));
    for (k, v) in &s.headers {
        r = r.header(k.as_str(), v.as_str());
    }
    r
}

async fn piece(http: reqwest::Client, s: Arc<Stream>, a: u64, b: u64) -> std::io::Result<Bytes> {
    let url = with_range(&s.url, a, b);
    let mut last = String::new();
    for attempt in 0..4u64 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(400 * attempt)).await;
        }
        match request(&http, &s, &url).send().await {
            Ok(r) if r.status().is_success() => match r.bytes().await {
                Ok(b) => return Ok(b),
                Err(e) => last = e.to_string(),
            },
            // the address expired or was refused: retrying won't help
            Ok(r)
                if r.status() == reqwest::StatusCode::FORBIDDEN
                    || r.status() == reqwest::StatusCode::GONE =>
            {
                tracing::warn!(range = %format!("{a}-{b}"), status = %r.status(), "youtube: YouTube refused a piece");
                return Err(std::io::Error::other(format!(
                    "YouTube refused the stream ({})",
                    r.status()
                )));
            }
            Ok(r) => last = format!("status {}", r.status()),
            Err(e) => last = e.to_string(),
        }
    }
    tracing::warn!(range = %format!("{a}-{b}"), error = %last, "youtube: a piece couldn't be read");
    Err(std::io::Error::other(format!(
        "reading from YouTube failed: {last}"
    )))
}

async fn serve(State(ctx): State<Ctx>, Path(token): Path<String>, headers: HeaderMap) -> Response {
    let Some(s) = ctx.targets.get(&token) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let Some(size) = s.size.filter(|n| *n > 0) else {
        // length unknown: pass the whole file through as it comes (slower, but works)
        return match request(&ctx.http, &s, &s.url).send().await {
            Ok(r) if r.status().is_success() => Body::from_stream(r.bytes_stream()).into_response(),
            Ok(r) => (
                StatusCode::BAD_GATEWAY,
                format!("YouTube answered {}", r.status()),
            )
                .into_response(),
            Err(e) => (StatusCode::BAD_GATEWAY, e.to_string()).into_response(),
        };
    };
    let (status, a, b) = match range {
        None => (StatusCode::OK, 0, size - 1),
        Some(h) => match parse_range(Some(h), size) {
            Some((a, b)) => (StatusCode::PARTIAL_CONTENT, a, b),
            None => {
                return (
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    [(header::CONTENT_RANGE, format!("bytes */{size}"))],
                )
                    .into_response()
            }
        },
    };
    let http = ctx.http.clone();
    let body = stream::iter(pieces(a, b))
        .map(move |(x, y)| piece(http.clone(), s.clone(), x, y))
        .buffered(2)
        .map_err(std::io::Error::other);
    let mut resp = Response::new(Body::from_stream(body));
    *resp.status_mut() = status;
    let h = resp.headers_mut();
    h.insert(header::ACCEPT_RANGES, "bytes".parse().unwrap());
    h.insert(
        header::CONTENT_LENGTH,
        (b - a + 1).to_string().parse().unwrap(),
    );
    if status == StatusCode::PARTIAL_CONTENT {
        h.insert(
            header::CONTENT_RANGE,
            format!("bytes {a}-{b}/{size}").parse().unwrap(),
        );
    }
    resp
}

/// Starts the loopback server; returns its port.
pub(crate) async fn start(targets: Arc<Targets>, http: reqwest::Client) -> anyhow::Result<u16> {
    let app = Router::new()
        .route("/s/:token", get(serve))
        .with_state(Ctx { targets, http });
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = listener.local_addr()?.port();
    tokio::spawn(async move {
        if let Err(e) = axum::serve(listener, app).await {
            tracing::error!(error = %e, "youtube: loopback reader stopped");
        }
    });
    Ok(port)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(parse_range(Some("bytes=0-"), 100), Some((0, 99)));
        assert_eq!(parse_range(Some("bytes=10-19"), 100), Some((10, 19)));
        assert_eq!(parse_range(Some("bytes=90-500"), 100), Some((90, 99)));
        assert_eq!(parse_range(Some("bytes=-10"), 100), Some((90, 99)));
        assert_eq!(parse_range(Some("bytes=100-"), 100), None);
        assert_eq!(parse_range(Some("items=0-1"), 100), None);
    }

    #[test]
    fn pieces_cover_the_range_exactly() {
        let p = pieces(5, 20 << 20);
        assert_eq!(p[0], (5, 5 + FIRST - 1));
        assert_eq!(p[1].0, 5 + FIRST);
        assert_eq!(p.last().unwrap().1, 20 << 20);
        for w in p.windows(2) {
            assert_eq!(w[0].1 + 1, w[1].0);
            assert!(w[1].1 - w[1].0 < PIECE);
        }
        assert_eq!(pieces(7, 7), vec![(7, 7)]);
        assert_eq!(
            with_range("https://x/v?a=1", 0, 9),
            "https://x/v?a=1&range=0-9"
        );
    }
}
