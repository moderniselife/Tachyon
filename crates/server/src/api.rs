//! The client API (`/api/v1`), the web app, and stream auth, enabled by `database_url`.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{ConnectInfo, Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Router;
use tachyon_api::auth::Tokens;
use tachyon_api::{ApiState, MediaHooks};
use tachyon_catalog::Catalog;
use tachyon_index_cache::IndexCache;
use tachyon_metadata::{ArtStore, Progress};
use tower::ServiceExt;
use tower_http::services::{ServeDir, ServeFile};

pub struct Hooks {
    cache: IndexCache,
    indexer: std::sync::OnceLock<Arc<crate::indexer::Indexer>>,
    indexed: Mutex<Option<(u64, u64)>>,
    starts: Mutex<VecDeque<u64>>,
    metadata: Arc<Progress>,
    metadata_enabled: std::sync::atomic::AtomicBool,
    playback: std::sync::OnceLock<Arc<tachyon_playback::PlaybackService>>,
    trickplay_dir: std::sync::OnceLock<PathBuf>,
    /// Where "somebody stopped watching this title at this position" goes (the resume-frame worker).
    stopped: std::sync::OnceLock<tokio::sync::mpsc::UnboundedSender<(i64, i64)>>,
    downloads_dir: std::sync::OnceLock<PathBuf>,
    sources: std::sync::OnceLock<std::collections::HashMap<String, Arc<tachyon_source::Source>>>,
    friends: std::sync::OnceLock<Arc<tachyon_plexfriends::PlexFriends>>,
    youtube: std::sync::OnceLock<Arc<tachyon_youtube::YouTube>>,
    /// Titles warmed from a page view, and when (one warm per title every ten minutes).
    warmed: Mutex<std::collections::HashMap<i64, std::time::Instant>>,
    /// `parallel_per_stream`: the most connections one stream reads a source over.
    parallel: std::sync::atomic::AtomicUsize,
}

impl Hooks {
    pub fn new(cache: IndexCache) -> Arc<Self> {
        Arc::new(Self {
            cache,
            indexer: std::sync::OnceLock::new(),
            indexed: Mutex::new(None),
            starts: Mutex::new(VecDeque::new()),
            metadata: Progress::new(),
            metadata_enabled: std::sync::atomic::AtomicBool::new(false),
            playback: Default::default(),
            trickplay_dir: Default::default(),
            stopped: Default::default(),
            downloads_dir: Default::default(),
            sources: Default::default(),
            friends: Default::default(),
            youtube: Default::default(),
            warmed: Default::default(),
            parallel: std::sync::atomic::AtomicUsize::new(1),
        })
    }

    pub fn set_indexer(&self, ix: Arc<crate::indexer::Indexer>) {
        let _ = self.indexer.set(ix);
    }

    /// Progress of the metadata worker; reporting starts once it is marked enabled.
    pub fn metadata_progress(&self) -> Arc<Progress> {
        self.metadata_enabled
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.metadata.clone()
    }

    pub fn set_trickplay_dir(&self, dir: PathBuf) {
        let _ = self.trickplay_dir.set(dir);
    }

    pub fn set_stopped_sender(&self, tx: tokio::sync::mpsc::UnboundedSender<(i64, i64)>) {
        let _ = self.stopped.set(tx);
    }

    pub fn set_downloads_dir(&self, dir: PathBuf) {
        let _ = self.downloads_dir.set(dir);
    }

    pub fn set_friends(&self, f: Arc<tachyon_plexfriends::PlexFriends>) {
        let _ = self.friends.set(f);
    }

    pub fn set_youtube(&self, yt: Arc<tachyon_youtube::YouTube>) {
        let _ = self.youtube.set(yt);
    }

    pub fn youtube(&self) -> Option<Arc<tachyon_youtube::YouTube>> {
        self.youtube.get().cloned()
    }

    pub fn friends(&self) -> Option<Arc<tachyon_plexfriends::PlexFriends>> {
        self.friends.get().cloned()
    }

    pub fn set_sources(&self, s: std::collections::HashMap<String, Arc<tachyon_source::Source>>) {
        let _ = self.sources.set(s);
    }

