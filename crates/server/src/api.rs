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
    sources: std::sync::OnceLock<std::collections::HashMap<String, Arc<tachyon_source::Source>>>,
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
            sources: Default::default(),
        })
    }

    pub fn set_indexer(&self, ix: Arc<crate::indexer::Indexer>) {
        let _ = self.indexer.set(ix);
    }

    /// Progress of the metadata worker; reporting starts once it is marked enabled.
    pub fn metadata_progress(&self) -> Arc<Progress> {
        self.metadata_enabled.store(true, std::sync::atomic::Ordering::Relaxed);
        self.metadata.clone()
    }

    pub fn set_trickplay_dir(&self, dir: PathBuf) {
        let _ = self.trickplay_dir.set(dir);
    }

    pub fn set_sources(&self, s: std::collections::HashMap<String, Arc<tachyon_source::Source>>) {
        let _ = self.sources.set(s);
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
                ix.want_titles(&[title], crate::indexer::Priority::Now).await;
                ix.want_titles(&upcoming, crate::indexer::Priority::Now).await;
            });
        }
    }

    fn metadata_progress(&self) -> Option<(u64, u64)> {
        self.metadata_enabled.load(std::sync::atomic::Ordering::Relaxed).then(|| self.metadata.get())
    }

    fn playback(&self) -> Option<Arc<tachyon_playback::PlaybackService>> {
        self.playback.get().cloned()
    }

    fn trickplay_dir(&self) -> Option<PathBuf> {
        self.trickplay_dir.get().cloned()
    }

    fn source(&self, name: &str) -> Option<Arc<tachyon_source::Source>> {
        self.sources.get().and_then(|m| m.get(name).cloned())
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

/// `/stream` needs a valid token, except from this machine (Plex, scripts, benchmarks).
pub async fn stream_auth(State(tokens): State<Tokens>, ConnectInfo(peer): ConnectInfo<SocketAddr>, req: Request, next: Next) -> Response {
    if peer.ip().is_loopback() {
        return next.run(req).await;
    }
    let from_query = req.uri().query().and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("token=")));
    let from_header = req
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "));
    match from_query.or(from_header) {
        Some(t) if tokens.verify(t, chrono_now()).is_some() => next.run(req).await,
        _ => (StatusCode::UNAUTHORIZED, "token required").into_response(),
    }
}

fn chrono_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub async fn connect(url: &str) -> anyhow::Result<Catalog> {
    let catalog = Catalog::connect(url).await?;
    catalog.migrate().await?;
    Ok(catalog)
}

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
) -> Router<S> {
    let mut state = ApiState::new(catalog.clone(), tokens.clone(), hooks.clone()).with_art(art.clone()).with_admin(admin).with_ai(ai).with_remote(remote);
    if let Some(tv) = livetv {
        state = state.with_livetv(tv);
    }
    let jellyfin = tachyon_jellyfin_server::JfState::new(catalog, tokens, hooks, server_id, server_name).with_art(art).with_stream(stream).with_remote(state.remote.as_ref().clone(), state.login_limiter());
    let r = Router::new().nest("/api/v1", tachyon_api::router(state)).merge(tachyon_jellyfin_server::router(jellyfin));
    let spa = web_dir.map(|dir| {
        let index = dir.join("index.html");
        ServeDir::new(dir).fallback(ServeFile::new(index))
    });
    // Unmatched Jellyfin paths get a JSON 404 (a catch-all HTML page would be parsed as JSON by
    // every SDK); everything else falls through to the web app, when there is one.
    r.fallback(move |req: Request| {
        let spa = spa.clone();
        async move {
            if tachyon_jellyfin_server::is_jellyfin_path(req.uri().path()) {
                return tachyon_jellyfin_server::error::JfError::not_found("no such route").into_response();
            }
            match spa {
                Some(spa) => match spa.oneshot(req).await {
                    Ok(res) => res.into_response(),
                    Err(never) => match never {},
                },
                None => StatusCode::NOT_FOUND.into_response(),
            }
        }
    })
}
