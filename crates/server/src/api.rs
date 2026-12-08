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
use tower_http::services::{ServeDir, ServeFile};

pub struct Hooks {
    cache: IndexCache,
    indexed: Mutex<Option<(u64, u64)>>,
    starts: Mutex<VecDeque<u64>>,
    metadata: Arc<Progress>,
    metadata_enabled: std::sync::atomic::AtomicBool,
}

impl Hooks {
    pub fn new(cache: IndexCache) -> Arc<Self> {
        Arc::new(Self {
            cache,
            indexed: Mutex::new(None),
            starts: Mutex::new(VecDeque::new()),
            metadata: Progress::new(),
            metadata_enabled: std::sync::atomic::AtomicBool::new(false),
        })
    }

    /// Progress of the metadata worker; reporting starts once it is marked enabled.
    pub fn metadata_progress(&self) -> Arc<Progress> {
        self.metadata_enabled.store(true, std::sync::atomic::Ordering::Relaxed);
        self.metadata.clone()
    }

    /// Time from request to first byte of a stream opened at offset 0.
    pub fn record_start(&self, ms: u64) {
        let mut s = self.starts.lock().unwrap();
        if s.len() >= 200 {
            s.pop_front();
        }
        s.push_back(ms);
    }

    /// Recount indexed files and their media bytes from the catalog every 15 minutes.
    pub fn spawn_indexed_counter(self: &Arc<Self>, catalog: Catalog) {
        let me = self.clone();
        tokio::spawn(async move {
            loop {
                let rows: Result<Vec<(String, String, i64)>, _> = sqlx::query_as(
                    "SELECT s.name, f.path, f.size FROM files f JOIN sources s ON s.id = f.source_id WHERE f.state = 'available'",
                )
                .fetch_all(catalog.pool())
                .await;
                if let Ok(rows) = rows {
                    let cache = me.cache.clone();
                    let counted = tokio::task::spawn_blocking(move || {
                        rows.iter().filter(|(s, p, _)| cache.contains_sync(s, p)).fold((0u64, 0u64), |(n, b), r| (n + 1, b + r.2 as u64))
                    })
                    .await
                    .ok();
                    *me.indexed.lock().unwrap() = counted;
                }
                tokio::time::sleep(Duration::from_secs(900)).await;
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

    fn metadata_progress(&self) -> Option<(u64, u64)> {
        self.metadata_enabled.load(std::sync::atomic::Ordering::Relaxed).then(|| self.metadata.get())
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

/// `/api/v1` (with the artwork store) plus the web app (with SPA fallback to `index.html`) when `web_dir` is set.
pub fn routes<S: Clone + Send + Sync + 'static>(catalog: Catalog, tokens: Tokens, hooks: Arc<Hooks>, web_dir: Option<PathBuf>, art: ArtStore) -> Router<S> {
    let state = ApiState::new(catalog, tokens, hooks).with_art(art);
    let mut r = Router::new().nest("/api/v1", tachyon_api::router(state));
    if let Some(dir) = web_dir {
        let index = dir.join("index.html");
        r = r.fallback_service(ServeDir::new(dir).fallback(ServeFile::new(index)));
    }
    r
}