    pub fn set_parallel(&self, n: usize) {
        self.parallel.store(n, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn set_playback(&self, p: Arc<tachyon_playback::PlaybackService>) {
        let _ = self.playback.set(p);
    }

    /// Time from request to first byte of a stream opened at offset 0.
    pub fn record_start(&self, ms: u64) {
        let mut s = self.starts.lock().unwrap();
        if s.len() >= 200 {
            s.pop_front();
        }
        s.push_back(ms);
    }

    /// Recount indexed files and their media bytes from the catalog every 5 minutes.
    pub fn spawn_indexed_counter(self: &Arc<Self>, catalog: Catalog) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                let row: Result<(i64, i64), _> = sqlx::query_as(
                    "SELECT count(*), coalesce(sum(f.size), 0)::bigint FROM index_entries e
                     JOIN files f ON f.id = e.file_id WHERE e.kind = 'open_index' AND f.state = 'available'",
                )
                .fetch_one(catalog.pool())
                .await;
                if let Ok((n, b)) = row {
                    *me.indexed.lock().unwrap() = Some((n as u64, b as u64));
                }
                tokio::time::sleep(Duration::from_secs(300)).await;
            }
        });
    }
}

impl MediaHooks for Hooks {
    fn is_ready(&self, source: &str, path: &str) -> bool {
        self.cache.contains_sync(source, path)
    }

    fn indexed(&self) -> Option<(u64, u64)> {
        *self.indexed.lock().unwrap()
    }

    fn on_play(&self, title: i64, upcoming: Vec<i64>) {
        if let Some(ix) = self.indexer.get().cloned() {
            tokio::spawn(async move {
                ix.want_titles(&[title], crate::indexer::Priority::Now)
                    .await;
                ix.want_titles(&upcoming, crate::indexer::Priority::Now)
                    .await;
            });
        }
    }

    fn warm_title(&self, title: i64) {
        {
            let mut w = self.warmed.lock().unwrap();
            if w.get(&title)
                .is_some_and(|t| t.elapsed() < Duration::from_secs(600))
            {
                return;
            }
            w.retain(|_, t| t.elapsed() < Duration::from_secs(600));
            w.insert(title, std::time::Instant::now());
        }
        if let Some(ix) = self.indexer.get().cloned() {
            // Now, like a play: someone opened the title page and is about to press Play, and
            // the open index plus start chunk take one round trip to the source. Waiting for an
            // idle source (the NextUp rules) meant the warm-up often had not started by then.
            // It still keeps to the source's background request budget.
            let playback = self.playback.get().cloned();
            tokio::spawn(async move {
                ix.want_titles(&[title], crate::indexer::Priority::Now)
                    .await;
                if let Some(pb) = playback {
                    ix.probe_when_indexed(title, pb).await;
                }
            });
        }
    }

    fn metadata_progress(&self) -> Option<(u64, u64)> {
        self.metadata_enabled
            .load(std::sync::atomic::Ordering::Relaxed)
            .then(|| self.metadata.get())
    }

    fn playback(&self) -> Option<Arc<tachyon_playback::PlaybackService>> {
        self.playback.get().cloned()
    }

    fn trickplay_dir(&self) -> Option<PathBuf> {
        self.trickplay_dir.get().cloned()
    }

    fn downloads_dir(&self) -> Option<PathBuf> {
        self.downloads_dir.get().cloned()
    }

    fn on_stop(&self, title: i64, position_ms: i64) {
        if let Some(tx) = self.stopped.get() {
            let _ = tx.send((title, position_ms));
        }
    }

    fn source(&self, name: &str) -> Option<Arc<tachyon_source::Source>> {
        self.sources
            .get()
            .and_then(|m| m.get(name).cloned())
            .or_else(|| self.friends.get().and_then(|f| f.source(name)))
    }

    fn source_stats(&self, name: &str) -> Option<tachyon_playback::source_fit::SourceStats> {
        let src = self.source(name)?;
        crate::source_speed::stats(
            &src,
            self.parallel.load(std::sync::atomic::Ordering::Relaxed),
        )
    }

    fn source_down(&self, name: &str) -> bool {
        self.source(name).is_some_and(|s| {
            let h = s.health();
            h.state == tachyon_source::health::State::Down || h.circuit_open
        })
    }

