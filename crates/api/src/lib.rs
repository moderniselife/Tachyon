//! Tachyon client API v1: the routes the web app and native apps use (see `docs/api.md`).
//!
//! Mount [`router`] under `/api/v1`. The server supplies a [`MediaHooks`] for the things
//! only it knows: whether a file's open index is cached, and how to build its stream URL.

pub mod accounts;
pub mod admin;
mod admin_queries;
pub mod ai;
mod analysis;
pub mod art;
pub mod auth;
pub mod automation;
pub mod backdrop;
pub mod backup;
pub mod badges;
pub mod book_requests;
pub mod canary;
pub mod categories;
pub mod chanhealth;
mod channels;
pub mod charts;
pub mod collections;
pub mod connection;
pub mod copy;
pub mod copy_cache;
pub mod course_ai;
pub mod courses;
mod crashes;
pub mod datamove;
mod discord;
pub mod discordapi;
pub mod discover;
pub mod discover_wanted;
pub mod downloads;
pub mod dto;
mod edit;
pub mod emailauth;
mod error;
pub mod fulfil;
mod history_import;
mod impressions;
mod indexers;
mod issues;
pub mod langhide;
pub mod langsig;
pub mod languages;
mod library_suggest;
pub mod linkpreview;
mod lists;
pub mod livetv;
pub mod logbuf;
pub mod lyrics;
pub mod media;
pub mod media_dto;
pub mod media_wanted;
mod missing;
pub mod music_discover;
pub mod music_requests;
pub mod newhot;
pub mod notify;
mod opensubs;
mod pairing;
pub mod parental;
mod parties;
mod people;
pub mod playback_errors;
pub mod playlist_import;
mod playsessions;
pub mod plexfriends;
pub mod plexsync;
mod preview;
mod progress;
mod queries;
mod recs_eval;
pub mod relay;
pub mod releases;
pub mod reqperm;
pub mod requests;
mod searchhealth;
pub mod seasons;
pub mod serversettings;
mod stopstream;
mod subproviders;
mod torrents;
pub mod trackers;
mod trailers;
pub mod trakt;
mod tune;
pub mod updatepoll;
mod versions;
pub mod viewers;
mod vtt_shift;
mod wanted;
pub mod whattowatch;
pub mod youtube;
mod youtube_reco;
pub use analysis::{analysis_backlog, chapters_of_file, next_film_for_markers, AnalysisBacklog};
pub use history_import::save_for_test as save_history_import_for_test;
pub use queries::probed_to_info;
pub mod ops;
pub mod remote;
pub mod sysinfo;
pub mod update;
mod workers;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{FromRef, FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};
use serde::Deserialize;
use serde_json::json;
use tachyon_catalog::{Catalog, ProfileId, TitleId};
use tachyon_metadata::{ArtError, ArtStore};
pub use tachyon_playback;
use tachyon_playback::{FetchError, PlayRequest, PlaybackService};

use dto::*;
pub use error::{ApiError, STREAM_STOPPED_DEFAULT};

/// What the API needs from the media server.
pub trait MediaHooks: Send + Sync + 'static {
    /// Whether the open index of this file is cached (playback starts in one round trip).
    fn is_ready(&self, source: &str, path: &str) -> bool;

    /// The direct-stream URL for a file, carrying the caller's token for `<video>` tags.
    fn stream_url(&self, source: &str, path: &str, token: &str) -> String {
        const SEG: &AsciiSet = &CONTROLS
            .add(b' ')
            .add(b'"')
            .add(b'#')
            .add(b'%')
            .add(b'?')
            .add(b'<')
            .add(b'>')
            .add(b'`')
            .add(b'{')
            .add(b'}');
        format!(
            "/stream/{}/{}?token={}",
            utf8_percent_encode(source, SEG),
            utf8_percent_encode(path, SEG),
            token
        )
    }

    /// (files, bytes) with a cached open index, if known.
    fn indexed(&self) -> Option<(u64, u64)> {
        None
    }

    /// Median time to first byte of recent plays, if measured.
    fn median_start_ms(&self) -> Option<u64> {
        None
    }

    /// Playback of `title` started; `upcoming` are the titles likely to be played next
    /// (the following episodes), so their files can be made ready.
    fn on_play(&self, _title: i64, _upcoming: Vec<i64>) {}

    /// Someone opened the page of `title` (the thing Play would start): make its file quick to
    /// start now, if its source is idle. Called on every page view; the implementation debounces.
    fn warm_title(&self, _title: i64) {}

    /// `(titles enriched, titles total)` by the metadata worker, if it runs.
    fn metadata_progress(&self) -> Option<(u64, u64)> {
        None
    }

    /// The transcode manager, when ffmpeg playback is set up. Without it every play is direct.
    fn playback(&self) -> Option<Arc<PlaybackService>> {
        None
    }

    /// Where trickplay sheets are kept (`<dir>/<file id>/sheet-<n>.jpg`), when generated at all.
    fn trickplay_dir(&self) -> Option<std::path::PathBuf> {
        None
    }

    /// Somebody stopped watching `title` part way, at `position_ms`: the server may prepare the
    /// picture their Continue watching card shows (a frame from there), so it is ready the next
    /// time they open Home. Called when the player says stop; must not block.
    fn on_stop(&self, _title: i64, _position_ms: i64) {}

    /// Whether a source is down right now (its circuit breaker is open): version lists put
    /// files on such sources last, ahead of the value stored once a minute.
    fn source_down(&self, _name: &str) -> bool {
        false
    }

    /// The live client of a source, for serving and reading music, photos and books.
    fn source(&self, _name: &str) -> Option<Arc<tachyon_source::Source>> {
        None
    }

    /// Where finished offline downloads (`<id>.mp4`) are kept. None: only `original` downloads work.
    fn downloads_dir(&self) -> Option<std::path::PathBuf> {
        None
    }
}

/// An open playback session.
#[derive(Debug, Clone)]
struct Session {
    profile: ProfileId,
    title: TitleId,
    duration_ms: Option<i64>,
    last_seen: Instant,
    /// Said to automations to have ended (no report for a while); a late report revives it.
    gone: bool,
    meta: admin::LiveMeta,
    /// The furthest position any report of this session gave.
    furthest_ms: i64,
    /// Since when every report has said it is paused.
    paused_since: Option<Instant>,
    /// When the session's row was last written (see [`playsessions`]).
    saved: Instant,
}

#[derive(Clone)]
pub struct ApiState {
    /// Today's date for seasonal titles; `None` is the real date (tests set it).
    pub today: Option<chrono::NaiveDate>,
    pub catalog: Catalog,
    pub tokens: auth::Tokens,
    pub hooks: Arc<dyn MediaHooks>,
    /// Artwork cache served at `GET /art/{key}`; without it the route answers 404.
    pub art: Option<ArtStore>,
    /// TMDB enrichment, for searching and re-matching; without it those routes answer 503.
    pub enricher: Option<Arc<tachyon_metadata::Enricher>>,
    sessions: Arc<Mutex<HashMap<String, Session>>>,
    /// The files people are playing, for the server's own jobs to keep out of their way.
    viewers: Arc<viewers::Viewers>,
    /// Sessions an admin stopped, so their next request says so.
    stops: Arc<stopstream::Book>,
    /// Who the running live TV and YouTube sessions belong to (for Now Playing).
    others: Arc<Mutex<HashMap<String, stopstream::Other>>>,
    /// The automation event bus (`/automation/*`).
    automation: Arc<automation::Hub>,
    admin: Arc<admin::AdminState>,
    /// Badge rules (the `badge_rules` setting), refreshed every 30 seconds.
    badges: Arc<Mutex<(Option<Instant>, Arc<badges::BadgeConfig>)>>,
    /// Live TV and DVR; the routes answer 404 without it.
    pub livetv: Option<Arc<tachyon_livetv::LiveTv>>,
    media: Arc<media::MediaState>,
    /// The bring-your-own-LLM features; their routes answer 404 without it.
    pub ai: Option<Arc<tachyon_ai::AiService>>,
    /// Remote access settings: public URL, trusted proxies, remote bitrate cap, update checks.
    pub remote: Arc<remote::RemoteConfig>,
    login_limiter: Arc<remote::LoginLimiter>,
    nonces: Arc<remote::Nonces>,
    updates: Arc<update::UpdateChecker>,
    /// The offline-downloads queue (see [`downloads::spawn_runner`]).
    pub(crate) downloads: Arc<downloads::Runner>,
    /// Friends' Plex servers (`/admin/plex/*`, playing from them); the routes answer 404 without it.
    pub friends: Option<Arc<tachyon_plexfriends::PlexFriends>>,
    /// YouTube (`/youtube/*`); the routes answer 404 without it.
    pub youtube: Option<Arc<tachyon_youtube::YouTube>>,
    /// Sends the emails (confirmations and sign-in links); the stand-in sends nothing.
    pub mailer: Arc<dyn emailauth::Mailer>,
}

