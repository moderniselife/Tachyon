//! A Jellyfin-compatible server API on top of the Tachyon catalog, so Jellyfin Web, Infuse,
//! Swiftfin, Findroid, Jellyfin for Android TV and Moonfin can log in, browse and play.
//! The wire shapes come from `tachyon-jellyfin-api`; the behaviour is specified in
//! `docs/jellyfin-api.md` (and its "Implemented" section).
//!
//! Mount [`router`] at the server root and run requests through [`case_insensitive`]: Jellyfin
//! matches paths case-insensitively (`/System/Info/Public`, `/system/info/public` and
//! `/Users/{id}/items` all work) while the routes here are registered in lower case.

pub mod auth;
pub mod discovery;
pub mod dto;
pub mod error;
pub mod ids;
pub mod params;
pub mod query;
mod routes;
pub mod store;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, Uri};
use axum::Router;
use tachyon_api::auth::Tokens;
use tachyon_api::MediaHooks;
use tachyon_catalog::Catalog;
use tachyon_metadata::ArtStore;
use tower::util::{MapRequest, MapRequestLayer};
use tower::Layer;

/// The version this server reports. Per `docs/jellyfin-api.md` (risk 1) it starts at a 12.x
/// string so the Kotlin SDK apps do not flag the server as outdated; change it with
/// [`JfState::with_version`] if a real app objects.
pub const DEFAULT_VERSION: &str = "12.4.0";

#[derive(Clone)]
pub struct JfState {
    pub catalog: Catalog,
    pub tokens: Tokens,
    pub hooks: Arc<dyn MediaHooks>,
    /// Artwork store (the same one `/api/v1/art` serves); without it only generated art is served.
    pub art: Option<ArtStore>,
    /// The router that serves `/stream/{source}/{path}` with exact Range semantics, called in
    /// process. Without it stream requests are answered with a 307 to the token'd stream URL.
    pub stream: Option<Router>,
    /// 32 hex characters, stable across restarts (see [`ids::server_id`]).
    pub server_id: String,
    pub server_name: String,
    pub version: String,
    /// `http://host:port` clients should use; derived from the `Host` header when unset.
    pub local_address: Option<String>,
    prefs: Arc<Mutex<HashMap<String, serde_json::Value>>>,
    /// Remote access settings (trusted proxies) and the sign-in limiter shared with the Tachyon API.
    pub remote: Arc<tachyon_api::remote::RemoteConfig>,
    pub login_limiter: Arc<tachyon_api::remote::LoginLimiter>,
}

impl JfState {
    pub fn new(
        catalog: Catalog,
        tokens: Tokens,
        hooks: Arc<dyn MediaHooks>,
        server_id: String,
        server_name: String,
    ) -> Self {
        Self {
            catalog,
            tokens,
            hooks,
            art: None,
            stream: None,
            server_id,
            server_name,
            version: DEFAULT_VERSION.to_owned(),
            local_address: None,
            prefs: Default::default(),
            remote: Default::default(),
            login_limiter: Default::default(),
        }
    }

    pub fn with_art(mut self, art: ArtStore) -> Self {
        self.art = Some(art);
        self
    }

    pub fn with_stream(mut self, stream: Router) -> Self {
        self.stream = Some(stream);
        self
    }

    /// Use the same remote settings and sign-in limiter as the Tachyon API (one lock-out for both doors).
    pub fn with_remote(
        mut self,
        remote: tachyon_api::remote::RemoteConfig,
        limiter: Arc<tachyon_api::remote::LoginLimiter>,
    ) -> Self {
        self.remote = Arc::new(remote);
        self.login_limiter = limiter;
        self
    }

    pub fn with_version(mut self, version: impl Into<String>) -> Self {
        self.version = version.into();
        self
    }

    pub fn with_local_address(mut self, addr: impl Into<String>) -> Self {
        self.local_address = Some(addr.into());
        self
    }

    pub(crate) fn pool(&self) -> &sqlx::PgPool {
        self.catalog.pool()
    }
}