    fn median_start_ms(&self) -> Option<u64> {
        let s = self.starts.lock().unwrap();
        if s.is_empty() {
            return None;
        }
        let mut v: Vec<u64> = s.iter().copied().collect();
        v.sort_unstable();
        Some(v[v.len() / 2])
    }
}

/// Whether a request really comes from a program on this machine, rather than from someone on the
/// internet through a reverse proxy or tunnel that runs here (cloudflared, nginx, Caddy): those
/// connect from loopback too, but always say whom they forward for.
pub fn direct_local(peer: &SocketAddr, headers: &axum::http::HeaderMap) -> bool {
    peer.ip().is_loopback()
        && ![
            "x-forwarded-for",
            "x-real-ip",
            "forwarded",
            "cf-connecting-ip",
            "true-client-ip",
            "x-forwarded-host",
            "cf-ray",
        ]
        .iter()
        .any(|h| headers.contains_key(*h))
}

/// `/stream` needs a valid token, except from programs on this machine (ffmpeg, the health check).
pub async fn stream_auth(
    State(tokens): State<Tokens>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    if direct_local(&peer, req.headers()) {
        return next.run(req).await;
    }
    let from_query = req
        .uri()
        .query()
        .and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("token=")));
    let from_header = req
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "));
    // Only `/stream` is open to other machines, and only with a token for the file asked for (or a
    // worker's stream token): an account's own token would read every file of every source,
    // whatever libraries it may see. `/index` and `/stats` are for this machine.
    let file = stream_target(req.uri().path());
    let ok = match (from_query.or(from_header), file) {
        (Some(t), Some((source, path))) => tokens.opens_file(t, &source, &path, chrono_now()).await,
        _ => false,
    };
    if ok {
        next.run(req).await
    } else {
        (StatusCode::UNAUTHORIZED, "token required").into_response()
    }
}

/// `(source, path)` of a `/stream/{source}/{path}` request, decoded as the handler sees them.
fn stream_target(uri_path: &str) -> Option<(String, String)> {
    let rest = uri_path.strip_prefix("/stream/")?;
    let (source, path) = rest.split_once('/')?;
    let dec = |s: &str| {
        percent_encoding::percent_decode_str(s)
            .decode_utf8()
            .ok()
            .map(|c| c.into_owned())
    };
    Some((dec(source)?, dec(path)?))
}

fn chrono_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub async fn connect(url: &str) -> anyhow::Result<Catalog> {
    let catalog = Catalog::connect(url).await?;
    catalog.migrate().await?;
    Ok(catalog)
}

const FIRE_TV_APK: &str =
    "https://github.com/moderniselife/Tachyon/releases/download/nightly/Tachyon-FireTV.apk";
const ANDROID_RELEASES: &str = "https://github.com/moderniselife/Tachyon/releases/tag/nightly";