impl ApiState {
    /// Makes every session's row look `by` older, for tests.
    #[doc(hidden)]
    pub fn saved_longer(&self, by: Duration) {
        for s in self.sessions.lock().expect("sessions lock").values_mut() {
            s.saved = s.saved.checked_sub(by).unwrap_or(s.saved);
        }
    }

    /// Makes every pause look `by` longer, for tests.
    #[doc(hidden)]
    pub fn paused_longer(&self, by: Duration) {
        for s in self.sessions.lock().expect("sessions lock").values_mut() {
            s.paused_since = s.paused_since.and_then(|t| t.checked_sub(by));
        }
    }

    pub fn new(catalog: Catalog, tokens: auth::Tokens, hooks: Arc<dyn MediaHooks>) -> Self {
        Self {
            today: None,
            catalog,
            tokens,
            hooks,
            art: None,
            enricher: None,
            sessions: Default::default(),
            viewers: Default::default(),
            stops: Default::default(),
            others: Default::default(),
            automation: Default::default(),
            admin: Arc::new(admin::AdminState::none()),
            badges: Default::default(),
            livetv: None,
            media: Default::default(),
            ai: None,
            remote: Default::default(),
            login_limiter: Default::default(),
            nonces: Default::default(),
            updates: Default::default(),
            downloads: Default::default(),
            friends: None,
            youtube: None,
            mailer: emailauth::default_mailer(),
        }
    }

    /// Plug in the sender of confirmation and sign-in emails.
    pub fn with_mailer(mut self, m: Arc<dyn emailauth::Mailer>) -> Self {
        self.mailer = m;
        self
    }

    /// Share the list of who plays what with the server's own jobs.
    pub fn with_viewers(mut self, v: Arc<viewers::Viewers>) -> Self {
        self.viewers = v;
        self
    }

    pub fn with_art(mut self, art: ArtStore) -> Self {
        self.art = Some(art);
        self
    }

    /// Plug in TMDB (search, fix match, artwork choice). The same enricher the worker uses.
    pub fn with_enricher(mut self, e: tachyon_metadata::Enricher) -> Self {
        self.enricher = Some(Arc::new(e));
        self
    }

    /// Plug in the server's side of the admin API (indexer, sources, tasks).
    pub fn with_admin(mut self, hooks: Arc<dyn admin::AdminHooks>) -> Self {
        self.admin = Arc::new(admin::AdminState::new(hooks));
        self
    }

    /// Plug in Live TV and the DVR (`/livetv/*`).
    pub fn with_livetv(mut self, tv: Arc<tachyon_livetv::LiveTv>) -> Self {
        self.livetv = Some(tv);
        self
    }

    /// Plug in streaming from friends' Plex servers.
    pub fn with_plex_friends(mut self, f: Arc<tachyon_plexfriends::PlexFriends>) -> Self {
        self.friends = Some(f);
        self
    }

    /// Plug in YouTube (`/youtube/*`, `/admin/youtube`).
    pub fn with_youtube(mut self, yt: Arc<tachyon_youtube::YouTube>) -> Self {
        self.youtube = Some(yt);
        self
    }

    /// Plug in the AI features (`/ai/*`, `/admin/ai/*`, recaps, AI subtitle tracks).
    pub fn with_ai(mut self, ai: Arc<tachyon_ai::AiService>) -> Self {
        self.ai = Some(ai);
        self
    }

    /// Remote access settings from the config file (`public_url`, `trusted_proxies`, ...).
    pub fn with_remote(mut self, cfg: remote::RemoteConfig) -> Self {
        self.remote = Arc::new(cfg);
        self
    }

    /// The sign-in limiter, to share with the Jellyfin-compatible API so both doors lock together.
    pub fn login_limiter(&self) -> Arc<remote::LoginLimiter> {
        self.login_limiter.clone()
    }

    /// Where to look for the latest release (tests point this at a local server).
    pub fn with_update_url(mut self, url: &str) -> Self {
        self.updates = Arc::new(update::UpdateChecker::new(url));
        self
    }

    fn q(&self) -> queries::Q<'_> {
        let badges = self.badges.lock().expect("badges lock").1.clone();
        queries::Q {
            pool: self.catalog.pool(),
            hooks: self.hooks.as_ref(),
            allowed: None,
            badges,
            max_age: None,
            hidden: None,
            friends: self.friends.clone(),
            show_hidden: false,
            tokens: &self.tokens,
        }
    }

    /// The badge rules, reloaded from the settings when the copy is over 30 seconds old.
    pub(crate) async fn badge_config(&self) -> Arc<badges::BadgeConfig> {
        let fresh = self
            .badges
            .lock()
            .expect("badges lock")
            .0
            .is_some_and(|t| t.elapsed().as_secs() < 30);
        if !fresh {
            let saved = admin::saved_setting(&self.catalog, badges::SETTING_KEY).await;
            *self.badges.lock().expect("badges lock") = (
                Some(Instant::now()),
                Arc::new(badges::BadgeConfig::from_value(saved.as_ref())),
            );
        }
        self.badges.lock().expect("badges lock").1.clone()
    }

    pub(crate) fn set_badge_config(&self, cfg: badges::BadgeConfig) {
        *self.badges.lock().expect("badges lock") = (Some(Instant::now()), Arc::new(cfg));
    }

    /// Queries as seen by this caller: titles outside the libraries they may use are hidden.
    async fn qa(&self, a: &Authed) -> Result<queries::Q<'_>, ApiError> {
        self.badge_config().await;
        let perms = admin_queries::permissions_of(self.catalog.pool(), a.user)
            .await?
            .ok_or_else(|| ApiError::unauthorized("user no longer exists"))?;
        let max_age = parental::limit_for(self.catalog.pool(), &perms, a.profile.0).await?;
        Ok(queries::Q {
            allowed: admin::allowed_libraries(&perms),
            max_age,
            hidden: categories::hidden_titles(self.catalog.pool(), a.profile.0).await?,
            show_hidden: a.show_hidden
                && (admin::is_admin(&perms) || admin::is_diagnostics(&perms)),
            ..self.q()
        })
    }
}

