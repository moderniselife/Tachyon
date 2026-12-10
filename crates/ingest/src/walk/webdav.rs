use std::collections::{HashSet, VecDeque};
use std::time::Duration;

use chrono::{DateTime, Utc};
use futures::stream::FuturesUnordered;
use futures::{Stream, StreamExt};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use quick_xml::events::Event;
use quick_xml::Reader;
use tachyon_source::SourceConfig;

use super::stream_from_channel;
use crate::error::{IngestError, Result};
use crate::event::FileEvent;
use crate::filter::{skip_dir, skip_file};

const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

const PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/><d:getcontentlength/><d:getlastmodified/><d:getetag/></d:prop></d:propfind>"#;

/// Awaited before each folder listing, so a walk can wait while the source is busy streaming.
#[derive(Clone)]
pub struct Pace(
    pub std::sync::Arc<dyn Fn() -> futures::future::BoxFuture<'static, ()> + Send + Sync>,
    /// Told when the server answers "too many requests", so the source's shared request budget
    /// learns from walks too.
    pub Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
);

impl std::fmt::Debug for Pace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pace")
    }
}

/// How to reach a WebDAV server.
#[derive(Debug, Clone)]
pub struct WebDavConfig {
    /// Collection URL every path is relative to, e.g. `http://host:8085/dav`.
    pub base_url: String,
    pub user: Option<String>,
    pub password: Option<String>,
    /// PROPFIND requests in flight at once.
    pub concurrency: usize,
    pub timeout: Duration,
    /// Attempts per folder for 429 and 5xx answers and connection errors.
    pub attempts: u32,
    /// Report audio, photos and books as well as video (the ingester keeps what each library takes).
    pub all_media: bool,
    pub pace: Option<Pace>,
}

impl WebDavConfig {
    pub fn new(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            user: None,
            password: None,
            concurrency: 8,
            timeout: Duration::from_secs(60),
            attempts: 4,
            all_media: false,
            pace: None,
        }
    }

    pub fn from_source(cfg: &SourceConfig) -> Result<Self> {
        if cfg.base_url.is_empty() {
            return Err(IngestError::Config(format!(
                "{}: base_url is required",
                cfg.name
            )));
        }
        let mut c = Self::new(cfg.base_url.clone());
        c.user = cfg.user.clone();
        c.password = cfg.password.clone();
        // stay well inside the source's own connection budget
        c.concurrency = cfg.max_connections.clamp(1, 8);
        Ok(c)
    }
}

/// One `<response>` of a multistatus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DavEntry {
    /// Percent-decoded href as the server sent it (a path, or a full URL), without a trailing slash.
    pub href: String,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub etag: Option<String>,
    pub modified: Option<DateTime<Utc>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Href,
    Length,
    Modified,
    Etag,
}