/// `/api/v1` (with the artwork store), the Jellyfin-compatible API at the server root, plus the web
/// app (with SPA fallback to `index.html`) when `web_dir` is set. `stream` is the in-process
/// `/stream/{source}/{path}` service the Jellyfin stream endpoints call; Jellyfin paths must be
/// served through `tachyon_jellyfin_server::case_insensitive`.
#[allow(clippy::too_many_arguments)]
pub fn routes<S: Clone + Send + Sync + 'static>(
    catalog: Catalog,
    tokens: Tokens,
    hooks: Arc<Hooks>,
    web_dir: Option<PathBuf>,
    admin: Arc<dyn tachyon_api::admin::AdminHooks>,
    art: ArtStore,
    stream: Router,
    server_name: String,
    server_id: String,
    livetv: Option<Arc<tachyon_livetv::LiveTv>>,
    ai: Arc<tachyon_ai::AiService>,
    remote: tachyon_api::remote::RemoteConfig,
    enricher: Option<tachyon_metadata::Enricher>,
    viewers: Arc<tachyon_api::viewers::Viewers>,
) -> Router<S> {
    let mut state = ApiState::new(catalog.clone(), tokens.clone(), hooks.clone())
        .with_art(art.clone())
        .with_admin(admin)
        .with_ai(ai)
        .with_remote(remote)
        .with_viewers(viewers);
    if let Some(tv) = livetv {
        state = state.with_livetv(tv);
    }
    if let Some(e) = enricher {
        state = state.with_enricher(e);
    }
    if let Some(f) = hooks.friends() {
        state = state.with_plex_friends(f);
    }
    if let Some(yt) = hooks.youtube() {
        state = state.with_youtube(yt);
    }
    tachyon_api::downloads::spawn_runner(state.clone());
    tachyon_api::charts::spawn_worker(state.clone());
    tachyon_api::automation::spawn_reaper(state.clone());
    tachyon_api::playlist_import::spawn_worker(state.clone());
    tachyon_api::relay::spawn_worker(state.clone());
    tachyon_api::updatepoll::spawn(state.clone());
    tachyon_api::discover::warm(state.catalog.pool().clone());
    let jellyfin =
        tachyon_jellyfin_server::JfState::new(catalog, tokens, hooks, server_id, server_name)
            .with_art(art)
            .with_stream(stream)
            .with_remote(state.remote.as_ref().clone(), state.login_limiter());
    let r = Router::new()
        .nest("/api/v1", tachyon_api::router(state.clone()))
        // Short addresses for installing the TV apps by typing on a remote (the Downloader app on
        // Fire TV, a browser on Android TV): the newest nightly package.
        .route(
            "/firetv",
            axum::routing::get(|| async { axum::response::Redirect::temporary(FIRE_TV_APK) }),
        )
        .route(
            "/androidtv",
            axum::routing::get(|| async { axum::response::Redirect::temporary(ANDROID_RELEASES) }),
        )
        .merge(tachyon_jellyfin_server::router(jellyfin));
    // Shared links (/title/<id>, /party/<code>) answer the web app with preview tags in its head,
    // for the chat apps that show a card for a link.
    let r = match &web_dir {
        Some(dir) => r.merge(tachyon_api::linkpreview::pages(state.clone(), dir.clone())),
        None => r,
    };
    let spa = web_dir.map(|dir| {
        let index = dir.join("index.html");
        ServeDir::new(dir).fallback(ServeFile::new(index))
    });
    // The web app's own `/playlists` and `/collections` pages share their first path segment with
    // Jellyfin routes. A browser opening one (a reload, a bookmark) asks for HTML, which no
    // Jellyfin client ever does: give it the web app.
    let spa_pages = spa.clone();
    let r = r.layer(axum::middleware::from_fn(
        move |req: Request, next: Next| {
            let spa = spa_pages.clone();
            async move {
                match spa {
                    Some(spa) if is_web_page(&req) => match spa
                        .oneshot(
                            Request::builder()
                                .uri("/index.html")
                                .body(axum::body::Body::empty())
                                .unwrap(),
                        )
                        .await
                    {
                        Ok(res) => web_cache_headers("/index.html", res.into_response()),
                        Err(never) => match never {},
                    },
                    _ => next.run(req).await,
                }
            }
        },
    ));
    // Unmatched Jellyfin paths get a JSON 404 (a catch-all HTML page would be parsed as JSON by
    // every SDK); everything else falls through to the web app, when there is one.
    r.fallback(move |req: Request| {
        let spa = spa.clone();
        async move {
            // (The layer above only sees matched routes; this catches the unmatched ones.)
            if tachyon_jellyfin_server::is_jellyfin_path(req.uri().path())
                && !(spa.is_some() && is_web_page(&req))
            {
                return tachyon_jellyfin_server::error::JfError::not_found("no such route")
                    .into_response();
            }
            let path = req.uri().path().to_owned();
            match spa {
                Some(spa) => match spa.oneshot(req).await {
                    Ok(res) => web_cache_headers(&path, res.into_response()),
                    Err(never) => match never {},
                },
                None => StatusCode::NOT_FOUND.into_response(),
            }
        }
    })
    .layer(compression())
    .layer(axum::middleware::from_fn(log_slow))
}