/// The v1 routes. Nest this under `/api/v1`.
pub fn router<S>(state: ApiState) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    let playback = state.hooks.playback();
    let stops = state.stops.clone();
    let r = Router::new()
        .merge(admin::invite_router())
        .merge(ops::public_router())
        .nest("/admin", admin::router())
        .merge(collections::router())
        .merge(connection::router())
        .merge(lists::router())
        .merge(ai::router())
        .merge(requests::router())
        .merge(notify::router())
        .merge(automation::router())
        .merge(issues::router())
        .merge(crashes::router())
        .merge(trakt::router())
        .merge(history_import::router())
        .merge(plexsync::router())
        .merge(youtube::router())
        .merge(charts::router())
        .merge(wanted::router())
        .merge(trailers::router())
        .merge(tune::router())
        .merge(parties::router())
        .merge(linkpreview::router())
        .merge(discord::router())
        .merge(updatepoll::router())
        .merge(impressions::router())
        .merge(recs_eval::router())
        .merge(music_requests::router())
        .merge(playlist_import::router())
        .merge(book_requests::router())
        .merge(plexfriends::router())
        .merge(opensubs::router())
        .merge(downloads::router())
        .merge(people::router())
        .merge(discover::router())
        .merge(categories::router())
        .merge(whattowatch::router())
        .merge(courses::router())
        .merge(newhot::router())
        .merge(missing::router())
        .merge(preview::router())
        .merge(accounts::router())
        .merge(langhide::user_router())
        .route("/auth/login", post(login))
        .route("/auth/setup", get(setup_needed).post(setup))
        .route("/auth/me", get(me))
        .merge(backdrop::router())
        .merge(parental::router())
        .merge(pairing::router())
        .merge(emailauth::router())
        .route("/home", get(home))
        .route("/libraries", get(libraries))
        .route("/libraries/:id/titles", get(library_titles))
        .route("/titles/:id", get(title_detail))
        .route("/titles/:id/children", get(children))
        .route("/titles/:id/next", get(next_up))
        .route("/titles/:id/play", post(play))
        .route("/titles/:id/warm", post(warm))
        .route("/titles/:id/markers", get(analysis::markers))
        .route("/titles/:id/trickplay", get(analysis::trickplay_manifest))
        .route("/titles/:id/frame/:file", get(analysis::title_frame))
        .route(
            "/titles/:id/trickplay/:file",
            get(analysis::trickplay_sheet),
        )
        .route(
            "/titles/:id/watched",
            post(mark_watched).delete(unmark_watched),
        )
        .route("/sessions/:id/progress", post(progress))
        .route("/sessions/:id/quality", post(session_quality))
        .route("/sessions/:id/stop", post(stop))
        .route("/search", get(search))
        .route("/status", get(status))
        .route("/art/:key", get(art_image))
        .nest("/livetv", livetv::router())
        .merge(media::routes())
        .fallback(|| async { ApiError::not_found("no such route") })
        .with_state(state);
    let r = match playback {
        Some(p) => r.merge(playback_router(p)),
        None => r,
    };
    // a stopped session's playlists, segments and subtitles answer "stream stopped"
    r.layer(axum::middleware::from_fn_with_state(
        stops,
        stopstream::refuse_stopped,
    ))
}

/// A probe result's chapters as catalog rows (for `Catalog::record_chapters`).
pub fn chapter_rows(p: &tachyon_playback::probe::ProbeResult) -> Vec<(i64, i64, Option<String>)> {
    p.chapters
        .iter()
        .map(|c| (c.start_ms, c.end_ms, c.title.clone()))
        .collect()
}

/// A probe result as catalog stream rows (for `Catalog::record_probe`).
pub fn stream_infos(p: &tachyon_playback::probe::ProbeResult) -> Vec<tachyon_catalog::StreamInfo> {
    p.streams.iter().map(queries::probed_to_info).collect()
}

/// `/hls/{session}/...` and `/subtitles/{session}/{index}.vtt`. The session id (96 random
/// bits, handed out by `POST /titles/{id}/play`) is the credential: players fetching
/// playlists, segments and `<track>` files can't all attach a token.
pub fn playback_router<S>(svc: Arc<PlaybackService>) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    let hub = svc.workers().cloned();
    let r = Router::new()
        .route("/hls/:session/:file", get(hls_file))
        .route("/hls/:session/dub/:mix/:file", get(dub_file))
        .route("/subtitles/:session/:file", get(subtitle_file))
        .route("/sessions/:session/start", get(start_stage))
        .with_state(svc);
    match hub {
        Some(h) => r.merge(workers::router(h)),
        None => r,
    }
}

pub(crate) fn fetch_err(e: FetchError) -> ApiError {
    match e {
        FetchError::NotFound => ApiError::not_found("no such session or file"),
        FetchError::SessionEnded => ApiError::session_ended(),
        FetchError::Unsupported(m) => ApiError::bad_request(&m),
        FetchError::Timeout => ApiError::timeout("ffmpeg did not produce the segment in time"),
        FetchError::Failed(m) => ApiError::bad_gateway(&m),
    }
}

#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct HlsQ {
    /// `separate`: list the original sound as an audio rendition of its own (the fallback for a
    /// player that mishandles the default entry without a URI), when the session offers a dub.
    original_audio: Option<String>,
}