/// The Jellyfin routes, registered lower case. Wrap the final service with [`case_insensitive`].
pub fn router<S>(state: JfState) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    routes::router(state)
}

/// First path segments that belong to the Jellyfin API. Anything else (`/api/v1`, `/stream`, the
/// web app's own routes) is left alone, so only Jellyfin paths are lower-cased.
pub fn is_jellyfin_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let mut seg = lower.trim_start_matches('/').split('/');
    let first = seg.next().unwrap_or("");
    let second = seg.next().unwrap_or("");
    match first {
        // The web app has its own `/library/:id`, `/search` and `/web` routes: only the exact
        // Jellyfin sub-paths are ours.
        "library" => matches!(second, "mediafolders" | "virtualfolders" | "refresh"),
        "search" => second == "hints",
        "web" => second == "configurationpages",
        "system" | "users" | "quickconnect" | "branding" | "displaypreferences" | "userviews"
        | "useritems" | "userplayeditems" | "userfavoriteitems" | "items" | "shows" | "videos"
        | "audio" | "sessions" | "playback" | "socket" | "mediasegments" | "localization"
        | "environment" | "plugins" | "devices" | "persons" | "genres" | "studios" | "artists"
        | "musicgenres" | "userimage" | "playlists" | "collections" | "livetv" => true,
        _ => false,
    }
}

/// Lower-cases the path of Jellyfin requests (the query string is left alone) so that
/// case-insensitive matching works against lower-case routes.
pub fn lowercase_jellyfin_path(req: Request<Body>) -> Request<Body> {
    if !is_jellyfin_path(req.uri().path()) {
        return req;
    }
    let (mut parts, body) = req.into_parts();
    let pq = match parts.uri.query() {
        Some(q) => format!("{}?{q}", parts.uri.path().to_ascii_lowercase()),
        None => parts.uri.path().to_ascii_lowercase(),
    };
    let mut up = parts.uri.clone().into_parts();
    up.path_and_query = pq.parse().ok().or(up.path_and_query);
    if let Ok(uri) = Uri::from_parts(up) {
        parts.uri = uri;
    }
    Request::from_parts(parts, body)
}

pub type CaseInsensitive = MapRequest<Router, fn(Request<Body>) -> Request<Body>>;

/// Wraps the final router so Jellyfin paths match case-insensitively. Serve the result with
/// `axum::ServiceExt::into_make_service_with_connect_info`.
pub fn case_insensitive(router: Router) -> CaseInsensitive {
    MapRequestLayer::new(lowercase_jellyfin_path as fn(Request<Body>) -> Request<Body>)
        .layer(router)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_classification() {
        for p in [
            "/System/Info/Public",
            "/Users/AuthenticateByName",
            "/Items/ABC/Images/Primary",
            "/UserViews",
            "/Library/MediaFolders",
            "/Search/Hints",
            "/web/ConfigurationPages",
            "/Videos/x/stream.mkv",
            "/socket",
        ] {
            assert!(is_jellyfin_path(p), "{p}");
        }
        for p in [
            "/",
            "/api/v1/home",
            "/stream/a/b",
            "/library/3",
            "/search",
            "/web/index.html",
            "/health",
            "/login",
            "/title/5",
        ] {
            assert!(!is_jellyfin_path(p), "{p}");
        }
    }

    #[test]
    fn rewrites_only_the_path() {
        let r = lowercase_jellyfin_path(
            Request::builder()
                .uri("/Items/ABC/Images/Primary?MaxWidth=300&Tag=XyZ")
                .body(Body::empty())
                .unwrap(),
        );
        assert_eq!(
            r.uri().to_string(),
            "/items/abc/images/primary?MaxWidth=300&Tag=XyZ"
        );
        let r = lowercase_jellyfin_path(
            Request::builder()
                .uri("/Stream/A/B.mkv")
                .body(Body::empty())
                .unwrap(),
        );
        assert_eq!(r.uri().path(), "/Stream/A/B.mkv");
    }
}