/// Logs API replies that took over 250 ms to start (JSON only: streams and files are long by
/// nature), so slow pages show up in the server log with their path.
async fn log_slow(req: Request, next: Next) -> Response {
    let started = std::time::Instant::now();
    let path = req.uri().path().to_owned();
    let method = req.method().clone();
    let res = next.run(req).await;
    let ms = started.elapsed().as_millis();
    if ms > 250 {
        let json = res
            .headers()
            .get(axum::http::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|c| c.starts_with("application/json"));
        if json {
            tracing::info!(%method, path = %path, ms = ms as u64, status = res.status().as_u16(), "slow request");
        }
    }
    res
}

/// gzip or Brotli for text: JSON (a full Live TV channel list is several MB, its guide tens of
/// MB), the web app's scripts and styles, playlists and subtitles. Video, audio, images and
/// event streams go out as they are.
fn compression(
) -> tower_http::compression::CompressionLayer<impl tower_http::compression::Predicate> {
    use tower_http::compression::{
        predicate::SizeAbove, CompressionLayer, CompressionLevel, Predicate,
    };
    let textual = |_: StatusCode,
                   _: axum::http::Version,
                   h: &axum::http::HeaderMap,
                   _: &axum::http::Extensions| {
        let ct = h
            .get(axum::http::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let ct = ct
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        (ct.starts_with("text/") && ct != "text/event-stream")
            || matches!(
                ct.as_str(),
                "application/json"
                    | "application/javascript"
                    | "application/xml"
                    | "image/svg+xml"
                    | "application/vnd.apple.mpegurl"
                    | "application/x-mpegurl"
                    | "application/manifest+json"
            )
    };
    CompressionLayer::new()
        .quality(CompressionLevel::Precise(4))
        .compress_when(SizeAbove::new(1024).and(textual))
}

/// Caching for the web app: the HTML page must be checked every time (a deploy changes which
/// bundle it loads, and a browser's guessed freshness kept people on an old app for hours), while
/// the hashed files under /assets never change and can be kept for good.
fn web_cache_headers(path: &str, mut res: Response) -> Response {
    let html = res
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/html"));
    let value = if html {
        "no-cache"
    } else if path.starts_with("/assets/") && res.status().is_success() {
        "public, max-age=31536000, immutable"
    } else {
        return res;
    };
    res.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static(value),
    );
    res
}

/// A browser navigation (GET for HTML) to one of the web app's pages whose path Jellyfin also uses.
fn is_web_page(req: &Request) -> bool {
    if req.method() != axum::http::Method::GET {
        return false;
    }
    let html = req
        .headers()
        .get(axum::http::header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|a| a.contains("text/html"));
    let p = req.uri().path().trim_end_matches('/');
    let mut seg = p.trim_start_matches('/').split('/');
    let (first, rest) = (seg.next().unwrap_or(""), seg.count());
    html && matches!(first, "playlists" | "collections") && rest <= 1
}

/// What the web app may load, for its HTML pages: its own files, artwork from anywhere (TMDB,
/// guide images), the Chromecast sender from gstatic, YouTube trailers in a frame, and nothing
/// else. Scripts injected through a title's metadata would have nowhere to come from.
const CSP: &str = "default-src 'self'; script-src 'self' https://www.gstatic.com; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https: http:; media-src 'self' blob: data: https:; font-src 'self' data:; connect-src 'self' https://www.gstatic.com; worker-src 'self' blob:; frame-src https://www.youtube-nocookie.com blob:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'";

/// The Chromecast receiver page (/cast/receiver.html): the Cast framework loads its player,
/// styles and fonts from gstatic, and the page runs on the Chromecast, not in a browser tab.
const CAST_CSP: &str = "default-src 'self'; script-src 'self' https://www.gstatic.com; style-src 'self' 'unsafe-inline' https://www.gstatic.com https://fonts.googleapis.com; img-src 'self' data: blob: https: http:; media-src 'self' blob: data: https:; font-src 'self' data: https://www.gstatic.com https://fonts.gstatic.com; connect-src 'self' https:; worker-src 'self' blob:; object-src 'none'; base-uri 'self'; frame-ancestors 'none'";