/// `/hls/{session}/dub/{mix}/...`: the dubbed audio renditions (`index.m3u8`, `init.mp4`, `N.m4s`).
async fn dub_file(
    State(svc): State<Arc<PlaybackService>>,
    Path((session, mix, file)): Path<(String, String, String)>,
) -> Result<axum::response::Response, ApiError> {
    use axum::http::header;
    use axum::response::IntoResponse;
    let hook = svc
        .dub_hook()
        .filter(|_| svc.is_hls_session(&session))
        .ok_or_else(ApiError::session_ended)?
        .clone();
    let media = |body: bytes::Bytes| {
        (
            [
                (header::CONTENT_TYPE, "audio/mp4"),
                (header::CACHE_CONTROL, "private, max-age=3600"),
            ],
            body,
        )
            .into_response()
    };
    match file.as_str() {
        "index.m3u8" => Ok((
            [
                (header::CONTENT_TYPE, "application/vnd.apple.mpegurl"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            hook.playlist(&session, &mix).await.map_err(fetch_err)?,
        )
            .into_response()),
        "init.mp4" => Ok(media(hook.init(&session, &mix).await.map_err(fetch_err)?)),
        f => {
            let n: usize = f
                .strip_suffix(".m4s")
                .and_then(|n| n.parse().ok())
                .ok_or_else(|| ApiError::not_found("no such file"))?;
            Ok(media(
                hook.segment(&session, &mix, n).await.map_err(fetch_err)?,
            ))
        }
    }
}

/// `GET /sessions/:session/start`: which step of starting a play the session is at, for the
/// loading screen. Cheap enough to poll every second or two. Like the stream, the session id is
/// the credential.
async fn start_stage(
    State(svc): State<Arc<PlaybackService>>,
    Path(session): Path<String>,
) -> Result<Json<tachyon_playback::StartStage>, ApiError> {
    svc.start_stage(&session)
        .map(Json)
        .ok_or_else(ApiError::session_ended)
}

async fn hls_file(
    State(svc): State<Arc<PlaybackService>>,
    Path((session, file)): Path<(String, String)>,
    Query(q): Query<HlsQ>,
) -> Result<axum::response::Response, ApiError> {
    use axum::http::header;
    use axum::response::IntoResponse;
    let playlist = |body: String| {
        (
            [
                (header::CONTENT_TYPE, "application/vnd.apple.mpegurl"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            body,
        )
            .into_response()
    };
    let segment = |body: bytes::Bytes| {
        (
            [
                (header::CONTENT_TYPE, "video/mp4"),
                (header::CACHE_CONTROL, "private, max-age=3600"),
            ],
            body,
        )
            .into_response()
    };
    match file.as_str() {
        "master.m3u8" => Ok(playlist(
            svc.master_playlist_with(&session, q.original_audio.as_deref() == Some("separate"))
                .map_err(fetch_err)?,
        )),
        "index.m3u8" => Ok(playlist(svc.media_playlist(&session).map_err(fetch_err)?)),
        "init.mp4" => Ok(segment(
            svc.init_segment(&session).await.map_err(fetch_err)?,
        )),
        f => {
            let n: usize = f
                .strip_suffix(".m4s")
                .and_then(|n| n.parse().ok())
                .ok_or_else(|| ApiError::not_found("no such file"))?;
            Ok(segment(
                svc.media_segment(&session, n).await.map_err(fetch_err)?,
            ))
        }
    }
}

#[derive(serde::Deserialize, Default)]
struct SubtitleQ {
    /// Shows the cues this many ms later (negative: earlier), for subtitles out of step.
    #[serde(default)]
    offset: i64,
}

async fn subtitle_file(
    State(svc): State<Arc<PlaybackService>>,
    Path((session, file)): Path<(String, String)>,
    Query(q): Query<SubtitleQ>,
) -> Result<axum::response::Response, ApiError> {
    use axum::http::header;
    use axum::response::IntoResponse;
    let index: i32 = file
        .strip_suffix(".vtt")
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| ApiError::not_found("no such file"))?;
    let mut vtt = svc.subtitle_vtt(&session, index).await.map_err(fetch_err)?;
    if q.offset != 0 {
        vtt = vtt_shift::shift(&vtt, q.offset.clamp(-600_000, 600_000));
    }
    Ok((
        [
            (header::CONTENT_TYPE, "text/vtt; charset=utf-8"),
            (header::CACHE_CONTROL, "private, max-age=3600"),
        ],
        vtt,
    )
        .into_response())
}

// ---- auth -------------------------------------------------------------------------------

/// A caller with a valid token. The profile comes from `X-Tachyon-Profile` when given.
#[derive(Debug, Clone)]
pub struct Authed {
    pub user: i64,
    pub profile: ProfileId,
    pub token: String,
    /// Asked to also see titles hidden for their language (`X-Tachyon-Show-Hidden: 1`); only
    /// admins get it (see `qa`).
    pub show_hidden: bool,
    /// The sign-in session the token belongs to (None: no sessions on this server).
    pub session: Option<String>,
    /// When the token (and its session) ends, unix seconds.
    pub expires: i64,
    /// The app's time zone, minutes east of UTC (`X-Tachyon-Tz-Offset`), for "what you watch at
    /// this time of day".
    pub tz_offset: Option<i32>,
}

#[axum::async_trait]
impl<S> FromRequestParts<S> for Authed
where
    ApiState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, ApiError> {
        let state = ApiState::from_ref(state);
        let header = parts
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok());
        let token = header
            .and_then(|h| {
                h.strip_prefix("Bearer ")
                    .or_else(|| h.strip_prefix("bearer "))
            })
            .map(str::to_owned)
            .or_else(|| {
                parts.uri.query().and_then(|q| {
                    q.split('&')
                        .find_map(|kv| kv.strip_prefix("token=").map(str::to_owned))
                })
            })
            .ok_or_else(|| ApiError::unauthorized("missing token"))?;
        let claims = state
            .tokens
            .verify_live(&token, chrono::Utc::now().timestamp())
            .await
            .filter(|c| c.user >= 0)
            .ok_or_else(|| ApiError::unauthorized("invalid or expired token"))?;
        let mut profile = claims.profile;
        if let Some(p) = parts
            .headers
            .get("x-tachyon-profile")
            .and_then(|v| v.to_str().ok())
        {
            let p: i64 = p
                .parse()
                .map_err(|_| ApiError::bad_request("bad profile id"))?;
            if !state.q().profile_belongs(p, claims.user).await? {
                return Err(ApiError::forbidden("not your profile"));
            }
            if p != claims.profile && parental::has_pin(state.catalog.pool(), p).await? {
                return Err(ApiError::pin_required());
            }
            profile = p;
        }
        // A look-only account (the diagnostics account) can't change anything, except to play
        // something and stop it again, to see whether it works.
        if !matches!(
            parts.method,
            axum::http::Method::GET | axum::http::Method::HEAD | axum::http::Method::OPTIONS
        ) && !admin::read_only_may(parts.method.as_str(), parts.uri.path())
        {
            let perms = admin_queries::permissions_of(state.catalog.pool(), claims.user).await?;
            if perms.as_ref().is_some_and(admin::is_read_only) {
                return Err(ApiError::forbidden(
                    "this account can only look, not change anything",
                ));
            }
        }
        let show_hidden = parts
            .headers
            .get("x-tachyon-show-hidden")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let tz_offset = parts
            .headers
            .get("x-tachyon-tz-offset")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<i32>().ok())
            .filter(|m| (-14 * 60..=14 * 60).contains(m));
        Ok(Authed {
            user: claims.user,
            profile: ProfileId(profile),
            token,
            show_hidden,
            session: claims.sid,
            expires: claims.expires,
            tz_offset,
        })
    }
}

pub(crate) async fn issue_login(
    state: &ApiState,
    user_id: i64,
    ci: Option<&admin::ClientInfo>,
) -> Result<LoginResponse, ApiError> {
    issue_login_for(state, user_id, None, ci).await
}

/// A sign-in for `profile` of the account (its first profile when None, or when it is not theirs).
pub(crate) async fn issue_login_for(
    state: &ApiState,
    user_id: i64,
    profile: Option<i64>,
    ci: Option<&admin::ClientInfo>,
) -> Result<LoginResponse, ApiError> {
    let (user, profiles) = state.q().user_with_profiles(user_id).await?;
    let chosen = profile
        .and_then(|p| {
            profiles
                .iter()
                .find(|x| x.id.parse::<i64>().ok() == Some(p))
        })
        .or_else(|| profiles.first())
        .ok_or_else(|| ApiError::internal("user has no profiles"))?;
    let token = accounts::sign_in_token(
        state,
        user_id,
        chosen.id.parse().unwrap_or(0),
        accounts::SessionKind::Login,
        ci,
    )
    .await?;
    Ok(LoginResponse {
        token,
        user,
        profiles,
    })
}