/// Parse a PROPFIND multistatus body. Namespace prefixes are ignored (`D:`, `d:`, none).
pub fn parse_multistatus(xml: &str) -> Result<Vec<DavEntry>> {
    let bad = |e: &dyn std::fmt::Display| IngestError::walk("multistatus", e);
    let mut r = Reader::from_str(xml);
    r.config_mut().trim_text(true);
    let mut out = Vec::new();
    let mut cur: Option<DavEntry> = None;
    let mut field: Option<Field> = None;
    let mut href = String::new();
    loop {
        match r.read_event().map_err(|e| bad(&e))? {
            Event::Start(e) => {
                let name = e.local_name();
                match name.as_ref() {
                    b"response" => {
                        cur = Some(DavEntry {
                            href: String::new(),
                            is_dir: false,
                            size: None,
                            etag: None,
                            modified: None,
                        });
                        href.clear();
                    }
                    b"href" => field = Some(Field::Href),
                    b"getcontentlength" => field = Some(Field::Length),
                    b"getlastmodified" => field = Some(Field::Modified),
                    b"getetag" => field = Some(Field::Etag),
                    b"collection" => {
                        if let Some(c) = cur.as_mut() {
                            c.is_dir = true;
                        }
                    }
                    _ => {}
                }
            }
            Event::Empty(e) => {
                if e.local_name().as_ref() == b"collection" {
                    if let Some(c) = cur.as_mut() {
                        c.is_dir = true;
                    }
                }
            }
            Event::Text(t) => {
                if let (Some(f), Some(c)) = (field, cur.as_mut()) {
                    let text = t.unescape().map_err(|e| bad(&e))?;
                    apply(f, &text, c, &mut href);
                }
            }
            Event::CData(t) => {
                if let (Some(f), Some(c)) = (field, cur.as_mut()) {
                    let raw = t.into_inner();
                    apply(f, &String::from_utf8_lossy(&raw), c, &mut href);
                }
            }
            Event::End(e) => {
                let name = e.local_name();
                match name.as_ref() {
                    b"response" => {
                        if let Some(mut c) = cur.take() {
                            let decoded =
                                percent_decode_str(&href).decode_utf8_lossy().into_owned();
                            if decoded.ends_with('/') {
                                c.is_dir = true;
                            }
                            c.href = decoded.trim_end_matches('/').to_string();
                            if !c.href.is_empty() || c.is_dir {
                                out.push(c);
                            }
                        }
                    }
                    b"href" | b"getcontentlength" | b"getlastmodified" | b"getetag" => field = None,
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}

fn apply(f: Field, text: &str, c: &mut DavEntry, href: &mut String) {
    let text = text.trim();
    match f {
        Field::Href => href.push_str(text),
        Field::Length => c.size = text.parse().ok(),
        Field::Modified => {
            c.modified = DateTime::parse_from_rfc2822(text)
                .or_else(|_| DateTime::parse_from_rfc3339(text))
                .ok()
                .map(|d| d.with_timezone(&Utc))
        }
        Field::Etag => {
            let t = text.trim_start_matches("W/").trim_matches('"');
            if !t.is_empty() {
                c.etag = Some(t.to_string());
            }
        }
    }
}

/// Path part of a URL or href, without scheme and host.
fn url_path(href: &str) -> &str {
    match href.split_once("://") {
        Some((_, rest)) => rest.find('/').map_or("", |i| &rest[i..]),
        None => href,
    }
}

/// Path of `href` relative to the collection root, `/`-separated with no leading slash.
fn relative_path(href: &str, base_path: &str) -> String {
    let p = url_path(href).trim_matches('/');
    let b = base_path.trim_matches('/');
    let rel = if b.is_empty() {
        p
    } else if p == b {
        ""
    } else if let Some(rest) = p.strip_prefix(b).and_then(|r| r.strip_prefix('/')) {
        rest
    } else {
        p
    };
    rel.to_string()
}

fn dir_url(base_url: &str, rel: &str) -> String {
    let base = base_url.trim_end_matches('/');
    if rel.is_empty() {
        return format!("{base}/");
    }
    let enc: Vec<String> = rel
        .split('/')
        .map(|s| utf8_percent_encode(s, SEGMENT).to_string())
        .collect();
    format!("{base}/{}/", enc.join("/"))
}

async fn propfind(
    client: &reqwest::Client,
    cfg: &WebDavConfig,
    rel: &str,
) -> Result<Vec<DavEntry>> {
    let url = dir_url(&cfg.base_url, rel);
    let method = reqwest::Method::from_bytes(b"PROPFIND").expect("valid method");
    let mut delay = Duration::from_millis(250);
    let mut last = String::new();
    // A server that says it's busy (429) gets more patience than one that fails: up to six more
    // tries, waiting longer each time, so a rate-limited walk slows down instead of giving up.
    let mut busy = 0u32;
    let mut attempt = 0u32;
    while attempt < cfg.attempts.max(1) + busy.min(6) {
        if attempt > 0 {
            tokio::time::sleep(delay).await;
            delay = (delay * 2).min(Duration::from_secs(60));
        }
        attempt += 1;
        let mut req = client
            .request(method.clone(), &url)
            .header("Depth", "1")
            .header(reqwest::header::CONTENT_TYPE, "application/xml")
            .body(PROPFIND_BODY);
        if let Some(u) = &cfg.user {
            req = req.basic_auth(u, cfg.password.as_deref());
        }
        match req.send().await {
            Ok(res) => {
                let status = res.status();
                if status.as_u16() == 207 || status.is_success() {
                    // A big folder's listing (tens of thousands of entries) can take minutes to
                    // arrive from a slow server; a body that broke off is worth another try.
                    match res.text().await {
                        Ok(body) => {
                            return parse_multistatus(&body).map_err(|e| IngestError::walk(&url, e))
                        }
                        Err(e) => {
                            last = format!("listing broke off: {e}");
                            continue;
                        }
                    }
                }
                if status.as_u16() == 429 || status.is_server_error() {
                    if status.as_u16() == 429 {
                        if let Some(Pace(_, Some(told))) = &cfg.pace {
                            told();
                        }
                        busy += 1;
                        delay = delay.max(Duration::from_secs(5));
                    }
                    if let Some(s) = res
                        .headers()
                        .get(reqwest::header::RETRY_AFTER)
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.parse::<u64>().ok())
                    {
                        delay = Duration::from_secs(s.min(60));
                    }
                    last = format!("answered {status}");
                    continue;
                }
                return Err(IngestError::walk(&url, format!("answered {status}")));
            }
            Err(e) => last = e.to_string(),
        }
    }
    Err(IngestError::walk(url, last))
}

/// Recursively list a WebDAV collection with `PROPFIND` at depth 1, `cfg.concurrency` folders at
/// a time. Reports video files (size, etag and last-modified when the server gives them) as
/// `Added` events; hidden and sample entries are skipped. A folder that fails after retries is
/// reported as an `Err` item and the walk carries on.
pub fn walk_webdav(
    source: String,
    cfg: WebDavConfig,
) -> impl Stream<Item = Result<FileEvent>> + Send + 'static {
    let (tx, rx) = tokio::sync::mpsc::channel(1024);
    tokio::spawn(async move {
        // `timeout` is how long the server may go quiet, not how long a listing may take: the
        // top folders of a large library list for minutes, which the old total timeout cut off
        // ("error decoding response body"), so those folders were never re-read.
        let client = match reqwest::Client::builder()
            .read_timeout(cfg.timeout)
            .timeout(
                cfg.timeout
                    .saturating_mul(30)
                    .max(Duration::from_secs(1800)),
            )
            .connect_timeout(Duration::from_secs(10))
            .build()
        {
            Ok(c) => c,
            Err(e) => {
                let _ = tx.send(Err(IngestError::walk(&cfg.base_url, e))).await;
                return;
            }
        };
        let base_path = percent_decode_str(url_path(&cfg.base_url))
            .decode_utf8_lossy()
            .into_owned();
        let mut pending: VecDeque<String> = VecDeque::from([String::new()]);
        let mut seen: HashSet<String> = HashSet::from([String::new()]);
        let mut inflight = FuturesUnordered::new();
        loop {
            while inflight.len() < cfg.concurrency.max(1) {
                if pending.is_empty() {
                    break;
                }
                if let Some(p) = &cfg.pace {
                    (p.0)().await;
                }
                let Some(dir) = pending.pop_front() else {
                    break;
                };
                let (client, cfg) = (&client, &cfg);
                inflight.push(async move {
                    let r = propfind(client, cfg, &dir).await;
                    (dir, r)
                });
            }
            let Some((dir, res)) = inflight.next().await else {
                break;
            };
            match res {
                Err(e) => {
                    let e = IngestError::Folder {
                        dir: dir.clone(),
                        message: e.to_string(),
                    };
                    if tx.send(Err(e)).await.is_err() {
                        return;
                    }
                }
                Ok(entries) => {
                    for e in entries {
                        let rel = relative_path(&e.href, &base_path);
                        if rel == dir || rel.is_empty() {
                            continue; // the collection itself
                        }
                        let name = rel.rsplit('/').next().unwrap_or(&rel);
                        if e.is_dir {
                            if !skip_dir(name) && seen.insert(rel.clone()) {
                                pending.push_back(rel);
                            }
                        } else if !(if cfg.all_media {
                            crate::filter::skip_file_any(name)
                        } else {
                            skip_file(name)
                        }) {
                            let mut ev = FileEvent::added(source.clone(), rel, e.size);
                            ev.etag = e.etag;
                            ev.mtime = e.modified;
                            if tx.send(Ok(ev)).await.is_err() {
                                return;
                            }
                        }
                    }
                }
            }
        }
    });
    stream_from_channel(rx)
}