/// Headers on every answer: no type sniffing, only the origin (never a path with a token in it)
/// sent as a referrer to other sites,
/// no framing of the app by other sites, and the content policy on HTML.
pub async fn security_headers(req: Request, next: Next) -> Response {
    use axum::http::header::{
        HeaderValue, CONTENT_TYPE, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
    };
    let cast_page = req.uri().path().starts_with("/cast/");
    let mut res = next.run(req).await;
    let html = res
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/html"));
    let h = res.headers_mut();
    h.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(
        REFERRER_POLICY,
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    if html {
        h.insert(X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
        h.insert(
            axum::http::header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(if cast_page { CAST_CSP } else { CSP }),
        );
    }
    res
}

/// Media paths that cast receivers (Chromecast) and other origins load directly: HLS playlists
/// and segments, subtitles and streams. Their credential is in the URL (a session id or token),
/// so allowing any origin to read them exposes nothing a URL holder couldn't already fetch.
pub fn cors_media_path(path: &str) -> bool {
    const PREFIXES: [&str; 7] = [
        "/api/v1/hls/",
        "/api/v1/youtube/hls/",
        "/api/v1/subtitles/",
        "/api/v1/livetv/hls/",
        "/api/v1/ai/subtitles/",
        "/stream/",
        "/api/v1/art/",
    ];
    PREFIXES.iter().any(|p| path.starts_with(p))
        || (path.starts_with("/api/v1/music/tracks/") && path.ends_with("/stream"))
}

/// CORS for [`cors_media_path`]s: `*` origin, `Range` allowed, range headers exposed, and
/// preflights answered directly.
pub async fn media_cors(req: Request, next: Next) -> Response {
    if !cors_media_path(req.uri().path()) {
        return next.run(req).await;
    }
    let set = |h: &mut axum::http::HeaderMap| {
        use axum::http::HeaderValue;
        h.insert("access-control-allow-origin", HeaderValue::from_static("*"));
        h.insert(
            "access-control-allow-methods",
            HeaderValue::from_static("GET, HEAD, OPTIONS"),
        );
        h.insert(
            "access-control-allow-headers",
            HeaderValue::from_static("Range, Content-Type"),
        );
        h.insert(
            "access-control-expose-headers",
            HeaderValue::from_static("Content-Length, Content-Range, Accept-Ranges, Content-Type"),
        );
        h.insert("access-control-max-age", HeaderValue::from_static("86400"));
    };
    if req.method() == axum::http::Method::OPTIONS {
        let mut res = StatusCode::NO_CONTENT.into_response();
        set(res.headers_mut());
        return res;
    }
    let mut res = next.run(req).await;
    set(res.headers_mut());
    res
}

#[cfg(test)]
mod cors_tests {
    #[tokio::test]
    async fn json_and_text_are_compressed_and_video_is_not() {
        use axum::http::header::{ACCEPT_ENCODING, CONTENT_ENCODING, CONTENT_TYPE};
        use tower::ServiceExt;
        let big = "x".repeat(50_000);
        let (json, video) = (big.clone(), big);
        let app: axum::Router = axum::Router::new()
            .route(
                "/json",
                axum::routing::get(move || {
                    let b = json.clone();
                    async move { ([(CONTENT_TYPE, "application/json")], b) }
                }),
            )
            .route(
                "/video",
                axum::routing::get(move || {
                    let b = video.clone();
                    async move { ([(CONTENT_TYPE, "video/mp4")], b) }
                }),
            )
            .route(
                "/small",
                axum::routing::get(|| async { ([(CONTENT_TYPE, "application/json")], "{}") }),
            )
            .layer(super::compression());
        let get = |p: &'static str| {
            axum::http::Request::builder()
                .uri(p)
                .header(ACCEPT_ENCODING, "gzip, br")
                .body(axum::body::Body::empty())
                .unwrap()
        };
        let r = app.clone().oneshot(get("/json")).await.unwrap();
        assert!(
            r.headers().get(CONTENT_ENCODING).is_some(),
            "JSON is compressed"
        );
        let r = app.clone().oneshot(get("/video")).await.unwrap();
        assert!(
            r.headers().get(CONTENT_ENCODING).is_none(),
            "video goes out as it is"
        );
        let r = app.oneshot(get("/small")).await.unwrap();
        assert!(
            r.headers().get(CONTENT_ENCODING).is_none(),
            "tiny replies aren't worth it"
        );
    }

    use super::*;
    use axum::routing::get;
    use tower::ServiceExt;

    #[test]
    fn browser_pages_that_share_jellyfin_paths() {
        let req = |m: &str, p: &str, accept: &str| {
            Request::builder()
                .method(m)
                .uri(p)
                .header("accept", accept)
                .body(axum::body::Body::empty())
                .unwrap()
        };
        let html = "text/html,application/xhtml+xml,*/*;q=0.8";
        assert!(is_web_page(&req("GET", "/playlists", html)));
        assert!(is_web_page(&req("GET", "/collections/12", html)));
        assert!(
            !is_web_page(&req("GET", "/playlists", "application/json")),
            "Jellyfin clients get the API"
        );
        assert!(!is_web_page(&req("GET", "/playlists/12/items", html)));
        assert!(!is_web_page(&req("POST", "/playlists", html)));
        assert!(!is_web_page(&req("GET", "/items", html)));
    }

    #[test]
    fn media_paths() {
        assert!(cors_media_path("/api/v1/hls/abc/master.m3u8"));
        assert!(cors_media_path("/api/v1/subtitles/abc/3.vtt"));
        assert!(cors_media_path("/stream/webdav/a.mkv"));
        assert!(cors_media_path("/api/v1/music/tracks/12/stream"));
        assert!(!cors_media_path("/api/v1/music/tracks/12"));
        assert!(!cors_media_path("/api/v1/auth/login"));
        assert!(!cors_media_path("/api/v1/admin/users"));
    }

    #[tokio::test]
    async fn preflight_and_headers() {
        let app = axum::Router::new()
            .route("/api/v1/hls/:s/:f", get(|| async { "#EXTM3U" }))
            .route("/api/v1/home", get(|| async { "{}" }))
            .layer(axum::middleware::from_fn(media_cors));
        let pre = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .method("OPTIONS")
                    .uri("/api/v1/hls/x/master.m3u8")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(pre.status(), StatusCode::NO_CONTENT);
        assert_eq!(
            pre.headers()["access-control-allow-headers"],
            "Range, Content-Type"
        );
        let get_ = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .uri("/api/v1/hls/x/master.m3u8")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(get_.headers()["access-control-allow-origin"], "*");
        let other = app
            .oneshot(
                axum::http::Request::builder()
                    .uri("/api/v1/home")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(other.headers().get("access-control-allow-origin").is_none());
    }

    #[test]
    fn stream_targets_decode_like_the_handler() {
        assert_eq!(
            stream_target("/stream/webdav/Films/A%20(2020)/a.mkv"),
            Some(("webdav".into(), "Films/A (2020)/a.mkv".into()))
        );
        assert_eq!(
            stream_target("/stream/web%64av/x.mkv"),
            Some(("webdav".into(), "x.mkv".into()))
        );
        assert_eq!(
            stream_target("/index/webdav/x.mkv"),
            None,
            "only /stream takes file tokens"
        );
        assert_eq!(stream_target("/stats"), None);
    }

    #[tokio::test]
    async fn security_headers_on_pages_and_api() {
        let app = axum::Router::new()
            .route(
                "/",
                get(|| async { axum::response::Html("<!doctype html>") }),
            )
            .route(
                "/api/v1/home",
                get(|| async { axum::Json(serde_json::json!({})) }),
            )
            .layer(axum::middleware::from_fn(security_headers));
        let get_ = |p: &'static str| {
            app.clone().oneshot(
                axum::http::Request::builder()
                    .uri(p)
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
        };
        let page = get_("/").await.unwrap();
        let h = page.headers();
        assert_eq!(h["x-frame-options"], "DENY");
        assert_eq!(h["x-content-type-options"], "nosniff");
        let csp = h["content-security-policy"].to_str().unwrap();
        assert!(
            csp.contains("frame-ancestors 'none'")
                && csp.contains("object-src 'none'")
                && !csp.contains("unsafe-eval")
        );
        assert!(
            !csp.split(';')
                .any(|d| d.trim().starts_with("script-src") && d.contains("unsafe-inline")),
            "no inline scripts"
        );
        let api = get_("/api/v1/home").await.unwrap();
        assert_eq!(api.headers()["x-content-type-options"], "nosniff");
        assert!(api.headers().get("content-security-policy").is_none());
    }
}