async fn login(
    State(state): State<ApiState>,
    ci: admin::ClientInfo,
    Json(c): Json<Credentials>,
) -> Result<Json<LoginResponse>, ApiError> {
    let ip = ci.ip.clone().unwrap_or_else(|| "unknown".into());
    if let Err(wait) = state.login_limiter.check(&ip, &c.username, Instant::now()) {
        tracing::warn!(%ip, user = %c.username, wait, "sign-in locked out after repeated failures");
        return Err(ApiError::too_many_requests(
            &format!("too many failed sign-ins; try again in {wait} seconds"),
            wait,
        ));
    }
    let wrong = |state: &ApiState| {
        state
            .login_limiter
            .failure(&ip, &c.username, Instant::now());
        ApiError::unauthorized("wrong username or password")
    };
    let pool = state.catalog.pool();
    let Some((id, hash)) = state.q().user_by_name(&c.username).await? else {
        // Spend the same time as a real check so names can't be probed by timing.
        let _ = auth::verify_password(&c.password, "$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
        accounts::log_event(
            pool,
            None,
            Some(&c.username),
            "sign_in_failed",
            Some(&ci),
            Some("no such user"),
        )
        .await;
        return Err(wrong(&state));
    };
    if !auth::verify_password(&c.password, &hash) {
        accounts::log_event(
            pool,
            Some(id),
            Some(&c.username),
            "sign_in_failed",
            Some(&ci),
            Some("wrong password"),
        )
        .await;
        return Err(wrong(&state));
    }
    // Two-factor: the password alone is not enough. A missing code is not a failure; a wrong
    // one counts like a wrong password.
    if !accounts::second_factor(pool, id, c.code.as_deref()).await? {
        if c.code.as_deref().is_some_and(|x| !x.trim().is_empty()) {
            accounts::log_event(
                pool,
                Some(id),
                Some(&c.username),
                "sign_in_failed",
                Some(&ci),
                Some("wrong two-factor code"),
            )
            .await;
            state
                .login_limiter
                .failure(&ip, &c.username, Instant::now());
            return Err(ApiError::unauthorized("that code is not right"));
        }
        return Err(ApiError::two_factor_required());
    }
    state.login_limiter.success(&ip, &c.username);
    accounts::log_event(
        pool,
        Some(id),
        Some(&c.username),
        "sign_in",
        Some(&ci),
        None,
    )
    .await;
    Ok(Json(issue_login(&state, id, Some(&ci)).await?))
}

async fn setup_needed(State(state): State<ApiState>) -> Result<Json<serde_json::Value>, ApiError> {
    Ok(Json(
        serde_json::json!({ "needed": state.q().user_count().await? == 0 }),
    ))
}

/// First run only: create the admin account and its first profile.
async fn setup(
    State(state): State<ApiState>,
    ci: admin::ClientInfo,
    Json(c): Json<Credentials>,
) -> Result<Json<LoginResponse>, ApiError> {
    if state.q().user_count().await? > 0 {
        return Err(ApiError::conflict("already set up"));
    }
    let name = c.username.trim();
    if name.is_empty() || name.chars().count() > 64 {
        return Err(ApiError::bad_request(
            "username is required (64 characters at most)",
        ));
    }
    accounts::check_password(&c.password, name)?;
    let hash = auth::hash_password(&c.password).map_err(|e| ApiError::internal(&e.to_string()))?;
    // Two first-run requests at once: the lock makes the second see the first's account.
    let mut tx = state.catalog.pool().begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(7342101)")
        .execute(&mut *tx)
        .await?;
    let id: Option<i64> = sqlx::query_scalar("INSERT INTO users (name, password_hash, permissions) SELECT $1, $2, '{\"admin\": true}'::jsonb WHERE NOT EXISTS (SELECT 1 FROM users) RETURNING id")
        .bind(name)
        .bind(&hash)
        .fetch_optional(&mut *tx)
        .await?;
    tx.commit().await?;
    let id = id.ok_or_else(|| ApiError::conflict("already set up"))?;
    state
        .catalog
        .upsert_profile(tachyon_catalog::UserId(id), name)
        .await?;
    accounts::log_event(
        state.catalog.pool(),
        Some(id),
        Some(name),
        "set_up",
        Some(&ci),
        None,
    )
    .await;
    Ok(Json(issue_login(&state, id, Some(&ci)).await?))
}

async fn me(State(state): State<ApiState>, a: Authed) -> Result<Json<LoginResponse>, ApiError> {
    let (user, profiles) = state.q().user_with_profiles(a.user).await?;
    Ok(Json(LoginResponse {
        token: a.token,
        user,
        profiles,
    }))
}

// ---- browsing ---------------------------------------------------------------------------

pub(crate) fn parse_id(s: &str) -> Result<TitleId, ApiError> {
    s.parse()
        .map(TitleId)
        .map_err(|_| ApiError::not_found("no such title"))
}

/// How many of Continue watching a Home prepares for playing.
const WARM_FROM_HOME: usize = 3;

async fn home(
    State(state): State<ApiState>,
    a: Authed,
    headers: axum::http::HeaderMap,
) -> Result<Json<Home>, ApiError> {
    let q = state.qa(&a).await?;
    let mut home = q.home_at(a.profile, a.tz_offset).await?;
    // The first few in Continue watching are what is most likely played next, usually straight
    // from Home without opening a title page: prepare them the way a title page does, so Play
    // doesn't wait for the file to be read from a slow source. Repeats within ten minutes are
    // skipped by `warm_title`.
    if let Some(cont) = home.rows.iter().find(|r| r.id == "continue") {
        for card in cont.items.iter().take(WARM_FROM_HOME) {
            let id = match card {
                dto::Card::Episode(e) => parse_id(&e.card.id).ok(),
                dto::Card::Title(t) => match parse_id(&t.id) {
                    Ok(id) => q.playable_target(id, a.profile).await.ok().flatten(),
                    Err(_) => None,
                },
            };
            if let Some(id) = id {
                state.hooks.warm_title(id.0);
            }
        }
    }
    let charts = if charts::on_home(state.catalog.pool()).await {
        charts::current(&state, &a, &headers)
            .await
            .unwrap_or_default()
    } else {
        vec![]
    };
    // What's trending here that the library has, the services' own Top 10s first:
    // the billboard is the one that suits this profile best.
    let mut trending: Vec<discover::Trending> = vec![];
    for c in charts
        .iter()
        .filter(|c| c.kind != "popular")
        .chain(charts.iter().filter(|c| c.kind == "popular"))
    {
        for it in &c.items {
            if let Some(id) = it.title_id.as_deref().and_then(|t| t.parse::<i64>().ok()) {
                if !trending.iter().any(|t| t.0 == id) {
                    trending.push((id, charts::hero_label(c, it.rank), c.kind == "popular"));
                }
            }
        }
    }
    // Recommendations, like the big services: "Top picks" and "Because you watched …" follow
    // Continue watching. The full set stays on Search.
    match discover::home_recs(&q, a.profile, a.tz_offset, state.today, &trending).await {
        Ok(Some(recs)) => {
            if let Some((id, reason)) = recs.pick {
                if let Ok(d) = q.detail(TitleId(id), a.profile).await {
                    home.hero = Some(dto::Hero {
                        label: reason,
                        overview: d.overview,
                        next: d.next,
                        logo: d.logo,
                        card: d.card,
                    });
                }
            }
            let at = home
                .rows
                .iter()
                .position(|r| r.id == "continue")
                .map_or(0, |i| i + 1);
            home.rows.splice(at..at, recs.rows);
        }
        Ok(None) => {}
        Err(e) => tracing::warn!("home recommendations: {e:?}"),
    }
    // The watchlist sits right under Top picks: what you saved to watch is the next thing to look at.
    if let Some(w) = home.rows.iter().position(|r| r.id == "watchlist") {
        let row = home.rows.remove(w);
        let at = home
            .rows
            .iter()
            .position(|r| r.id == "top-picks")
            .or_else(|| home.rows.iter().position(|r| r.id == "continue"))
            .map_or(0, |i| i + 1);
        home.rows.insert(at, row);
    }
    // Categories: a row from the profile's taste, the mood tiles, "Watch in one weekend" and a few
    // more category rows, after the recommendations and before the libraries' own rows. They
    // leave out what the rows above them already show.
    {
        let at = home
            .rows
            .iter()
            .rposition(|r| {
                matches!(r.id.as_str(), "continue" | "top-picks" | "watchlist")
                    || r.id.starts_with("for-you:")
            })
            .map_or(0, |i| i + 1);
        let taken: std::collections::HashSet<i64> = home.rows[..at]
            .iter()
            .flat_map(|r| r.items.iter())
            .filter_map(|c| match c {
                dto::Card::Title(t) => t.id.parse().ok(),
                dto::Card::Episode(_) => None,
            })
            .chain(home.hero.as_ref().and_then(|h| h.card.id.parse().ok()))
            .collect();
        let kid = q.max_age.is_some_and(|m| m <= 8);
        let extras = match discover::signals(state.catalog.pool(), a.profile).await {
            Ok(sig) => categories::home_extras(&state, &a, &q, &sig, &taken, kid).await,
            Err(e) => Err(e),
        };
        match extras {
            Ok(x) => {
                home.rows.splice(at..at, x.rows);
                home.about = x.about;
                home.moods = x.moods;
                home.band = x.band;
            }
            Err(e) => tracing::warn!("home categories: {e:?}"),
        }
    }
    home.charts = charts
        .into_iter()
        .filter(|c| !c.items.is_empty())
        .filter_map(|c| serde_json::to_value(c).ok())
        .collect();
    Ok(Json(home))
}

async fn libraries(
    State(state): State<ApiState>,
    a: Authed,
) -> Result<Json<Vec<Library>>, ApiError> {
    Ok(Json(state.qa(&a).await?.libraries().await?))
}

#[derive(Deserialize)]
struct ListQuery {
    filter: Option<String>,
    sort: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
    /// Category ids, comma separated: only titles in all of them.
    categories: Option<String>,
    /// `all` (default) or `any`: a title in every picked category, or in at least one.
    r#match: Option<String>,
}

async fn library_titles(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Query(lq): Query<ListQuery>,
) -> Result<Json<Page<TitleCard>>, ApiError> {
    let lib: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such library"))?;
    let limit = lq.limit.unwrap_or(60).clamp(1, 200);
    let offset: i64 = match lq.cursor.as_deref() {
        None | Some("") => 0,
        Some(c) => c.parse().map_err(|_| ApiError::bad_request("bad cursor"))?,
    };
    let filter = queries::Filter::parse(lq.filter.as_deref())?;
    let sort = queries::Sort::parse(lq.sort.as_deref())?;
    let wanted = categories::parse_list(lq.categories.as_deref());
    let how = categories::Match::parse(lq.r#match.as_deref())?;
    let only: Option<Vec<i64>> = if wanted.is_empty() {
        None
    } else {
        Some(
            categories::titles_in(state.catalog.pool(), &wanted, how)
                .await?
                .into_iter()
                .collect(),
        )
    };
    let (items, more) = state
        .qa(&a)
        .await?
        .library_titles(lib, a.profile, filter, sort, limit, offset, only.as_deref())
        .await?;
    Ok(Json(Page {
        items,
        next_cursor: more.then(|| (offset + limit).to_string()),
    }))
}

async fn title_detail(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<TitleDetail>, ApiError> {
    Ok(Json(
        state
            .qa(&a)
            .await?
            .detail(parse_id(&id)?, a.profile)
            .await?,
    ))
}

async fn children(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Vec<Card>>, ApiError> {
    Ok(Json(
        state
            .qa(&a)
            .await?
            .children(parse_id(&id)?, a.profile)
            .await?,
    ))
}

async fn next_up(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Option<EpisodeCard>>, ApiError> {
    let id = parse_id(&id)?;
    state.qa(&a).await?.check_title(id).await?;
    let next = state.q().next_episode(id, a.profile).await?;
    Ok(Json(match next {
        Some(e) => state.q().episode_card(e, a.profile).await?,
        None => None,
    }))
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
    /// Category ids, comma separated: only titles in all of them.
    categories: Option<String>,
    /// `all` (default) or `any`: a title in every picked category, or in at least one.
    r#match: Option<String>,
}

async fn search(
    State(state): State<ApiState>,
    a: Authed,
    Query(sq): Query<SearchQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let wanted = categories::parse_list(sq.categories.as_deref());
    let how = categories::Match::parse(sq.r#match.as_deref())?;
    // narrowed by category, look further down the hits: most of the first ones won't be in it
    let hits = state
        .catalog
        .search(&sq.q, if wanted.is_empty() { 40 } else { 200 })
        .await?;
    let mut ids: Vec<i64> = hits.iter().map(|h| h.title.id.0).collect();
    // A keyword chip on a title page searches for that keyword: titles carrying it match too.
    let kw: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM titles WHERE kind IN ('movie', 'show') AND (metadata->'keywords' @> to_jsonb($1::text) OR metadata->'keywords' @> to_jsonb(lower($1::text)))
         ORDER BY added_at DESC, id DESC LIMIT 40",
    )
    .bind(sq.q.trim())
    .fetch_all(state.catalog.pool())
    .await?;
    for k in kw {
        if !ids.contains(&k) {
            ids.push(k);
        }
    }
    if !wanted.is_empty() {
        let inside = categories::titles_in(state.catalog.pool(), &wanted, how).await?;
        ids.retain(|i| inside.contains(i));
    }
    // A film that was never matched and has no file left is what remains of a misread file name
    // ("Raya and the Last Drago"): its page has nothing to play, and it can hide the real film.
    let empty: Vec<i64> = sqlx::query_scalar(
        "SELECT t.id FROM titles t WHERE t.id = ANY($1) AND t.kind = 'movie' AND t.tmdb_id IS NULL
           AND NOT EXISTS (SELECT 1 FROM files f WHERE f.title_id = t.id)",
    )
    .bind(&ids)
    .fetch_all(state.catalog.pool())
    .await?;
    ids.retain(|i| !empty.contains(i));
    ids.truncate(60);
    let q = state.qa(&a).await?;
    // Titles the profile hid by category aren't results, but they aren't lost: they come back
    // apart, for a collapsed "Hidden by you" section at the bottom of the results. Only the
    // hidden categories put a title there (a parental limit or a library limit still drops it).
    let (shown, hidden_ids) = q.visible_and_hidden(ids).await?;
    let items = q.cards(&shown, a.profile).await?;
    let hidden = q.cards(&hidden_ids, a.profile).await?;
    Ok(Json(
        serde_json::json!({ "items": items, "hidden": hidden }),
    ))
}

async fn status(State(state): State<ApiState>, _a: Authed) -> Result<Json<ServerStatus>, ApiError> {
    let mut s = state.q().status().await?;
    s.cast_app_id = cast_app_id(&state).await;
    Ok(Json(s))
}

/// The admin's registered Tachyon Chromecast receiver (`cast_app_id`), when it looks like one.
async fn cast_app_id(state: &ApiState) -> Option<String> {
    let v = admin::saved_setting(&state.catalog, "cast_app_id").await?;
    let id = v.as_str()?.trim().to_ascii_uppercase();
    (id.len() == 8 && id.chars().all(|c| c.is_ascii_hexdigit())).then_some(id)
}

#[derive(Deserialize)]
struct ArtQuery {
    w: Option<u32>,
}

/// Artwork bytes, resized to the nearest allowed width when `?w=` is given. Content addressed,
/// so the response is cacheable forever.
async fn art_image(
    State(state): State<ApiState>,
    _a: Authed,
    Path(key): Path<String>,
    Query(q): Query<ArtQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    serve_art(&state, &key, q.w, &headers).await
}

/// Artwork bytes for `key` at width `w`, with a forever cache and ETag revalidation.
pub(crate) async fn serve_art(
    state: &ApiState,
    key: &str,
    w: Option<u32>,
    headers: &HeaderMap,
) -> Result<Response, ApiError> {
    let store = state
        .art
        .as_ref()
        .ok_or_else(|| ApiError::not_found("no artwork store"))?;
    let v = match store.variant(key, w).await {
        Ok(v) => v,
        Err(ArtError::NotFound) => return Err(ApiError::not_found("no such artwork")),
        Err(e) => return Err(ApiError::internal(&e.to_string())),
    };
    let cache = (
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    let etag = HeaderValue::from_str(&v.etag).map_err(|e| ApiError::internal(&e.to_string()))?;
    let matches = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|inm| {
            inm.split(',')
                .any(|t| t.trim().trim_start_matches("W/") == v.etag || t.trim() == "*")
        });
    if matches {
        return Ok((StatusCode::NOT_MODIFIED, [cache, (header::ETAG, etag)]).into_response());
    }
    Ok((
        StatusCode::OK,
        [
            cache,
            (header::ETAG, etag),
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static(v.content_type),
            ),
        ],
        v.bytes,
    )
        .into_response())
}

// ---- playback ---------------------------------------------------------------------------

/// The web app calls this when a title page opens: the file Play would start is prepared
/// (header and end fetched together, one request pair) so pressing Play is instant.
async fn warm(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<axum::http::StatusCode, ApiError> {
    let id = parse_id(&id)?;
    // Opening a title page is a signal for Discover too.
    let _ = discover::record(state.catalog.pool(), a.profile, id.0, "view", Some("title")).await;
    if let Some(target) = state.qa(&a).await?.playable_target(id, a.profile).await? {
        state.hooks.warm_title(target.0);
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// `POST /titles/:id/play`: a failure is also written down for the admin's Playback errors page.
async fn play(
    State(state): State<ApiState>,
    a: Authed,
    ci: admin::ClientInfo,
    Path(id): Path<String>,
    body: bytes::Bytes,
) -> Result<Json<PlaySession>, ApiError> {
    let title = parse_id(&id).ok();
    let client = ci.client.clone();
    let played = play_title(State(state.clone()), a, ci, Path(id), body).await;
    if let (Err(e), Some(t)) = (&played, title) {
        playback_errors::record_title_failure(&state, t.0, &client, e).await;
    }
    played
}

/// The body is optional: without one the file is played directly (the original behaviour).
async fn play_title(
    State(state): State<ApiState>,
    a: Authed,
    ci: admin::ClientInfo,
    Path(id): Path<String>,
    body: bytes::Bytes,
) -> Result<Json<PlaySession>, ApiError> {
    let req: Option<PlayRequest> = if body.iter().all(u8::is_ascii_whitespace) {
        None
    } else {
        Some(
            serde_json::from_slice(&body)
                .map_err(|e| ApiError::bad_request(&format!("bad play request: {e}")))?,
        )
    };
    // A profile that wants a dub gets HLS (the dub is an extra audio rendition of the stream).
    let dub = match &req {
        Some(r) if r.profile.as_ref().is_some_and(|p| p.hls) => ai::dub_for(&state, &a, None).await,
        _ => None,
    };
    let req = req.map(|mut r| {
        r.force_hls = dub.is_some();
        r
    });
    // People outside the local network get the remote bitrate cap, if one is set.
    let req = if ci.lan {
        req
    } else {
        remote::cap_for_remote(req, state.remote_max_bitrate_kbps().await)
    };
    // A lower picture quality is a cap on the same decision (the lower cap of any other wins).
    let req = req.map(|mut r| {
        tachyon_playback::quality::apply(&mut r);
        r
    });
    let id = parse_id(&id)?;
    let target = state
        .qa(&a)
        .await?
        .playable_target(id, a.profile)
        .await
        .map_err(playback_errors::title_gone)?
        .ok_or_else(|| ApiError::title_missing("nothing playable"))?;
    let mut session_id = hex::encode(rand::random::<[u8; 12]>());
    let mut play = match state
        .q()
        .play_session(target, a.profile, &a.token, &session_id, req.clone())
        .await
    {
        Ok(p) => p,
        Err(e) => {
            // a slot taken on a friend's server for this try is given back
            if let Some(f) = &state.friends {
                f.release(&session_id).await;
            }
            return Err(playback_errors::title_gone(e));
        }
    };
    // "Always show subtitles": a file with none in the profile's language gets one from
    // OpenSubtitles. A few seconds' wait at most; a slower search finishes for next time.
    if let Some(lang) = opensubs::auto_language(&state, a.profile).await {
        if !opensubs::has_language(&play.subtitles, &lang) {
            let file = play.file_id.parse::<i64>().ok();
            let st = state.clone();
            let title = target.0;
            let l = lang.clone();
            let job = tokio::spawn(async move { opensubs::auto_fetch(&st, title, file, &l).await });
            if let Ok(Ok(Ok(true))) =
                tokio::time::timeout(std::time::Duration::from_secs(6), job).await
            {
                // start again so the session lists the new subtitle
                let again = hex::encode(rand::random::<[u8; 12]>());
                if let Ok(p) = state
                    .q()
                    .play_session(target, a.profile, &a.token, &again, req)
                    .await
                {
                    if let Some(pb) = state.hooks.playback() {
                        pb.stop(&session_id).await;
                    }
                    if let Some(f) = &state.friends {
                        f.release(&session_id).await;
                    }
                    session_id = again;
                    play = p;
                }
            }
        }
        // the one in their language is the one that comes on
        if let Some(t) = play
            .subtitles
            .iter()
            .position(|t| opensubs::has_language(std::slice::from_ref(t), &lang))
        {
            for (i, s) in play.subtitles.iter_mut().enumerate() {
                s.default = i == t;
            }
        }
    }
    ai::add_tracks(&state, a.profile, &session_id, &mut play).await;
    if let Some(want) = &dub {
        ai::add_dub_tracks(&state, want, &session_id, &mut play).await;
    }
    let upcoming = state.q().following_n(target, 3).await.unwrap_or_default();
    // The health canary plays real files but must not make the indexer read the next episodes too.
    if ci.client != canary::CANARY_CLIENT {
        state.hooks.on_play(target.0, upcoming);
        if let Ok(file) = play.file_id.parse::<i64>() {
            let at: Option<(String, String)> = sqlx::query_as(
                "SELECT s.name, f.path FROM files f JOIN sources s ON s.id = f.source_id WHERE f.id = $1",
            )
            .bind(file)
            .fetch_optional(state.catalog.pool())
            .await
            .unwrap_or_default();
            if let Some((source, path)) = at {
                state.viewers.started(&session_id, source, path);
            }
        }
    }
    let meta = admin::session_started(&state, &a, &ci, &session_id, target.0, &play).await;
    let session = Session {
        profile: a.profile,
        title: target,
        duration_ms: play.duration_ms,
        last_seen: Instant::now(),
        gone: false,
        meta,
        furthest_ms: 0,
        paused_since: None,
        saved: Instant::now(),
    };
    playsessions::created(&state, &session_id, &session, play.file_id.parse().ok()).await;
    let started = automation::snapshot(&session_id, &session);
    let mut replaced = Vec::new();
    let mut ended = Vec::new();
    {
        let mut sessions = state.sessions.lock().expect("sessions lock");
        sessions.retain(|_, s| s.last_seen.elapsed().as_secs() < 6 * 3600);
        // The same profile starting the same title again from the same device and address (a
        // retry, or the app restarted after a crash) replaces the old session: it isn't a second
        // stream.
        let old: Vec<String> = sessions
            .iter()
            .filter(|(_, s)| {
                s.profile == a.profile
                    && s.title == target
                    && s.meta.client == session.meta.client
                    && s.meta.ip == session.meta.ip
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in old {
            state.viewers.ended(&id);
            if let Some(s) = sessions.remove(&id) {
                if !s.gone {
                    replaced.push(automation::snapshot(&id, &s));
                }
                ended.push((id, s.meta.history, s.meta.position_ms));
            }
        }
        sessions.insert(session_id, session);
    }
    for r in replaced {
        state.automation_emit("play.stop", r, "replaced");
    }
    // A replaced session is over: stop its ffmpeg now (it kept reading from the source until the
    // idle timeout, up to ten minutes when paused) and end its history row (left open, it showed
    // as a play of 0 minutes).
    for (id, history, position_ms) in ended {
        playsessions::forget(&state, &id).await;
        if let Some(pb) = state.hooks.playback() {
            pb.stop(&id).await;
        }
        if let Some(f) = &state.friends {
            f.release(&id).await;
        }
        admin::session_progress(&state, history, position_ms).await;
    }
    state.automation_emit("play.start", started, "");
    Ok(Json(play))
}

pub(crate) async fn session_for(
    state: &ApiState,
    a: &Authed,
    id: &str,
) -> Result<Session, ApiError> {
    let known = state
        .sessions
        .lock()
        .expect("sessions lock")
        .contains_key(id);
    // one that was already playing when the server restarted
    if !known
        && playsessions::restore(state, a.profile, id)
            .await
            .is_some_and(|owner| owner != a.profile)
    {
        return Err(ApiError::forbidden("not your session"));
    }
    let mut sessions = state.sessions.lock().expect("sessions lock");
    let s = sessions
        .get_mut(id)
        .ok_or_else(|| ApiError::not_found("no such session"))?;
    if s.profile != a.profile {
        return Err(ApiError::forbidden("not your session"));
    }
    s.last_seen = Instant::now();
    Ok(s.clone())
}

/// Watched once 92% in, or within 3 minutes of the end of anything longer than 30 minutes.
fn finished(position_ms: i64, duration_ms: Option<i64>) -> bool {
    match duration_ms {
        Some(d) if d > 0 => {
            position_ms * 100 >= d * 92 || (d > 30 * 60_000 && d - position_ms <= 3 * 60_000)
        }
        _ => false,
    }
}

/// A session that never got past its first seconds (closed while loading, failed, or stopped
/// straight away) says nothing about where the viewer is: writing its 0 would wipe a resume
/// point, and would make an episode just opened the show's latest activity, which drops the
/// show from Continue watching.
const BARELY_STARTED_MS: i64 = 15_000;

fn barely_started(position_ms: i64, furthest_ms: i64) -> bool {
    position_ms.max(furthest_ms) < BARELY_STARTED_MS
}

/// Whether a session has been paused for longer than `pause_limit_minutes`.
async fn rests(state: &ApiState, s: &Session) -> bool {
    // asked every ten seconds by every paused player: the setting is only read once it can matter
    let Some(paused) = s.paused_since.map(|t| t.elapsed()) else {
        return false;
    };
    if s.gone {
        return true;
    }
    if paused < Duration::from_secs(60) {
        return false;
    }
    let limit = admin::setting(&state.catalog, "pause_limit_minutes")
        .await
        .as_u64()
        .unwrap_or(30);
    limit > 0 && paused >= Duration::from_secs(limit * 60)
}

/// Ends a session that was left paused. Its place was saved when it was paused; from here on its
/// reports count for nothing, so nobody counts as watching, updates and background work go ahead
/// and nothing is kept running for it. The player isn't told off: its next report that isn't
/// paused brings the session back (`progress`), so Play just works.
fn rest(state: &ApiState, id: &str) -> StatusCode {
    let ended = {
        let mut sessions = state.sessions.lock().expect("sessions lock");
        sessions.get_mut(id).filter(|s| !s.gone).map(|s| {
            s.gone = true;
            automation::snapshot(id, s)
        })
    };
    if let Some(snap) = ended {
        state.automation_emit("play.stop", snap, "paused");
    }
    StatusCode::NO_CONTENT
}

async fn progress(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(p): Json<Progress>,
) -> Result<StatusCode, ApiError> {
    // an admin ended this stream: say so (the message they wrote) instead of "no such session"
    if let Some(m) = state.stops.stopped(&id) {
        return Err(ApiError::stream_stopped(&m));
    }
    let s = session_for(&state, &a, &id).await?;
    if p.paused && rests(&state, &s).await {
        playsessions::touch(&state, &id).await;
        return Ok(rest(&state, &id));
    }
    if let Some(f) = &state.friends {
        f.touch(&id);
    }
    if let Some(pb) = state.hooks.playback() {
        pb.note_paused(&id, p.paused);
    }
    if !p.paused {
        state.viewers.playing(&id);
    }
    let done = finished(p.position_ms, s.duration_ms);
    if !barely_started(p.position_ms, s.furthest_ms) {
        state
            .catalog
            .set_watch_state(
                s.profile,
                s.title,
                if done { 0 } else { p.position_ms.max(0) },
                done,
            )
            .await?;
    }
    let changed = {
        let mut sessions = state.sessions.lock().expect("sessions lock");
        sessions.get_mut(&id).map(|live| {
            let (was_paused, was_gone) = (live.meta.paused, live.gone);
            live.meta.position_ms = p.position_ms.max(0);
            live.meta.paused = p.paused;
            live.paused_since = p
                .paused
                .then(|| live.paused_since.unwrap_or_else(Instant::now));
            live.furthest_ms = live.furthest_ms.max(p.position_ms);
            live.gone = false;
            (automation::snapshot(&id, live), was_paused, was_gone)
        })
    };
    if let Some((snap, was_paused, was_gone)) = changed {
        if p.paused && (!was_paused || was_gone) {
            state.automation_emit("play.pause", snap, "");
        } else if !p.paused && (was_paused || was_gone) {
            state.automation_emit("play.resume", snap, "");
        } else if state.automation_progress_due(&id) {
            state.automation_emit("play.progress", snap, "");
        }
    }
    playsessions::touch(&state, &id).await;
    admin::session_progress(&state, s.meta.history, p.position_ms).await;
    let phase = if p.paused {
        trakt::Phase::Pause
    } else {
        trakt::Phase::Start
    };
    trakt::scrobble(
        state.catalog.pool(),
        s.profile.0,
        s.title.0,
        phase,
        p.position_ms,
        s.duration_ms,
    );
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /sessions/:id/quality`: the player reports its stalls so far; the answer says whether to
/// keep the quality, step down (and to what) or go back up. Only a session that asked for `auto`
/// is ever advised; and a step down is only advised when a lower quality would help, judged from
/// the whole path (storage, converter, the player's line), not the player's line alone.
async fn session_quality(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(r): Json<QualityReport>,
) -> Result<Json<tachyon_playback::Advice>, ApiError> {
    session_for(&state, &a, &id).await?;
    let advice = state.hooks.playback().and_then(|pb| {
        pb.quality_advice(
            &id,
            r.stalls,
            r.buffering_ms,
            r.bandwidth_kbps,
            r.buffer_ahead_ms,
        )
    });
    Ok(Json(advice.unwrap_or(tachyon_playback::Advice::none())))
}

async fn stop(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(p): Json<Progress>,
) -> Result<StatusCode, ApiError> {
    // A player closing the stream an admin stopped is just cleaning up: nothing left to end.
    if state.stops.stopped(&id).is_some() {
        return Ok(StatusCode::NO_CONTENT);
    }
    let s = session_for(&state, &a, &id).await?;
    // A player torn down mid-load can say 0 on its way out: the last report is the better word.
    let p = Progress {
        position_ms: if p.position_ms <= 0 {
            s.meta.position_ms
        } else {
            p.position_ms
        },
        ..p
    };
    let done = finished(p.position_ms, s.duration_ms);
    if !barely_started(p.position_ms, s.furthest_ms) {
        state
            .catalog
            .set_watch_state(
                s.profile,
                s.title,
                if done { 0 } else { p.position_ms.max(0) },
                done,
            )
            .await?;
    }
    if !done && !barely_started(p.position_ms, s.furthest_ms) && p.position_ms > 0 {
        state.hooks.on_stop(s.title.0, p.position_ms);
    }
    state.viewers.ended(&id);
    playsessions::forget(&state, &id).await;
    let ended = state.sessions.lock().expect("sessions lock").remove(&id);
    if let Some(ended) = ended.filter(|e| !e.gone) {
        let mut snap = automation::snapshot(&id, &ended);
        snap["positionMs"] = json!(p.position_ms.max(0));
        state.automation_emit("play.stop", snap, "stopped");
    }
    if let Some(pb) = state.hooks.playback() {
        pb.stop(&id).await;
    }
    if let Some(f) = &state.friends {
        f.release(&id).await;
    }
    admin::session_progress(&state, s.meta.history, p.position_ms).await;
    trakt::scrobble(
        state.catalog.pool(),
        s.profile.0,
        s.title.0,
        trakt::Phase::Stop,
        p.position_ms,
        s.duration_ms,
    );
    Ok(StatusCode::NO_CONTENT)
}

async fn mark_watched(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state
        .qa(&a)
        .await?
        .set_watched_tree(parse_id(&id)?, a.profile, true)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn unmark_watched(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    state
        .qa(&a)
        .await?
        .set_watched_tree(parse_id(&id)?, a.profile, false)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::{barely_started, finished};

    #[test]
    fn a_session_that_never_started_does_not_overwrite_progress() {
        assert!(barely_started(0, 0), "closed while loading");
        assert!(barely_started(3_000, 2_000), "stopped after a few seconds");
        assert!(!barely_started(20_000, 0));
        // watched on, then went back to the start: that is a real position
        assert!(!barely_started(2_000, 600_000));
    }

    #[test]
    fn watched_threshold() {
        assert!(!finished(10_000, Some(1_320_000)));
        assert!(finished(1_220_000, Some(1_320_000)));
        assert!(
            finished(7_000_000, Some(7_150_000)),
            "3 min left of a 2h film"
        );
        assert!(!finished(5_000, None));
    }
}
