//! Routes for music, photos and books. Every read honours the caller's library access
//! (`Q::allowed`): an item in a hidden library is a 404.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use futures::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{FromRow, PgPool, Postgres, QueryBuilder};
use tachyon_catalog::ProfileId;
use tachyon_metadata::ArtError;

use crate::dto::{Art, Page};
use crate::error::ApiError;
use crate::media_dto::*;
use crate::{art, ApiState, Authed};

/// Shared state of the media routes.
pub struct MediaState {
    pub transcodes: Arc<tokio::sync::Semaphore>,
}

impl Default for MediaState {
    fn default() -> Self {
        Self {
            transcodes: Arc::new(tokio::sync::Semaphore::new(4)),
        }
    }
}

pub fn routes() -> Router<ApiState> {
    Router::new()
        .route("/music/artists", get(artists))
        .route("/music/artists/:id", get(artist_detail))
        .route("/music/albums", get(albums))
        .route("/music/albums/:id", get(album_detail))
        .route("/music/tracks", get(tracks))
        .route("/music/tracks/:id", get(track_detail))
        .route("/music/tracks/:id/stream", get(track_stream))
        .route("/music/tracks/:id/lyrics", get(track_lyrics))
        .route("/music/search", get(music_search))
        .route("/music/discover", get(music_discover))
        .route("/music/queue", post(music_queue))
        .route("/music/playlists", get(mpl_list).post(mpl_create))
        .route(
            "/music/playlists/:id",
            get(mpl_get).patch(mpl_update).delete(mpl_delete),
        )
        .route("/music/playlists/:id/tracks", post(mpl_add))
        .route(
            "/music/playlists/:id/tracks/:item",
            axum::routing::delete(mpl_remove),
        )
        .route("/music/playlists/:id/order", put(mpl_order))
        .route("/photos", get(photos))
        .route("/photos/months", get(photo_months))
        .route("/photos/days", get(photo_days))
        .route("/photos/folders", get(photo_folders))
        .route("/photos/:id", get(photo_detail))
        .route("/photos/:id/thumb", get(photo_thumb))
        .route("/photos/:id/image", get(photo_image))
        .route("/books", get(books))
        .route("/books/series", get(book_series))
        .route("/books/continue", get(books_continue))
        .route("/books/discover", get(books_discover))
        .route("/books/:id", get(book_detail))
        .route("/books/:id/file", get(book_file))
        .route("/books/:id/parts/:n", get(book_part))
        .route("/books/:id/pages/:n", get(book_page))
        .route(
            "/books/:id/progress",
            put(put_progress).delete(delete_progress),
        )
}

// ---- helpers --------------------------------------------------------------------------------

struct Ctx {
    pool: PgPool,
    allowed: Option<Vec<i64>>,
    profile: ProfileId,
}

async fn ctx(state: &ApiState, a: &Authed) -> Result<Ctx, ApiError> {
    let q = state.qa(a).await?;
    Ok(Ctx {
        pool: state.catalog.pool().clone(),
        allowed: q.allowed,
        profile: a.profile,
    })
}

impl Ctx {
    fn lib_ok(&self, lib: i64) -> bool {
        self.allowed.as_ref().is_none_or(|a| a.contains(&lib))
    }

    /// Pushes ` AND <col> = ANY(allowed)` and the optional library filter.
    fn scope(&self, qb: &mut QueryBuilder<'_, Postgres>, col: &str, library: Option<i64>) {
        if let Some(a) = &self.allowed {
            qb.push(format!(" AND {col} = ANY("))
                .push_bind(a.clone())
                .push(")");
        }
        if let Some(l) = library {
            qb.push(format!(" AND {col} = ")).push_bind(l);
        }
    }
}

fn pid(s: &str, what: &str) -> Result<i64, ApiError> {
    s.parse().map_err(|_| ApiError::not_found(what))
}

fn like(q: &str) -> String {
    format!(
        "%{}%",
        q.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    )
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ListQuery {
    library: Option<String>,
    q: Option<String>,
    sort: Option<String>,
    limit: Option<i64>,
    cursor: Option<String>,
    artist: Option<String>,
    genre: Option<String>,
    kind: Option<String>,
    series: Option<String>,
    author: Option<String>,
    filter: Option<String>,
    month: Option<String>,
    day: Option<String>,
    folder: Option<String>,
    deep: Option<bool>,
}

impl ListQuery {
    fn library(&self) -> Result<Option<i64>, ApiError> {
        self.library
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| s.parse().map_err(|_| ApiError::bad_request("bad library")))
            .transpose()
    }
    fn paging(&self) -> Result<(i64, i64), ApiError> {
        let limit = self.limit.unwrap_or(60).clamp(1, 200);
        let offset: i64 = match self.cursor.as_deref() {
            None | Some("") => 0,
            Some(c) => c.parse().map_err(|_| ApiError::bad_request("bad cursor"))?,
        };
        Ok((limit, offset))
    }
}

fn page<T>(mut items: Vec<T>, limit: i64, offset: i64) -> Page<T> {
    let more = items.len() as i64 > limit;
    items.truncate(limit as usize);
    Page {
        items,
        next_cursor: more.then(|| (offset + limit).to_string()),
    }
}

fn art_for(key: Option<&str>, name: &str) -> Art {
    let (bg, ink) = art::colours(name);
    Art {
        poster: key.map(|k| format!("/api/v1/art/{k}")),
        backdrop: None,
        thumb: None,
        bg: bg.into(),
        ink: ink.into(),
        backdrop_focus: None,
    }
}

fn thousands(n: i64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn duration_label(ms: i64) -> String {
    let m = ms / 60_000;
    if m >= 60 {
        format!("{}h {:02}m", m / 60, m % 60)
    } else {
        format!("{m}m")
    }
}

fn plural(n: i64, one: &str, many: &str) -> String {
    format!("{} {}", thousands(n), if n == 1 { one } else { many })
}

pub fn audio_mime(path: &str) -> &'static str {
    match tachyon_media::kinds::extension(path.rsplit('/').next().unwrap_or(path)).as_deref() {
        Some("mp3") => "audio/mpeg",
        Some("flac") => "audio/flac",
        Some("m4a") | Some("m4b") | Some("alac") => "audio/mp4",
        Some("aac") => "audio/aac",
        Some("ogg") | Some("oga") | Some("opus") => "audio/ogg",
        Some("wav") => "audio/wav",
        Some("aif") | Some("aiff") => "audio/aiff",
        Some("wma") => "audio/x-ms-wma",
        Some("mka") => "audio/x-matroska",
        Some("ape") => "audio/x-ape",
        Some("wv") => "audio/x-wavpack",
        _ => "application/octet-stream",
    }
}

fn image_mime(name: &str) -> &'static str {
    match tachyon_media::kinds::extension(name.rsplit('/').next().unwrap_or(name)).as_deref() {
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("bmp") => "image/bmp",
        Some("tif") | Some("tiff") => "image/tiff",
        Some("heic") => "image/heic",
        Some("heif") => "image/heif",
        Some("avif") => "image/avif",
        _ => "application/octet-stream",
    }
}

fn book_mime(path: &str, format: &str) -> &'static str {
    match format {
        "epub" => "application/epub+zip",
        "pdf" => "application/pdf",
        "cbz" => "application/vnd.comicbook+zip",
        "cbr" => "application/vnd.comicbook-rar",
        _ => audio_mime(path),
    }
}

fn parse_range(h: Option<&HeaderValue>, size: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(h) = h else { return Ok(None) };
    let s = h.to_str().map_err(|_| ())?;
    let spec = s.strip_prefix("bytes=").ok_or(())?;
    if spec.contains(',') {
        return Err(());
    }
    let (a, b) = spec.split_once('-').ok_or(())?;
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().map_err(|_| ())?;
        (size.saturating_sub(n), size.saturating_sub(1))
    } else {
        let start: u64 = a.parse().map_err(|_| ())?;
        let end = if b.is_empty() {
            size.saturating_sub(1)
        } else {
            b.parse::<u64>()
                .map_err(|_| ())?
                .min(size.saturating_sub(1))
        };
        (start, end)
    };
    if start > end || start >= size {
        return Err(());
    }
    Ok(Some((start, end)))
}

/// Serves a file of a source with Range support, straight from the source client.
pub(crate) async fn serve_source(
    state: &ApiState,
    source: &str,
    path: &str,
    size: i64,
    headers: &HeaderMap,
    content_type: &str,
) -> Result<Response, ApiError> {
    let src = state
        .hooks
        .source(source)
        .ok_or_else(|| ApiError::bad_gateway("source is not available"))?;
    let size = size.max(0) as u64;
    let range = parse_range(headers.get(header::RANGE), size).map_err(|_| {
        (
            StatusCode::RANGE_NOT_SATISFIABLE,
            [(header::CONTENT_RANGE, format!("bytes */{size}"))],
        )
            .into_response()
    });
    let range = match range {
        Ok(r) => r,
        Err(resp) => return Ok(resp),
    };
    let (start, end, status) = match range {
        Some((s, e)) => (s, e, StatusCode::PARTIAL_CONTENT),
        None => (0, size.saturating_sub(1), StatusCode::OK),
    };
    let mut res = Response::builder()
        .status(status)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "private, max-age=3600")
        .header(
            header::CONTENT_LENGTH,
            if size == 0 { 0 } else { end - start + 1 },
        );
    if status == StatusCode::PARTIAL_CONTENT {
        res = res.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
    }
    if size == 0 {
        return res
            .body(Body::empty())
            .map_err(|e| ApiError::internal(&e.to_string()));
    }
    let stream = src
        .stream(path, start, Some(end))
        .await
        .map_err(|e| ApiError::bad_gateway(&e.to_string()))?;
    let body = Body::from_stream(stream.map(|r| r.map_err(std::io::Error::other)));
    res.body(body)
        .map_err(|e| ApiError::internal(&e.to_string()))
}

fn immutable(headers: &HeaderMap, v: tachyon_metadata::Variant) -> Result<Response, ApiError> {
    let cache = (
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=31536000, immutable"),
    );
    let etag = HeaderValue::from_str(&v.etag).map_err(|e| ApiError::internal(&e.to_string()))?;
    let hit = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|h| h.to_str().ok())
        .is_some_and(|inm| {
            inm.split(',')
                .any(|t| t.trim().trim_start_matches("W/") == v.etag || t.trim() == "*")
        });
    if hit {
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

// ---- music ----------------------------------------------------------------------------------

#[derive(FromRow)]
struct AlbumRow {
    id: i64,
    title: String,
    year: Option<i32>,
    genre: Option<String>,
    compilation: bool,
    art_key: Option<String>,
    artist_id: i64,
    artist: String,
    tracks: i64,
    duration: i64,
}

impl AlbumRow {
    fn card(self) -> AlbumCard {
        let mut meta = Vec::new();
        if let Some(y) = self.year {
            meta.push(y.to_string());
        }
        meta.push(plural(self.tracks, "track", "tracks"));
        if self.duration > 0 {
            meta.push(duration_label(self.duration));
        }
        AlbumCard {
            id: self.id.to_string(),
            art: art_for(
                self.art_key.as_deref(),
                &format!("{} {}", self.artist, self.title),
            ),
            title: self.title,
            artist: self.artist,
            artist_id: self.artist_id.to_string(),
            year: self.year,
            genre: self.genre,
            compilation: self.compilation,
            track_count: self.tracks,
            duration_ms: self.duration,
            meta: meta.join(" · "),
        }
    }
}

const AVAILABLE_TRACK: &str = "EXISTS (SELECT 1 FROM music_tracks t JOIN files f ON f.id = t.file_id AND f.state = 'available' WHERE t.album_id = a.id)";

impl Ctx {
    async fn album_cards(&self, ids: &[i64]) -> Result<Vec<AlbumCard>, ApiError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let rows: Vec<AlbumRow> = sqlx::query_as(
            "SELECT a.id, a.title, a.year, a.genre, a.compilation, a.art_key, ar.id AS artist_id, ar.name AS artist,
                    (SELECT count(*) FROM music_tracks t JOIN files f ON f.id = t.file_id AND f.state = 'available' WHERE t.album_id = a.id) AS tracks,
                    (SELECT coalesce(sum(t.duration_ms), 0)::bigint FROM music_tracks t JOIN files f ON f.id = t.file_id AND f.state = 'available' WHERE t.album_id = a.id) AS duration
             FROM music_albums a JOIN music_artists ar ON ar.id = a.artist_id WHERE a.id = ANY($1)",
        )
        .bind(ids)
        .fetch_all(&self.pool)
        .await?;
        let mut by: std::collections::HashMap<i64, AlbumRow> =
            rows.into_iter().map(|r| (r.id, r)).collect();
        Ok(ids
            .iter()
            .filter_map(|i| by.remove(i))
            .map(AlbumRow::card)
            .collect())
    }

    async fn artist_cards(&self, ids: &[i64]) -> Result<Vec<ArtistCard>, ApiError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        #[derive(FromRow)]
        struct ArtistRow {
            id: i64,
            name: String,
            albums: i64,
            tracks: i64,
            art_key: Option<String>,
        }
        let rows: Vec<ArtistRow> = sqlx::query_as(
            "SELECT ar.id, ar.name,
                    (SELECT count(*) FROM music_albums a WHERE a.artist_id = ar.id AND AVAIL) AS albums,
                    (SELECT count(*) FROM music_tracks t JOIN files f ON f.id = t.file_id AND f.state = 'available' WHERE t.artist_id = ar.id) AS tracks,
                    coalesce(ar.art_key, (SELECT a.art_key FROM music_albums a WHERE a.artist_id = ar.id AND a.art_key IS NOT NULL ORDER BY a.year NULLS LAST, a.id LIMIT 1)) AS art_key
             FROM music_artists ar WHERE ar.id = ANY($1)"
                .replace("AVAIL", AVAILABLE_TRACK)
                .as_str(),
        )
        .bind(ids)
        .fetch_all(&self.pool)
        .await?;
        let mut by: std::collections::HashMap<i64, ArtistRow> =
            rows.into_iter().map(|r| (r.id, r)).collect();
        Ok(ids
            .iter()
            .filter_map(|i| by.remove(i))
            .map(|r| ArtistCard {
                id: r.id.to_string(),
                art: art_for(r.art_key.as_deref(), &r.name),
                meta: format!(
                    "{} · {}",
                    plural(r.albums, "album", "albums"),
                    plural(r.tracks, "track", "tracks")
                ),
                name: r.name,
                album_count: r.albums,
                track_count: r.tracks,
            })
            .collect())
    }
}

#[derive(FromRow)]
struct TrackRow {
    file_id: i64,
    title: String,
    track_artist: Option<String>,
    artist: String,
    artist_id: i64,
    album_id: i64,
    album: String,
    art_key: Option<String>,
    disc: i32,
    track: Option<i32>,
    duration_ms: Option<i64>,
    codec: Option<String>,
    bitrate_kbps: Option<i32>,
    sample_rate: Option<i32>,
    channels: Option<i32>,
    bit_depth: Option<i32>,
    year: Option<i32>,
    genre: Option<String>,
    rg_track_gain: Option<f32>,
    rg_track_peak: Option<f32>,
    rg_album_gain: Option<f32>,
    rg_album_peak: Option<f32>,
    encoder_delay: Option<i32>,
    encoder_padding: Option<i32>,
    lyrics: Option<String>,
    mbid: Option<String>,
    path: String,
}

const TRACK_COLS: &str = "t.file_id, t.title, t.track_artist, ar.name AS artist, ar.id AS artist_id, a.id AS album_id, a.title AS album, a.art_key,
    t.disc, t.track, t.duration_ms, t.codec, t.bitrate_kbps, t.sample_rate, t.channels, t.bit_depth, t.year, t.genre,
    t.rg_track_gain, t.rg_track_peak, t.rg_album_gain, t.rg_album_peak, t.encoder_delay, t.encoder_padding, t.lyrics, t.mbid, f.path";
const TRACK_FROM: &str = " FROM music_tracks t JOIN music_albums a ON a.id = t.album_id JOIN music_artists ar ON ar.id = a.artist_id
    JOIN files f ON f.id = t.file_id AND f.state = 'available' ";

impl TrackRow {
    fn dto(&self) -> TrackDto {
        TrackDto {
            id: self.file_id.to_string(),
            title: self.title.clone(),
            artist: self
                .track_artist
                .clone()
                .unwrap_or_else(|| self.artist.clone()),
            album_artist: self.artist.clone(),
            artist_id: self.artist_id.to_string(),
            album: self.album.clone(),
            album_id: self.album_id.to_string(),
            disc: self.disc,
            track: self.track,
            duration_ms: self.duration_ms,
            codec: self.codec.clone(),
            bitrate_kbps: self.bitrate_kbps,
            sample_rate: self.sample_rate,
            channels: self.channels,
            bit_depth: self.bit_depth,
            year: self.year,
            genre: self.genre.clone(),
            art: self.art_key.as_ref().map(|k| format!("/api/v1/art/{k}")),
        }
    }
    fn gain(&self) -> Option<ReplayGain> {
        let any = self.rg_track_gain.is_some() || self.rg_album_gain.is_some();
        any.then_some(ReplayGain {
            track_gain: self.rg_track_gain,
            track_peak: self.rg_track_peak,
            album_gain: self.rg_album_gain,
            album_peak: self.rg_album_peak,
        })
    }
    fn gapless(&self) -> Option<Gapless> {
        (self.encoder_delay.is_some() || self.encoder_padding.is_some()).then_some(Gapless {
            encoder_delay: self.encoder_delay,
            encoder_padding: self.encoder_padding,
            sample_rate: self.sample_rate,
        })
    }
}

impl Ctx {
    /// Tracks by file id, in the order given; hidden or missing ones are dropped.
    async fn tracks_by_ids(&self, ids: &[i64]) -> Result<Vec<TrackRow>, ApiError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut qb = QueryBuilder::<Postgres>::new(format!(
            "SELECT {TRACK_COLS}{TRACK_FROM} WHERE t.file_id = ANY("
        ));
        qb.push_bind(ids.to_vec()).push(")");
        self.scope(&mut qb, "t.library_id", None);
        let rows: Vec<TrackRow> = qb.build_query_as().fetch_all(&self.pool).await?;
        let mut by: std::collections::HashMap<i64, TrackRow> =
            rows.into_iter().map(|r| (r.file_id, r)).collect();
        Ok(ids.iter().filter_map(|i| by.remove(i)).collect())
    }
}

async fn artists(
    State(state): State<ApiState>,
    a: Authed,
    Query(lq): Query<ListQuery>,
) -> Result<Json<Page<ArtistCard>>, ApiError> {
    let c = ctx(&state, &a).await?;
    let (limit, offset) = lq.paging()?;
    let mut qb = QueryBuilder::<Postgres>::new(format!("SELECT ar.id FROM music_artists ar WHERE EXISTS (SELECT 1 FROM music_albums a WHERE a.artist_id = ar.id AND {AVAILABLE_TRACK})"));
    c.scope(&mut qb, "ar.library_id", lq.library()?);
    if let Some(q) = lq.q.as_deref().filter(|q| !q.is_empty()) {
        qb.push(" AND ar.name ILIKE ").push_bind(like(q));
    }
    qb.push(" ORDER BY ar.sort_name, ar.id LIMIT ")
        .push_bind(limit + 1)
        .push(" OFFSET ")
        .push_bind(offset);
    let ids: Vec<i64> = qb.build_query_scalar().fetch_all(&c.pool).await?;
    let more = ids.len() as i64 > limit;
    let ids: Vec<i64> = ids.into_iter().take(limit as usize).collect();
    let items = c.artist_cards(&ids).await?;
    Ok(Json(Page {
        items,
        next_cursor: more.then(|| (offset + limit).to_string()),
    }))
}

async fn artist_detail(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<ArtistDetail>, ApiError> {
    let c = ctx(&state, &a).await?;
    let id = pid(&id, "no such artist")?;
    let lib: Option<i64> = sqlx::query_scalar("SELECT library_id FROM music_artists WHERE id = $1")
        .bind(id)
        .fetch_optional(&c.pool)
        .await?;
    if !lib.is_some_and(|l| c.lib_ok(l)) {
        return Err(ApiError::not_found("no such artist"));
    }
    let artist = c
        .artist_cards(&[id])
        .await?
        .pop()
        .ok_or_else(|| ApiError::not_found("no such artist"))?;
    let ids: Vec<i64> = sqlx::query_scalar(&format!(
        "SELECT a.id FROM music_albums a WHERE a.artist_id = $1 AND {AVAILABLE_TRACK} ORDER BY a.year NULLS LAST, a.sort_title, a.id"
    ))
    .bind(id)
    .fetch_all(&c.pool)
    .await?;
    Ok(Json(ArtistDetail {
        artist,
        albums: c.album_cards(&ids).await?,
    }))
}

async fn albums(
    State(state): State<ApiState>,
    a: Authed,
    Query(lq): Query<ListQuery>,
) -> Result<Json<Page<AlbumCard>>, ApiError> {
    let c = ctx(&state, &a).await?;
    let (limit, offset) = lq.paging()?;
    let mut qb = QueryBuilder::<Postgres>::new(format!("SELECT a.id FROM music_albums a JOIN music_artists ar ON ar.id = a.artist_id WHERE {AVAILABLE_TRACK}"));
    c.scope(&mut qb, "a.library_id", lq.library()?);
    if let Some(ar) = lq.artist.as_deref().filter(|s| !s.is_empty()) {
        qb.push(" AND a.artist_id = ")
            .push_bind(pid(ar, "no such artist")?);
    }
    if let Some(g) = lq.genre.as_deref().filter(|s| !s.is_empty()) {
        qb.push(" AND a.genre ILIKE ").push_bind(like(g));
    }
    if let Some(q) = lq.q.as_deref().filter(|q| !q.is_empty()) {
        qb.push(" AND (a.title ILIKE ")
            .push_bind(like(q))
            .push(" OR ar.name ILIKE ")
            .push_bind(like(q))
            .push(")");
    }
    qb.push(match lq.sort.as_deref() {
        None | Some("title") => " ORDER BY a.sort_title, a.id",
        Some("added") => " ORDER BY a.added_at DESC, a.id DESC",
        Some("year") => " ORDER BY a.year DESC NULLS LAST, a.sort_title, a.id",
        Some("artist") => " ORDER BY ar.sort_name, a.year NULLS LAST, a.sort_title, a.id",
        _ => return Err(ApiError::bad_request("unknown sort")),
    });
    qb.push(" LIMIT ")
        .push_bind(limit + 1)
        .push(" OFFSET ")
        .push_bind(offset);
    let ids: Vec<i64> = qb.build_query_scalar().fetch_all(&c.pool).await?;
    let more = ids.len() as i64 > limit;
    let ids: Vec<i64> = ids.into_iter().take(limit as usize).collect();
    Ok(Json(Page {
        items: c.album_cards(&ids).await?,
        next_cursor: more.then(|| (offset + limit).to_string()),
    }))
}

async fn album_detail(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<AlbumDetail>, ApiError> {
    let c = ctx(&state, &a).await?;
    let id = pid(&id, "no such album")?;
    let lib: Option<i64> = sqlx::query_scalar("SELECT library_id FROM music_albums WHERE id = $1")
        .bind(id)
        .fetch_optional(&c.pool)
        .await?;
    if !lib.is_some_and(|l| c.lib_ok(l)) {
        return Err(ApiError::not_found("no such album"));
    }
    let album = c
        .album_cards(&[id])
        .await?
        .pop()
        .ok_or_else(|| ApiError::not_found("no such album"))?;
    let rows: Vec<TrackRow> = sqlx::query_as(&format!("SELECT {TRACK_COLS}{TRACK_FROM} WHERE t.album_id = $1 ORDER BY t.disc, t.track NULLS LAST, f.path"))
        .bind(id)
        .fetch_all(&c.pool)
        .await?;
    let discs = rows.iter().map(|r| r.disc).max().unwrap_or(1);
    Ok(Json(AlbumDetail {
        album,
        discs,
        tracks: rows.iter().map(TrackRow::dto).collect(),
    }))
}

async fn tracks(
    State(state): State<ApiState>,
    a: Authed,
    Query(lq): Query<ListQuery>,
) -> Result<Json<Page<TrackDto>>, ApiError> {
    let c = ctx(&state, &a).await?;
    let (limit, offset) = lq.paging()?;
    let mut qb =
        QueryBuilder::<Postgres>::new(format!("SELECT {TRACK_COLS}{TRACK_FROM} WHERE true"));
    c.scope(&mut qb, "t.library_id", lq.library()?);
    if let Some(q) = lq.q.as_deref().filter(|q| !q.is_empty()) {
        qb.push(" AND (t.title ILIKE ")
            .push_bind(like(q))
            .push(" OR a.title ILIKE ")
            .push_bind(like(q))
            .push(" OR ar.name ILIKE ")
            .push_bind(like(q))
            .push(")");
    }
    if let Some(g) = lq.genre.as_deref().filter(|s| !s.is_empty()) {
        qb.push(" AND t.genre ILIKE ").push_bind(like(g));
    }
    qb.push(" ORDER BY ar.sort_name, a.year NULLS LAST, a.sort_title, t.disc, t.track NULLS LAST, t.file_id LIMIT ").push_bind(limit + 1).push(" OFFSET ").push_bind(offset);
    let rows: Vec<TrackRow> = qb.build_query_as().fetch_all(&c.pool).await?;
    Ok(Json(page(
        rows.iter().map(TrackRow::dto).collect(),
        limit,
        offset,
    )))
}

async fn track_detail(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<TrackDetail>, ApiError> {
    let c = ctx(&state, &a).await?;
    let r = c
        .tracks_by_ids(&[pid(&id, "no such track")?])
        .await?
        .pop()
        .ok_or_else(|| ApiError::not_found("no such track"))?;
    Ok(Json(TrackDetail {
        track: r.dto(),
        lyrics: r.lyrics.clone(),
        replay_gain: r.gain(),
        gapless: r.gapless(),
        mbid: r.mbid.clone(),
        path: r.path.clone(),
    }))
}

async fn track_lyrics(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<crate::lyrics::Lyrics>, ApiError> {
    let c = ctx(&state, &a).await?;
    let r = c
        .tracks_by_ids(&[pid(&id, "no such track")?])
        .await?
        .pop()
        .ok_or_else(|| ApiError::not_found("no such track"))?;
    let source: Option<String> = sqlx::query_scalar(
        "SELECT s.name FROM files f JOIN sources s ON s.id = f.source_id WHERE f.id = $1",
    )
    .bind(r.file_id)
    .fetch_optional(&c.pool)
    .await?;
    let src = source.and_then(|s| state.hooks.source(&s));
    let artist = r.track_artist.clone().unwrap_or_else(|| r.artist.clone());
    let t = crate::lyrics::Track {
        file_id: r.file_id,
        title: &r.title,
        artist: &artist,
        album: &r.album,
        duration_ms: r.duration_ms,
    };
    let read = |p: String| {
        let src = src.clone();
        async move {
            let src = src?;
            let size = src.size(&p).await.ok()?;
            if size == 0 || size > 512 * 1024 {
                return None;
            }
            let bytes = src.read(&p, 0, size as usize).await.ok()?;
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }
    };
    Ok(Json(
        crate::lyrics::resolve(&c.pool, &t, r.lyrics.as_deref(), &r.path, read).await,
    ))
}

async fn music_search(
    State(state): State<ApiState>,
    a: Authed,
    Query(lq): Query<ListQuery>,
) -> Result<Json<MusicSearch>, ApiError> {
    let c = ctx(&state, &a).await?;
    let q = lq.q.as_deref().unwrap_or("").trim().to_string();
    if q.is_empty() {
        return Ok(Json(MusicSearch {
            artists: vec![],
            albums: vec![],
            tracks: vec![],
        }));
    }
    let lib = lq.library()?;
    let pat = like(&q);
    let mut qb =
        QueryBuilder::<Postgres>::new("SELECT ar.id FROM music_artists ar WHERE ar.name ILIKE ");
    qb.push_bind(pat.clone()).push(format!(" AND EXISTS (SELECT 1 FROM music_albums a WHERE a.artist_id = ar.id AND {AVAILABLE_TRACK})"));
    c.scope(&mut qb, "ar.library_id", lib);
    qb.push(" ORDER BY similarity(ar.name, ")
        .push_bind(q.clone())
        .push(") DESC, ar.sort_name LIMIT 12");
    let artist_ids: Vec<i64> = qb.build_query_scalar().fetch_all(&c.pool).await?;

    let mut qb = QueryBuilder::<Postgres>::new("SELECT a.id FROM music_albums a JOIN music_artists ar ON ar.id = a.artist_id WHERE (a.title ILIKE ");
    qb.push_bind(pat.clone())
        .push(format!(") AND {AVAILABLE_TRACK}"));
    c.scope(&mut qb, "a.library_id", lib);
    qb.push(" ORDER BY similarity(a.title, ")
        .push_bind(q.clone())
        .push(") DESC, a.sort_title LIMIT 24");
    let album_ids: Vec<i64> = qb.build_query_scalar().fetch_all(&c.pool).await?;

    let mut qb = QueryBuilder::<Postgres>::new(format!(
        "SELECT {TRACK_COLS}{TRACK_FROM} WHERE t.title ILIKE "
    ));
    qb.push_bind(pat);
    c.scope(&mut qb, "t.library_id", lib);
    qb.push(" ORDER BY similarity(t.title, ")
        .push_bind(q)
        .push(") DESC, t.file_id LIMIT 30");
    let rows: Vec<TrackRow> = qb.build_query_as().fetch_all(&c.pool).await?;
    Ok(Json(MusicSearch {
        artists: c.artist_cards(&artist_ids).await?,
        albums: c.album_cards(&album_ids).await?,
        tracks: rows.iter().map(TrackRow::dto).collect(),
    }))
}

/// Whether the client lists a codec it can play (an empty list means "anything").
fn client_plays(profile: &AudioProfile, codec: &str) -> bool {
    if profile.audio_codecs.is_empty() {
        return true;
    }
    let c = codec.to_ascii_lowercase();
    profile.audio_codecs.iter().any(|p| {
        let p = p.to_ascii_lowercase();
        p == c
            || (c == "pcm" && (p == "wav" || p == "pcm"))
            || (c == "vorbis" && p == "ogg")
            || (c == "mp3" && p == "mpeg")
    })
}

fn transcode_target(profile: &AudioProfile, caps_opus: bool) -> &'static str {
    let lists = |n: &str| {
        profile
            .audio_codecs
            .iter()
            .any(|p| p.eq_ignore_ascii_case(n))
    };
    if lists("opus") && caps_opus && !lists("aac") {
        "opus"
    } else {
        "aac"
    }
}

async fn music_queue(
    State(state): State<ApiState>,
    a: Authed,
    Json(req): Json<QueueRequest>,
) -> Result<Json<Queue>, ApiError> {
    let c = ctx(&state, &a).await?;
    let limit = req.limit.unwrap_or(500).clamp(1, 2000) as i64;
    let mut ids: Vec<i64> = if let Some(pl) = &req.playlist_id {
        let pl = mpl_owned(&c, pl).await?;
        sqlx::query_scalar("SELECT file_id FROM music_playlist_items WHERE playlist_id = $1 ORDER BY position, id LIMIT $2")
            .bind(pl)
            .bind(limit)
            .fetch_all(&c.pool)
            .await?
    } else if let Some(album) = &req.album_id {
        sqlx::query_scalar(&format!("SELECT t.file_id{TRACK_FROM} WHERE t.album_id = $1 ORDER BY t.disc, t.track NULLS LAST, f.path LIMIT $2"))
            .bind(pid(album, "no such album")?)
            .bind(limit)
            .fetch_all(&c.pool)
            .await?
    } else if let Some(artist) = &req.artist_id {
        sqlx::query_scalar(&format!("SELECT t.file_id{TRACK_FROM} WHERE t.artist_id = $1 ORDER BY a.year NULLS LAST, a.sort_title, a.id, t.disc, t.track NULLS LAST, f.path LIMIT $2"))
            .bind(pid(artist, "no such artist")?)
            .bind(limit)
            .fetch_all(&c.pool)
            .await?
    } else if let Some(t) = &req.track_ids {
        t.iter()
            .take(limit as usize)
            .map(|s| pid(s, "no such track"))
            .collect::<Result<_, _>>()?
    } else if let Some(lib) = &req.library_id {
        // A shuffled library queue samples the whole library, not just its first `limit` tracks.
        let order = if req.shuffle {
            "random()"
        } else {
            "ar.sort_name, a.year NULLS LAST, a.sort_title, t.disc, t.track NULLS LAST, f.path"
        };
        sqlx::query_scalar(&format!(
            "SELECT t.file_id{TRACK_FROM} WHERE t.library_id = $1 ORDER BY {order} LIMIT $2"
        ))
        .bind(pid(lib, "no such library")?)
        .bind(limit)
        .fetch_all(&c.pool)
        .await?
    } else {
        return Err(ApiError::bad_request(
            "give albumId, artistId, playlistId, trackIds or libraryId",
        ));
    };
    let mut rows = c.tracks_by_ids(&ids).await?;
    ids = rows.iter().map(|r| r.file_id).collect();
    if rows.is_empty() {
        return Ok(Json(Queue {
            items: vec![],
            index: 0,
        }));
    }
    let start = req
        .start_track_id
        .as_deref()
        .and_then(|s| s.parse::<i64>().ok());
    if req.shuffle {
        use rand::seq::SliceRandom;
        rows.shuffle(&mut rand::thread_rng());
        if let Some(s) = start {
            if let Some(p) = rows.iter().position(|r| r.file_id == s) {
                rows.swap(0, p);
            }
        }
    }
    let index = if req.shuffle {
        0
    } else {
        start
            .and_then(|s| ids.iter().position(|i| *i == s))
            .unwrap_or(0)
    };
    let profile = req.profile.unwrap_or_default();
    let svc = state.hooks.playback();
    let caps_opus = svc
        .as_ref()
        .is_some_and(|s| s.config().ffmpeg.caps.has_encoder("libopus"));
    let kbps = profile.max_bitrate_kbps.unwrap_or(160).clamp(48, 320);
    let mut items = Vec::with_capacity(rows.len());
    for (i, r) in rows.iter().enumerate() {
        let codec = r.codec.clone().unwrap_or_default();
        let transcode = svc.is_some() && !codec.is_empty() && !client_plays(&profile, &codec);
        let (url, mime, method) = if transcode {
            let target = transcode_target(&profile, caps_opus);
            (
                format!(
                    "/api/v1/music/tracks/{}/stream?codec={target}&bitrate={kbps}",
                    r.file_id
                ),
                if target == "opus" {
                    "audio/ogg; codecs=opus"
                } else {
                    "audio/mp4"
                }
                .to_string(),
                "transcode",
            )
        } else {
            (
                format!("/api/v1/music/tracks/{}/stream", r.file_id),
                audio_mime(&r.path).to_string(),
                "direct",
            )
        };
        let continues = rows.get(i + 1).is_some_and(|n| {
            n.album_id == r.album_id
                && ((n.disc == r.disc && n.track.zip(r.track).is_some_and(|(b, a)| b == a + 1))
                    || (n.disc == r.disc + 1 && n.track == Some(1)))
        }) && !req.shuffle;
        items.push(QueueItem {
            track: r.dto(),
            url,
            mime,
            method: method.into(),
            continues_to_next: continues,
            replay_gain: r.gain(),
            gapless: if transcode { None } else { r.gapless() },
        });
    }
    Ok(Json(Queue { items, index }))
}

#[derive(Deserialize)]
struct StreamQuery {
    codec: Option<String>,
    bitrate: Option<u32>,
    /// Start offset in seconds (transcoded streams cannot be range-seeked).
    start: Option<f64>,
}

async fn track_stream(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Query(sq): Query<StreamQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let c = ctx(&state, &a).await?;
    let id = pid(&id, "no such track")?;
    let row: Option<(String, String, i64, i64)> = sqlx::query_as(
        "SELECT s.name, f.path, f.size, t.library_id FROM music_tracks t
         JOIN files f ON f.id = t.file_id AND f.state = 'available' JOIN sources s ON s.id = f.source_id WHERE t.file_id = $1",
    )
    .bind(id)
    .fetch_optional(&c.pool)
    .await?;
    let Some((source, path, size, lib)) = row.filter(|r| c.lib_ok(r.3)) else {
        return Err(ApiError::not_found("no such track"));
    };
    // a track starting (not a later range of it) counts as a listen, for music picks
    let from_start = headers
        .get(axum::http::header::RANGE)
        .and_then(|v| v.to_str().ok())
        .is_none_or(|r| r.trim_start_matches("bytes=").starts_with("0-"));
    if from_start {
        let pool = c.pool.clone();
        let profile = c.profile.0;
        tokio::spawn(async move { crate::music_discover::record_play(&pool, profile, id).await });
    }
    let Some(codec) = sq.codec.as_deref().filter(|s| !s.is_empty()) else {
        return serve_source(&state, &source, &path, size, &headers, audio_mime(&path)).await;
    };
    let _ = lib;
    let svc = state.hooks.playback().ok_or_else(|| {
        ApiError::unavailable("transcoding is not set up on this server (ffmpeg)")
    })?;
    let opus = match codec {
        "opus" if svc.config().ffmpeg.caps.has_encoder("libopus") => true,
        "opus" | "aac" => false,
        _ => return Err(ApiError::bad_request("codec must be opus or aac")),
    };
    let permit = state
        .media
        .transcodes
        .clone()
        .try_acquire_owned()
        .map_err(|_| ApiError::unavailable("too many audio transcodes are running"))?;
    let kbps = sq.bitrate.unwrap_or(160).clamp(48, 320);
    let input = svc.loopback_url(&source, &path);
    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
    ];
    if let Some(s) = sq.start.filter(|s| *s > 0.0) {
        args.extend(["-ss".into(), format!("{s:.3}")]);
    }
    args.extend([
        "-i".into(),
        input,
        "-vn".into(),
        "-map".into(),
        "0:a:0".into(),
        "-map_metadata".into(),
        "-1".into(),
    ]);
    if opus {
        args.extend([
            "-c:a".into(),
            "libopus".into(),
            "-b:a".into(),
            format!("{kbps}k"),
            "-f".into(),
            "ogg".into(),
        ]);
    } else {
        args.extend([
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            format!("{kbps}k"),
            "-movflags".into(),
            "frag_keyframe+empty_moov+default_base_moof".into(),
            "-f".into(),
            "mp4".into(),
        ]);
    }
    args.push("pipe:1".into());
    let mut child = tokio::process::Command::new(&svc.config().ffmpeg.path)
        .args(&args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| ApiError::unavailable(&format!("cannot run ffmpeg: {e}")))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| ApiError::internal("no ffmpeg output"))?;
    let stream = tokio_util::io::ReaderStream::new(stdout);
    // the process dies with the response body; the permit is held until then
    let body = Body::from_stream(async_stream_hold(stream, child, permit));
    Ok((
        [
            (
                header::CONTENT_TYPE,
                if opus {
                    "audio/ogg; codecs=opus"
                } else {
                    "audio/mp4"
                },
            ),
            (header::CACHE_CONTROL, "private, no-store"),
        ],
        body,
    )
        .into_response())
}

/// Keeps the ffmpeg child and the transcode permit alive for as long as the body is read.
fn async_stream_hold(
    stream: tokio_util::io::ReaderStream<tokio::process::ChildStdout>,
    child: tokio::process::Child,
    permit: tokio::sync::OwnedSemaphorePermit,
) -> impl futures::Stream<Item = std::io::Result<bytes::Bytes>> {
    futures::stream::unfold((stream, child, permit), |(mut s, c, p)| async move {
        s.next().await.map(|item| (item, (s, c, p)))
    })
}

// ---- photos ---------------------------------------------------------------------------------

#[derive(FromRow)]
struct PhotoRow {
    file_id: i64,
    taken_at: DateTime<Utc>,
    taken_exif: bool,
    folder: String,
    camera_make: Option<String>,
    camera_model: Option<String>,
    lens: Option<String>,
    iso: Option<i32>,
    f_number: Option<f32>,
    exposure: Option<String>,
    focal_length: Option<f32>,
    latitude: Option<f64>,
    longitude: Option<f64>,
    altitude: Option<f32>,
    width: Option<i32>,
    height: Option<i32>,
    orientation: i16,
    exif: Value,
    path: String,
    size: i64,
}

const PHOTO_COLS: &str = "p.file_id, p.taken_at, p.taken_exif, p.folder, p.camera_make, p.camera_model, p.lens, p.iso, p.f_number, p.exposure,
    p.focal_length, p.latitude, p.longitude, p.altitude, p.width, p.height, p.orientation, p.exif, f.path, f.size";
const PHOTO_FROM: &str =
    " FROM photos p JOIN files f ON f.id = p.file_id AND f.state = 'available' ";

impl PhotoRow {
    fn card(&self) -> PhotoCard {
        let swap = self.orientation >= 5;
        let (w, h) = if swap {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        };
        PhotoCard {
            id: self.file_id.to_string(),
            taken_at: self
                .taken_at
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            taken_exif: self.taken_exif,
            width: w,
            height: h,
            folder: self.folder.clone(),
            name: self
                .path
                .rsplit('/')
                .next()
                .unwrap_or(&self.path)
                .to_string(),
            thumb: format!("/api/v1/photos/{}/thumb", self.file_id),
        }
    }
}

fn month_range(s: &str) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let d = NaiveDate::parse_from_str(&format!("{s}-01"), "%Y-%m-%d").ok()?;
    let next = if d.month() == 12 {
        NaiveDate::from_ymd_opt(d.year() + 1, 1, 1)?
    } else {
        NaiveDate::from_ymd_opt(d.year(), d.month() + 1, 1)?
    };
    Some((
        d.and_hms_opt(0, 0, 0)?.and_utc(),
        next.and_hms_opt(0, 0, 0)?.and_utc(),
    ))
}

fn day_range(s: &str) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let d = NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()?;
    Some((
        d.and_hms_opt(0, 0, 0)?.and_utc(),
        d.succ_opt()?.and_hms_opt(0, 0, 0)?.and_utc(),
    ))
}

fn photo_filters(
    c: &Ctx,
    qb: &mut QueryBuilder<'_, Postgres>,
    lq: &ListQuery,
) -> Result<(), ApiError> {
    c.scope(qb, "p.library_id", lq.library()?);
    let range = match (
        lq.day.as_deref().filter(|s| !s.is_empty()),
        lq.month.as_deref().filter(|s| !s.is_empty()),
    ) {
        (Some(d), _) => {
            Some(day_range(d).ok_or_else(|| ApiError::bad_request("day must be YYYY-MM-DD"))?)
        }
        (None, Some(m)) => {
            Some(month_range(m).ok_or_else(|| ApiError::bad_request("month must be YYYY-MM"))?)
        }
        _ => None,
    };
    if let Some((from, to)) = range {
        qb.push(" AND p.taken_at >= ")
            .push_bind(from)
            .push(" AND p.taken_at < ")
            .push_bind(to);
    }
    if let Some(f) = &lq.folder {
        if lq.deep.unwrap_or(false) && !f.is_empty() {
            qb.push(" AND (p.folder = ")
                .push_bind(f.clone())
                .push(" OR p.folder LIKE ")
                .push_bind(format!("{}/%", like(f).trim_matches('%')))
                .push(")");
        } else if lq.deep != Some(true) {
            qb.push(" AND p.folder = ").push_bind(f.clone());
        }
    }
    Ok(())
}

async fn photos(
    State(state): State<ApiState>,
    a: Authed,
    Query(lq): Query<ListQuery>,
) -> Result<Json<Page<PhotoCard>>, ApiError> {
    let c = ctx(&state, &a).await?;
    let (limit, offset) = lq.paging()?;
    let mut qb =
        QueryBuilder::<Postgres>::new(format!("SELECT {PHOTO_COLS}{PHOTO_FROM} WHERE true"));
    photo_filters(&c, &mut qb, &lq)?;
    qb.push(if lq.sort.as_deref() == Some("oldest") {
        " ORDER BY p.taken_at, p.file_id"
    } else {
        " ORDER BY p.taken_at DESC, p.file_id DESC"
    });
    qb.push(" LIMIT ")
        .push_bind(limit + 1)
        .push(" OFFSET ")
        .push_bind(offset);
    let rows: Vec<PhotoRow> = qb.build_query_as().fetch_all(&c.pool).await?;
    Ok(Json(page(
        rows.iter().map(PhotoRow::card).collect(),
        limit,
        offset,
    )))
}

async fn buckets(c: &Ctx, lq: &ListQuery, fmt: &str) -> Result<Vec<PhotoBucket>, ApiError> {
    let mut qb = QueryBuilder::<Postgres>::new(format!("SELECT to_char(p.taken_at AT TIME ZONE 'UTC', '{fmt}') AS k, count(*) AS n{PHOTO_FROM} WHERE true"));
    photo_filters(c, &mut qb, lq)?;
    qb.push(" GROUP BY 1 ORDER BY 1 DESC");
    let rows: Vec<(String, i64)> = qb.build_query_as().fetch_all(&c.pool).await?;
    Ok(rows
        .into_iter()
        .map(|(key, count)| PhotoBucket { key, count })
        .collect())
}

async fn photo_months(
    State(state): State<ApiState>,
    a: Authed,
    Query(lq): Query<ListQuery>,
) -> Result<Json<Vec<PhotoBucket>>, ApiError> {
    let c = ctx(&state, &a).await?;
    Ok(Json(
        buckets(
            &c,
            &ListQuery {
                month: None,
                day: None,
                ..lq
            },
            "YYYY-MM",
        )
        .await?,
    ))
}

async fn photo_days(
    State(state): State<ApiState>,
    a: Authed,
    Query(lq): Query<ListQuery>,
) -> Result<Json<Vec<PhotoBucket>>, ApiError> {
    let c = ctx(&state, &a).await?;
    Ok(Json(buckets(&c, &lq, "YYYY-MM-DD").await?))
}

async fn photo_folders(
    State(state): State<ApiState>,
    a: Authed,
    Query(lq): Query<ListQuery>,
) -> Result<Json<Vec<PhotoFolder>>, ApiError> {
    let c = ctx(&state, &a).await?;
    let mut qb = QueryBuilder::<Postgres>::new(format!(
        "SELECT p.folder, count(*), max(p.taken_at), (array_agg(p.file_id ORDER BY p.taken_at DESC, p.file_id DESC))[1]{PHOTO_FROM} WHERE true"
    ));
    c.scope(&mut qb, "p.library_id", lq.library()?);
    qb.push(" GROUP BY p.folder ORDER BY p.folder");
    let rows: Vec<(String, i64, DateTime<Utc>, i64)> =
        qb.build_query_as().fetch_all(&c.pool).await?;
    Ok(Json(
        rows.into_iter()
            .map(|(path, count, latest, cover)| PhotoFolder {
                name: if path.is_empty() {
                    "Library root".into()
                } else {
                    path.rsplit('/').next().unwrap_or(&path).to_string()
                },
                path,
                count,
                latest: latest.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                cover_id: cover.to_string(),
                cover: format!("/api/v1/photos/{cover}/thumb"),
            })
            .collect(),
    ))
}

async fn photo_row(
    c: &Ctx,
    id: &str,
) -> Result<(PhotoRow, String, Option<DateTime<Utc>>), ApiError> {
    let id = pid(id, "no such photo")?;
    let mut qb = QueryBuilder::<Postgres>::new(format!("SELECT {PHOTO_COLS}, s.name AS source, f.mtime FROM photos p JOIN files f ON f.id = p.file_id AND f.state = 'available' JOIN sources s ON s.id = f.source_id WHERE p.file_id = "));
    qb.push_bind(id);
    c.scope(&mut qb, "p.library_id", None);
    #[derive(FromRow)]
    struct PhotoJoin {
        #[sqlx(flatten)]
        p: PhotoRow,
        source: String,
        mtime: Option<DateTime<Utc>>,
    }
    let r: PhotoJoin = qb
        .build_query_as()
        .fetch_optional(&c.pool)
        .await?
        .ok_or_else(|| ApiError::not_found("no such photo"))?;
    Ok((r.p, r.source, r.mtime))
}

async fn photo_detail(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<PhotoDetail>, ApiError> {
    let c = ctx(&state, &a).await?;
    let (p, _, _) = photo_row(&c, &id).await?;
    Ok(Json(PhotoDetail {
        photo: p.card(),
        path: p.path.clone(),
        size_bytes: p.size,
        camera_make: p.camera_make.clone(),
        camera_model: p.camera_model.clone(),
        lens: p.lens.clone(),
        iso: p.iso,
        f_number: p.f_number,
        exposure: p.exposure.clone(),
        focal_length: p.focal_length,
        gps: p
            .latitude
            .zip(p.longitude)
            .map(|(latitude, longitude)| Gps {
                latitude,
                longitude,
                altitude: p.altitude,
            }),
        orientation: p.orientation,
        exif: p.exif.clone(),
        original: format!("/api/v1/photos/{}/image", p.file_id),
        large: format!("/api/v1/photos/{}/image?w=2560", p.file_id),
    }))
}

const MAX_ORIGINAL: i64 = 96 << 20;

async fn photo_thumb(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Query(q): Query<WidthQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    photo_resized(&state, &a, &id, q.w.unwrap_or(320), &headers).await
}

#[derive(Deserialize)]
struct WidthQuery {
    w: Option<u32>,
}

async fn photo_resized(
    state: &ApiState,
    a: &Authed,
    id: &str,
    w: u32,
    headers: &HeaderMap,
) -> Result<Response, ApiError> {
    let c = ctx(state, a).await?;
    let (p, source, mtime) = photo_row(&c, id).await?;
    let store = state
        .art
        .as_ref()
        .ok_or_else(|| ApiError::not_found("no artwork store"))?;
    let src = state
        .hooks
        .source(&source)
        .ok_or_else(|| ApiError::bad_gateway("source is not available"))?;
    if p.size > MAX_ORIGINAL {
        return Err(ApiError::unsupported("the photo is too large to resize"));
    }
    let cache_id = format!(
        "{}-{}-{}",
        p.file_id,
        p.size,
        mtime.map(|m| m.timestamp()).unwrap_or(0)
    );
    let (path, size) = (p.path.clone(), p.size.max(0) as usize);
    let v = store
        .photo_variant(&cache_id, w, p.orientation.clamp(1, 8) as u8, async move {
            src.read(&path, 0, size)
                .await
                .map(|b| b.to_vec())
                .map_err(|e| ArtError::Download(e.to_string()))
        })
        .await
        .map_err(|e| match e {
            ArtError::NotAnImage(_) => {
                ApiError::unsupported("this image format cannot be resized; use the original")
            }
            ArtError::Download(m) => ApiError::bad_gateway(&m),
            other => ApiError::internal(&other.to_string()),
        })?;
    immutable(headers, v)
}

async fn photo_image(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Query(q): Query<WidthQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    if let Some(w) = q.w {
        return photo_resized(&state, &a, &id, w, &headers).await;
    }
    let c = ctx(&state, &a).await?;
    let (p, source, _) = photo_row(&c, &id).await?;
    serve_source(
        &state,
        &source,
        &p.path,
        p.size,
        &headers,
        image_mime(&p.path),
    )
    .await
}

// ---- books ----------------------------------------------------------------------------------

#[derive(FromRow)]
struct BookRow {
    id: i64,
    kind: String,
    title: String,
    author: Option<String>,
    series: Option<String>,
    series_index: Option<f32>,
    format: String,
    year: Option<i32>,
    pages: Option<i32>,
    duration_ms: Option<i64>,
    art_key: Option<String>,
    description: Option<String>,
    publisher: Option<String>,
    language: Option<String>,
    isbn: Option<String>,
    percent: Option<f32>,
    finished: Option<bool>,
}

const BOOK_COLS: &str = "b.id, b.kind, b.title, b.author, b.series, b.series_index, b.format, b.year, b.pages, b.duration_ms, b.art_key,
    b.description, b.publisher, b.language, b.isbn, bp.percent, bp.finished";

fn book_from(profile: ProfileId) -> impl Fn(&mut QueryBuilder<'_, Postgres>) {
    move |qb| {
        qb.push(" FROM books b LEFT JOIN book_progress bp ON bp.book_id = b.id AND bp.profile_id = ").push_bind(profile.0).push(
            " WHERE EXISTS (SELECT 1 FROM book_files bf JOIN files f ON f.id = bf.file_id AND f.state = 'available' WHERE bf.book_id = b.id)",
        );
    }
}

impl BookRow {
    fn card(&self) -> BookCard {
        let fmt = self.format.to_uppercase();
        let meta = match (self.kind.as_str(), self.pages, self.duration_ms) {
            ("audiobook", _, Some(d)) if d > 0 => format!("{fmt} · {}", duration_label(d)),
            (_, Some(p), _) if p > 0 => {
                format!("{fmt} · {}", plural(i64::from(p), "page", "pages"))
            }
            _ => fmt,
        };
        let progress = self.percent.filter(|p| *p > 0.0);
        BookCard {
            id: self.id.to_string(),
            kind: self.kind.clone(),
            title: self.title.clone(),
            author: self.author.clone(),
            series: self.series.clone(),
            series_index: self.series_index,
            format: self.format.clone(),
            year: self.year,
            pages: self.pages,
            duration_ms: self.duration_ms,
            art: art_for(
                self.art_key.as_deref(),
                &format!("{} {}", self.author.as_deref().unwrap_or(""), self.title),
            ),
            meta,
            progress,
            finished: self.finished.unwrap_or(false),
        }
    }
}

async fn books(
    State(state): State<ApiState>,
    a: Authed,
    Query(lq): Query<ListQuery>,
) -> Result<Json<Page<BookCard>>, ApiError> {
    let c = ctx(&state, &a).await?;
    let (limit, offset) = lq.paging()?;
    let mut qb = QueryBuilder::<Postgres>::new(format!("SELECT {BOOK_COLS}"));
    book_from(c.profile)(&mut qb);
    c.scope(&mut qb, "b.library_id", lq.library()?);
    if let Some(k) = lq.kind.as_deref().filter(|s| !s.is_empty()) {
        if !["ebook", "comic", "audiobook"].contains(&k) {
            return Err(ApiError::bad_request(
                "kind must be ebook, comic or audiobook",
            ));
        }
        qb.push(" AND b.kind = ").push_bind(k.to_string());
    }
    if let Some(s) = lq.series.as_deref().filter(|s| !s.is_empty()) {
        qb.push(" AND b.series = ").push_bind(s.to_string());
    }
    if let Some(s) = lq.author.as_deref().filter(|s| !s.is_empty()) {
        qb.push(" AND b.author = ").push_bind(s.to_string());
    }
    if let Some(q) = lq.q.as_deref().filter(|q| !q.is_empty()) {
        qb.push(" AND (b.title ILIKE ")
            .push_bind(like(q))
            .push(" OR b.author ILIKE ")
            .push_bind(like(q))
            .push(" OR b.series ILIKE ")
            .push_bind(like(q))
            .push(")");
    }
    match lq.filter.as_deref() {
        None | Some("") | Some("all") => {}
        Some("reading") => {
            qb.push(" AND bp.percent > 0 AND NOT bp.finished");
        }
        Some("unread") => {
            qb.push(" AND bp.book_id IS NULL");
        }
        Some("finished") => {
            qb.push(" AND bp.finished");
        }
        Some(_) => return Err(ApiError::bad_request("unknown filter")),
    }
    qb.push(match lq.sort.as_deref() {
        None | Some("title") => " ORDER BY b.sort_title, b.id",
        Some("added") => " ORDER BY b.added_at DESC, b.id DESC",
        Some("author") => " ORDER BY lower(b.author) NULLS LAST, b.series, b.series_index NULLS LAST, b.sort_title, b.id",
        Some("series") => " ORDER BY lower(b.series) NULLS LAST, b.series_index NULLS LAST, b.sort_title, b.id",
        Some("recent") => " ORDER BY bp.updated_at DESC NULLS LAST, b.id DESC",
        _ => return Err(ApiError::bad_request("unknown sort")),
    });
    qb.push(" LIMIT ")
        .push_bind(limit + 1)
        .push(" OFFSET ")
        .push_bind(offset);
    let rows: Vec<BookRow> = qb.build_query_as().fetch_all(&c.pool).await?;
    Ok(Json(page(
        rows.iter().map(BookRow::card).collect(),
        limit,
        offset,
    )))
}

async fn books_continue(
    State(state): State<ApiState>,
    a: Authed,
    Query(lq): Query<ListQuery>,
) -> Result<Json<Vec<BookCard>>, ApiError> {
    let c = ctx(&state, &a).await?;
    let mut qb = QueryBuilder::<Postgres>::new(format!("SELECT {BOOK_COLS}"));
    book_from(c.profile)(&mut qb);
    c.scope(&mut qb, "b.library_id", lq.library()?);
    qb.push(" AND bp.percent > 0 AND NOT bp.finished ORDER BY bp.updated_at DESC LIMIT 20");
    let rows: Vec<BookRow> = qb.build_query_as().fetch_all(&c.pool).await?;
    Ok(Json(rows.iter().map(BookRow::card).collect()))
}

async fn book_series(
    State(state): State<ApiState>,
    a: Authed,
    Query(lq): Query<ListQuery>,
) -> Result<Json<Vec<SeriesCard>>, ApiError> {
    let c = ctx(&state, &a).await?;
    let mut qb = QueryBuilder::<Postgres>::new(
        "SELECT b.series, count(*), min(b.author), (array_agg(b.art_key ORDER BY b.series_index NULLS LAST, b.id) FILTER (WHERE b.art_key IS NOT NULL))[1]
         FROM books b WHERE b.series IS NOT NULL AND EXISTS (SELECT 1 FROM book_files bf JOIN files f ON f.id = bf.file_id AND f.state = 'available' WHERE bf.book_id = b.id)",
    );
    c.scope(&mut qb, "b.library_id", lq.library()?);
    if let Some(k) = lq.kind.as_deref().filter(|s| !s.is_empty()) {
        qb.push(" AND b.kind = ").push_bind(k.to_string());
    }
    qb.push(" GROUP BY b.series ORDER BY lower(b.series)");
    let rows: Vec<(String, i64, Option<String>, Option<String>)> =
        qb.build_query_as().fetch_all(&c.pool).await?;
    Ok(Json(
        rows.into_iter()
            .map(|(name, count, author, key)| SeriesCard {
                art: art_for(key.as_deref(), &name),
                name,
                count,
                author,
            })
            .collect(),
    ))
}

async fn book_row(c: &Ctx, id: &str) -> Result<BookRow, ApiError> {
    let id = pid(id, "no such book")?;
    let mut qb = QueryBuilder::<Postgres>::new(format!("SELECT {BOOK_COLS}"));
    book_from(c.profile)(&mut qb);
    qb.push(" AND b.id = ").push_bind(id);
    c.scope(&mut qb, "b.library_id", None);
    qb.build_query_as()
        .fetch_optional(&c.pool)
        .await?
        .ok_or_else(|| ApiError::not_found("no such book"))
}

#[derive(FromRow)]
struct BookFileRow {
    title: Option<String>,
    duration_ms: Option<i64>,
    start_ms: i64,
    path: String,
    size: i64,
    source: String,
}

async fn book_files(c: &Ctx, book: i64) -> Result<Vec<BookFileRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT bf.title, bf.duration_ms, bf.start_ms, f.path, f.size, s.name AS source
         FROM book_files bf JOIN files f ON f.id = bf.file_id AND f.state = 'available' JOIN sources s ON s.id = f.source_id
         WHERE bf.book_id = $1 ORDER BY bf.ord, bf.file_id",
    )
    .bind(book)
    .fetch_all(&c.pool)
    .await?)
}

async fn book_detail(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<BookDetail>, ApiError> {
    let c = ctx(&state, &a).await?;
    let r = book_row(&c, &id).await?;
    let files = book_files(&c, r.id).await?;
    let chapters: Vec<(i32, String, i64, Option<i64>)> = sqlx::query_as(
        "SELECT idx, title, start_ms, end_ms FROM book_chapters WHERE book_id = $1 ORDER BY idx",
    )
    .bind(r.id)
    .fetch_all(&c.pool)
    .await?;
    let progress: Option<(String, f32, bool, DateTime<Utc>)> =
        sqlx::query_as("SELECT position, percent, finished, updated_at FROM book_progress WHERE profile_id = $1 AND book_id = $2").bind(c.profile.0).bind(r.id).fetch_optional(&c.pool).await?;
    let first_path = files.first().map(|f| f.path.clone()).unwrap_or_default();
    let multi = r.kind == "audiobook" && files.len() > 1;
    let parts = if r.kind == "audiobook" {
        files
            .iter()
            .enumerate()
            .map(|(i, f)| PartDto {
                index: i as i32,
                title: f.title.clone(),
                duration_ms: f.duration_ms,
                start_ms: f.start_ms,
                url: format!("/api/v1/books/{}/parts/{}", r.id, i),
                mime: audio_mime(&f.path).into(),
            })
            .collect()
    } else {
        Vec::new()
    };
    let described = r
        .description
        .as_deref()
        .map(tachyon_media::richtext::describe)
        .unwrap_or_default();
    Ok(Json(BookDetail {
        book: r.card(),
        description: described.plain,
        description_rich: described.rich,
        publisher: r.publisher.clone(),
        language: r.language.clone(),
        isbn: r.isbn.clone(),
        file_url: (!multi && !files.is_empty()).then(|| format!("/api/v1/books/{}/file", r.id)),
        mime: book_mime(&first_path, &r.format).into(),
        pages_url: (r.kind == "comic" && r.format == "cbz")
            .then(|| format!("/api/v1/books/{}/pages/{{n}}", r.id)),
        chapters: chapters
            .into_iter()
            .map(|(index, title, start_ms, end_ms)| ChapterDto {
                index,
                title,
                start_ms,
                end_ms,
            })
            .collect(),
        parts,
        resume: progress.map(|(position, percent, finished, at)| BookProgress {
            position,
            percent,
            finished,
            updated_at: at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        }),
    }))
}

async fn book_file(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let c = ctx(&state, &a).await?;
    let r = book_row(&c, &id).await?;
    let f = book_files(&c, r.id)
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| ApiError::not_found("the book has no file"))?;
    serve_source(
        &state,
        &f.source,
        &f.path,
        f.size,
        &headers,
        book_mime(&f.path, &r.format),
    )
    .await
}

async fn book_part(
    State(state): State<ApiState>,
    a: Authed,
    Path((id, n)): Path<(String, usize)>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let c = ctx(&state, &a).await?;
    let r = book_row(&c, &id).await?;
    let files = book_files(&c, r.id).await?;
    let f = files
        .get(n)
        .ok_or_else(|| ApiError::not_found("no such part"))?;
    serve_source(
        &state,
        &f.source,
        &f.path,
        f.size,
        &headers,
        audio_mime(&f.path),
    )
    .await
}

async fn book_page(
    State(state): State<ApiState>,
    a: Authed,
    Path((id, n)): Path<(String, usize)>,
    Query(q): Query<WidthQuery>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let c = ctx(&state, &a).await?;
    let r = book_row(&c, &id).await?;
    if r.kind != "comic" || r.format != "cbz" {
        return Err(ApiError::unsupported("only CBZ comics have page images"));
    }
    let meta: Value = sqlx::query_scalar("SELECT meta FROM books WHERE id = $1")
        .bind(r.id)
        .fetch_one(&c.pool)
        .await?;
    let name = meta
        .get("pages")
        .and_then(Value::as_array)
        .and_then(|p| p.get(n))
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::not_found("no such page"))?
        .to_string();
    let f = book_files(&c, r.id)
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| ApiError::not_found("the book has no file"))?;
    let src: Arc<tachyon_source::Source> = state
        .hooks
        .source(&f.source)
        .ok_or_else(|| ApiError::bad_gateway("source is not available"))?;
    let (path, size, entry, handle) = (
        f.path.clone(),
        f.size.max(0) as u64,
        name.clone(),
        tokio::runtime::Handle::current(),
    );
    let load = async move {
        tokio::task::spawn_blocking(move || {
            let r = tachyon_media::RangeReader::new(
                src,
                &path,
                size,
                tachyon_media::ReadBudget::new(96 << 20),
                handle,
            );
            tachyon_media::comic::read_entry(r, &entry)
        })
        .await
        .map_err(|e| ArtError::Download(e.to_string()))?
        .map_err(|e| ArtError::Download(e.to_string()))
    };
    let cache = (
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=86400"),
    );
    match q.w {
        Some(w) => {
            let store = state
                .art
                .as_ref()
                .ok_or_else(|| ApiError::not_found("no artwork store"))?;
            let id = format!("book{}-{}-{}", r.id, f.size, name);
            let v = store
                .photo_variant(&id, w, 1, load)
                .await
                .map_err(|e| match e {
                    ArtError::NotAnImage(_) => {
                        ApiError::unsupported("this page cannot be resized; use the original")
                    }
                    ArtError::Download(m) => ApiError::bad_gateway(&m),
                    other => ApiError::internal(&other.to_string()),
                })?;
            immutable(&headers, v)
        }
        None => {
            let bytes = load
                .await
                .map_err(|e| ApiError::bad_gateway(&e.to_string()))?;
            Ok((
                [
                    cache,
                    (
                        header::CONTENT_TYPE,
                        HeaderValue::from_static(image_mime(&name)),
                    ),
                ],
                bytes,
            )
                .into_response())
        }
    }
}

async fn put_progress(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(p): Json<ProgressPut>,
) -> Result<StatusCode, ApiError> {
    let c = ctx(&state, &a).await?;
    let r = book_row(&c, &id).await?;
    let percent = if p.percent.is_finite() {
        p.percent.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let finished = p.finished.unwrap_or(percent >= 0.98);
    sqlx::query(
        "INSERT INTO book_progress (profile_id, book_id, position, percent, finished, updated_at) VALUES ($1, $2, $3, $4, $5, now())
         ON CONFLICT (profile_id, book_id) DO UPDATE SET position = EXCLUDED.position, percent = EXCLUDED.percent,
             finished = EXCLUDED.finished, updated_at = now()",
    )
    .bind(c.profile.0)
    .bind(r.id)
    .bind(p.position.chars().take(2000).collect::<String>())
    .bind(percent)
    .bind(finished)
    .execute(&c.pool)
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_progress(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let c = ctx(&state, &a).await?;
    let r = book_row(&c, &id).await?;
    sqlx::query("DELETE FROM book_progress WHERE profile_id = $1 AND book_id = $2")
        .bind(c.profile.0)
        .bind(r.id)
        .execute(&c.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- music playlists ----------------------------------------------------------------------

/// A playlist id of the caller's profile (others' answer 404).
async fn mpl_owned(c: &Ctx, id: &str) -> Result<i64, ApiError> {
    let id = pid(id, "no such playlist")?;
    let ok: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM music_playlists WHERE id = $1 AND profile_id = $2)",
    )
    .bind(id)
    .bind(c.profile.0)
    .fetch_one(&c.pool)
    .await?;
    if !ok {
        return Err(ApiError::not_found("no such playlist"));
    }
    Ok(id)
}

#[derive(sqlx::FromRow)]
struct MplRow {
    id: i64,
    name: String,
    description: Option<String>,
    updated_at: chrono::DateTime<chrono::Utc>,
}

impl Ctx {
    /// Cards for playlists, counting only tracks the caller may see.
    async fn mpl_cards(&self, rows: Vec<MplRow>) -> Result<Vec<MusicPlaylistCard>, ApiError> {
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            let ids: Vec<i64> = sqlx::query_scalar("SELECT file_id FROM music_playlist_items WHERE playlist_id = $1 ORDER BY position, id")
                .bind(r.id)
                .fetch_all(&self.pool)
                .await?;
            let tracks = self.tracks_by_ids(&ids).await?;
            let mut covers: Vec<String> = Vec::new();
            for t in &tracks {
                if let Some(k) = &t.art_key {
                    let u = format!("/api/v1/art/{k}");
                    if !covers.contains(&u) {
                        covers.push(u);
                    }
                }
                if covers.len() == 4 {
                    break;
                }
            }
            out.push(MusicPlaylistCard {
                id: r.id.to_string(),
                name: r.name,
                description: r.description,
                track_count: tracks.len() as i64,
                duration_ms: tracks.iter().filter_map(|t| t.duration_ms).sum(),
                covers,
                updated_at: r.updated_at,
            });
        }
        Ok(out)
    }
}

async fn mpl_list(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    let c = ctx(&state, &a).await?;
    let rows: Vec<MplRow> = sqlx::query_as("SELECT id, name, description, updated_at FROM music_playlists WHERE profile_id = $1 ORDER BY updated_at DESC LIMIT 500")
        .bind(c.profile.0)
        .fetch_all(&c.pool)
        .await?;
    Ok(Json(json!({ "items": c.mpl_cards(rows).await? })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MplCreate {
    name: String,
    description: Option<String>,
    #[serde(default)]
    track_ids: Vec<String>,
}

fn mpl_name(n: &str) -> Result<String, ApiError> {
    let n = n.trim();
    if n.is_empty() || n.chars().count() > 120 {
        return Err(ApiError::bad_request(
            "a playlist needs a name of 1 to 120 characters",
        ));
    }
    Ok(n.to_string())
}

/// Track ids the caller may see, in order (unknown or hidden ones are an error).
async fn mpl_tracks(c: &Ctx, ids: &[String]) -> Result<Vec<i64>, ApiError> {
    if ids.len() > 2000 {
        return Err(ApiError::bad_request("at most 2000 tracks at once"));
    }
    let ids: Vec<i64> = ids
        .iter()
        .map(|s| pid(s, "no such track"))
        .collect::<Result<_, _>>()?;
    let found = c.tracks_by_ids(&ids).await?;
    if found.len() != ids.len() {
        return Err(ApiError::not_found("no such track"));
    }
    Ok(ids)
}

async fn mpl_insert(c: &Ctx, pl: i64, ids: &[i64], at: Option<i32>) -> Result<(), ApiError> {
    let mut tx = c.pool.begin().await?;
    let len: i64 =
        sqlx::query_scalar("SELECT count(*) FROM music_playlist_items WHERE playlist_id = $1")
            .bind(pl)
            .fetch_one(&mut *tx)
            .await?;
    if len + ids.len() as i64 > 10_000 {
        return Err(ApiError::bad_request(
            "a playlist holds at most 10000 tracks",
        ));
    }
    let at = at.map(|p| p.clamp(0, len as i32)).unwrap_or(len as i32);
    // Renumber densely, leaving a gap for the new tracks.
    sqlx::query(
        "UPDATE music_playlist_items i SET position = CASE WHEN o.rn - 1 < $2 THEN o.rn - 1 ELSE o.rn - 1 + $3 END
         FROM (SELECT id, row_number() OVER (ORDER BY position, id) AS rn FROM music_playlist_items WHERE playlist_id = $1) o WHERE o.id = i.id",
    )
    .bind(pl)
    .bind(at as i64)
    .bind(ids.len() as i64)
    .execute(&mut *tx)
    .await?;
    for (k, f) in ids.iter().enumerate() {
        sqlx::query(
            "INSERT INTO music_playlist_items (playlist_id, file_id, position) VALUES ($1, $2, $3)",
        )
        .bind(pl)
        .bind(f)
        .bind(at + k as i32)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE music_playlists SET updated_at = now() WHERE id = $1")
        .bind(pl)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

async fn mpl_create(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<MplCreate>,
) -> Result<Json<MusicPlaylistDetail>, ApiError> {
    let c = ctx(&state, &a).await?;
    let name = mpl_name(&b.name)?;
    let ids = mpl_tracks(&c, &b.track_ids).await?;
    let id: i64 = sqlx::query_scalar("INSERT INTO music_playlists (profile_id, name, description) VALUES ($1, $2, $3) RETURNING id")
        .bind(c.profile.0)
        .bind(&name)
        .bind(b.description.as_deref().map(str::trim).filter(|d| !d.is_empty()))
        .fetch_one(&c.pool)
        .await?;
    if !ids.is_empty() {
        mpl_insert(&c, id, &ids, None).await?;
    }
    Ok(Json(mpl_detail(&c, id).await?))
}

async fn mpl_detail(c: &Ctx, id: i64) -> Result<MusicPlaylistDetail, ApiError> {
    let row: MplRow = sqlx::query_as(
        "SELECT id, name, description, updated_at FROM music_playlists WHERE id = $1",
    )
    .bind(id)
    .fetch_one(&c.pool)
    .await?;
    let entries: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT id, file_id FROM music_playlist_items WHERE playlist_id = $1 ORDER BY position, id",
    )
    .bind(id)
    .fetch_all(&c.pool)
    .await?;
    let ids: Vec<i64> = entries.iter().map(|e| e.1).collect();
    let tracks: std::collections::HashMap<i64, TrackDto> = c
        .tracks_by_ids(&ids)
        .await?
        .iter()
        .map(|t| (t.file_id, t.dto()))
        .collect();
    let items = entries
        .iter()
        .filter_map(|(item, f)| {
            tracks.get(f).map(|t| MusicPlaylistItem {
                item_id: item.to_string(),
                track: t.clone(),
            })
        })
        .collect();
    let card = c
        .mpl_cards(vec![row])
        .await?
        .pop()
        .expect("one row in, one card out");
    let (import_id, waiting) = crate::playlist_import::waiting_in(&c.pool, id).await?;
    Ok(MusicPlaylistDetail {
        card,
        items,
        import_id: import_id.map(|i| i.to_string()),
        waiting,
    })
}

async fn mpl_get(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<MusicPlaylistDetail>, ApiError> {
    let c = ctx(&state, &a).await?;
    let id = mpl_owned(&c, &id).await?;
    Ok(Json(mpl_detail(&c, id).await?))
}

#[derive(Deserialize)]
struct MplPatch {
    name: Option<String>,
    description: Option<String>,
}

async fn mpl_update(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<MplPatch>,
) -> Result<Json<MusicPlaylistDetail>, ApiError> {
    let c = ctx(&state, &a).await?;
    let id = mpl_owned(&c, &id).await?;
    if let Some(n) = &b.name {
        sqlx::query("UPDATE music_playlists SET name = $2, updated_at = now() WHERE id = $1")
            .bind(id)
            .bind(mpl_name(n)?)
            .execute(&c.pool)
            .await?;
    }
    if let Some(d) = &b.description {
        let d = Some(d.trim()).filter(|d| !d.is_empty());
        sqlx::query(
            "UPDATE music_playlists SET description = $2, updated_at = now() WHERE id = $1",
        )
        .bind(id)
        .bind(d)
        .execute(&c.pool)
        .await?;
    }
    Ok(Json(mpl_detail(&c, id).await?))
}

async fn mpl_delete(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let c = ctx(&state, &a).await?;
    let id = mpl_owned(&c, &id).await?;
    sqlx::query("DELETE FROM music_playlists WHERE id = $1")
        .bind(id)
        .execute(&c.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MplAdd {
    track_ids: Vec<String>,
    /// Insert before this position (0-based); default the end.
    position: Option<i32>,
}

async fn mpl_add(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<MplAdd>,
) -> Result<Json<MusicPlaylistDetail>, ApiError> {
    let c = ctx(&state, &a).await?;
    let id = mpl_owned(&c, &id).await?;
    if b.track_ids.is_empty() {
        return Err(ApiError::bad_request("give trackIds"));
    }
    let ids = mpl_tracks(&c, &b.track_ids).await?;
    mpl_insert(&c, id, &ids, b.position).await?;
    Ok(Json(mpl_detail(&c, id).await?))
}

async fn mpl_remove(
    State(state): State<ApiState>,
    a: Authed,
    Path((id, item)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let c = ctx(&state, &a).await?;
    let id = mpl_owned(&c, &id).await?;
    let item = pid(&item, "no such playlist entry")?;
    let n = sqlx::query("DELETE FROM music_playlist_items WHERE id = $1 AND playlist_id = $2")
        .bind(item)
        .bind(id)
        .execute(&c.pool)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(ApiError::not_found("no such playlist entry"));
    }
    sqlx::query("UPDATE music_playlists SET updated_at = now() WHERE id = $1")
        .bind(id)
        .execute(&c.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MplOrder {
    /// Every entry id of the playlist, in the new order.
    item_ids: Vec<String>,
}

async fn mpl_order(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<MplOrder>,
) -> Result<Json<MusicPlaylistDetail>, ApiError> {
    let c = ctx(&state, &a).await?;
    let id = mpl_owned(&c, &id).await?;
    let want: Vec<i64> = b
        .item_ids
        .iter()
        .map(|s| pid(s, "no such playlist entry"))
        .collect::<Result<_, _>>()?;
    let mut have: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM music_playlist_items WHERE playlist_id = $1")
            .bind(id)
            .fetch_all(&c.pool)
            .await?;
    let mut sorted = want.clone();
    sorted.sort_unstable();
    have.sort_unstable();
    if sorted != have {
        return Err(ApiError::bad_request(
            "itemIds must list every entry of the playlist exactly once",
        ));
    }
    let mut tx = c.pool.begin().await?;
    for (pos, item) in want.iter().enumerate() {
        sqlx::query("UPDATE music_playlist_items SET position = $2 WHERE id = $1")
            .bind(item)
            .bind(pos as i32)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE music_playlists SET updated_at = now() WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Json(mpl_detail(&c, id).await?))
}

#[derive(Deserialize)]
struct MusicDiscoverQ {
    library: Option<String>,
    genre: Option<String>,
    pick: Option<u32>,
}

/// Music picks for the profile (see `music_discover`): rows of albums, and artists like the ones
/// it plays that the library doesn't have (when music can be requested).
async fn music_discover(
    State(state): State<ApiState>,
    a: Authed,
    Query(q): Query<MusicDiscoverQ>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let c = ctx(&state, &a).await?;
    let library = q.library.as_deref().and_then(|l| l.parse::<i64>().ok());
    if library.is_some_and(|l| !c.lib_ok(l)) {
        return Err(ApiError::not_found("no such library"));
    }
    let page = crate::music_discover::picks(
        &c.pool,
        c.profile.0,
        c.allowed.as_deref(),
        library,
        q.genre.as_deref(),
        q.pick.unwrap_or(0),
    )
    .await?;
    let mut out = Vec::with_capacity(page.rows.len());
    for r in page.rows {
        let items = c.album_cards(&r.albums).await?;
        if !items.is_empty() {
            out.push(serde_json::json!({ "id": r.id, "title": r.title, "items": items }));
        }
    }
    let requests = crate::requests::fulfiller(&c.pool).await?.is_some();
    let hero = match page.pick {
        Some((id, reason)) => c
            .album_cards(&[id])
            .await?
            .into_iter()
            .next()
            .map(|item| serde_json::json!({ "item": item, "reason": reason })),
        None => None,
    };
    let empty = (page.total == 0).then(|| {
        let how = if requests {
            "Request an artist below, or add music to a music library."
        } else {
            "Add music to a music library, or an admin can turn on requests in Admin > Requests."
        };
        serde_json::json!({ "title": "No music yet", "message": how, "canRequest": requests })
    });
    // artists to request, with pictures, among the rows (apps that know `requestRows` show these
    // instead of `suggestedArtists`)
    let request_rows = if requests {
        let mut planned = vec![];
        if !page.wanted.is_empty() {
            planned.push((
                "music-request-like".to_string(),
                page.wanted_title.to_string(),
                crate::media_wanted::artist_cards(&page.wanted).await,
            ));
        }
        if !page.popular.is_empty() {
            planned.push((
                "music-request-popular".to_string(),
                "Popular this week".to_string(),
                crate::media_wanted::artist_cards(&page.popular).await,
            ));
        }
        let mut placed = crate::media_wanted::place(planned, out.len());
        crate::media_wanted::mark_requested(&c.pool, a.user, c.profile.0, &["artist"], &mut placed)
            .await;
        placed
    } else {
        vec![]
    };
    Ok(Json(serde_json::json!({
        "rows": out,
        "requestRows": request_rows,
        "suggestedArtists": if requests {
            page.wanted.into_iter().map(|(mbid, name)| serde_json::json!({ "mbid": mbid, "name": name })).collect::<Vec<_>>()
        } else {
            vec![]
        },
        "suggestedTitle": page.wanted_title,
        "genres": page.genres.into_iter().map(|(id, name)| serde_json::json!({ "id": id, "name": name })).collect::<Vec<_>>(),
        "pick": hero,
        "empty": empty,
        "canRequest": requests,
    })))
}

#[derive(Deserialize)]
struct BooksDiscoverQ {
    /// An Open Library subject (a genre chip): shows books of it to request.
    genre: Option<String>,
    pick: Option<u32>,
}

/// Book picks for the profile: more by the authors it reads or listens to, more in the series it
/// is in, recently added, and (when books can be requested) other books by those authors that the
/// library doesn't have, from Open Library.
async fn books_discover(
    State(state): State<ApiState>,
    a: Authed,
    Query(lq): Query<ListQuery>,
    Query(extra): Query<BooksDiscoverQ>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let c = ctx(&state, &a).await?;
    let library = lq.library()?;
    let kind = lq
        .kind
        .clone()
        .filter(|k| matches!(k.as_str(), "ebook" | "audiobook" | "comic"));
    let base = |qb: &mut QueryBuilder<'_, Postgres>| {
        book_from(c.profile)(qb);
        c.scope(qb, "b.library_id", library);
        if let Some(k) = &kind {
            qb.push(" AND b.kind = ").push_bind(k.clone());
        }
    };
    // the authors it has read or listened to most lately
    let authors: Vec<String> = sqlx::query_scalar(
        "SELECT b.author FROM book_progress bp JOIN books b ON b.id = bp.book_id
          WHERE bp.profile_id = $1 AND b.author IS NOT NULL AND bp.percent > 0
          GROUP BY b.author ORDER BY max(bp.updated_at) DESC LIMIT 3",
    )
    .bind(c.profile.0)
    .fetch_all(&c.pool)
    .await?;
    let mut rows = vec![];
    for author in authors.iter().take(2) {
        let mut qb = QueryBuilder::<Postgres>::new(format!("SELECT {BOOK_COLS}"));
        base(&mut qb);
        qb.push(" AND b.author = ")
            .push_bind(author.clone())
            .push(" AND (bp.percent IS NULL OR bp.percent = 0) ORDER BY b.series NULLS LAST, b.series_index NULLS LAST, b.year NULLS LAST LIMIT 15");
        let more: Vec<BookRow> = qb.build_query_as().fetch_all(&c.pool).await?;
        if !more.is_empty() {
            rows.push(json!({ "id": format!("books-author-{author}"), "title": format!("More by {author}"), "items": more.iter().map(BookRow::card).collect::<Vec<_>>() }));
        }
    }
    // the next ones in series it has started
    let mut qb = QueryBuilder::<Postgres>::new(format!("SELECT {BOOK_COLS}"));
    base(&mut qb);
    qb.push(
        " AND (bp.percent IS NULL OR bp.percent = 0) AND b.series IN (
            SELECT b2.series FROM book_progress p2 JOIN books b2 ON b2.id = p2.book_id
             WHERE p2.profile_id = ",
    )
    .push_bind(c.profile.0)
    .push(" AND b2.series IS NOT NULL AND p2.percent > 0) ORDER BY b.series, b.series_index NULLS LAST LIMIT 15");
    let next: Vec<BookRow> = qb.build_query_as().fetch_all(&c.pool).await?;
    if !next.is_empty() {
        rows.push(json!({ "id": "books-series", "title": "Next in your series", "items": next.iter().map(BookRow::card).collect::<Vec<_>>() }));
    }
    let mut qb = QueryBuilder::<Postgres>::new(format!("SELECT {BOOK_COLS}"));
    base(&mut qb);
    qb.push(" ORDER BY b.added_at DESC, b.id DESC LIMIT 15");
    let added: Vec<BookRow> = qb.build_query_as().fetch_all(&c.pool).await?;
    let mut shown: Vec<BookRow> = vec![];
    // books in progress
    let mut qb = QueryBuilder::<Postgres>::new(format!("SELECT {BOOK_COLS}"));
    base(&mut qb);
    qb.push(" AND bp.percent > 0 AND bp.percent < 95 AND COALESCE(bp.finished, false) = false ORDER BY bp.updated_at DESC LIMIT 15");
    let unfinished: Vec<BookRow> = qb.build_query_as().fetch_all(&c.pool).await?;
    if !unfinished.is_empty() {
        rows.insert(0, json!({ "id": "books-unfinished", "title": "Pick up where you left off", "items": unfinished.iter().map(BookRow::card).collect::<Vec<_>>() }));
    }
    if !added.is_empty() {
        rows.push(json!({ "id": "books-added", "title": "Recently added", "items": added.iter().map(BookRow::card).collect::<Vec<_>>() }));
    }
    // the first book of series it hasn't started
    let mut qb = QueryBuilder::<Postgres>::new(format!("SELECT {BOOK_COLS}"));
    base(&mut qb);
    qb.push(
        " AND b.series IS NOT NULL AND (bp.percent IS NULL OR bp.percent = 0)
          AND (SELECT count(*) FROM books s WHERE s.series = b.series AND s.library_id = b.library_id) >= 2
          AND NOT EXISTS (SELECT 1 FROM books s WHERE s.series = b.series AND s.series_index < b.series_index)
          AND b.series NOT IN (SELECT b2.series FROM book_progress p2 JOIN books b2 ON b2.id = p2.book_id WHERE p2.profile_id = ",
    )
    .push_bind(c.profile.0)
    .push(" AND b2.series IS NOT NULL AND p2.percent > 0) ORDER BY md5(b.id::text || current_date::text) LIMIT 15");
    let starts: Vec<BookRow> = qb.build_query_as().fetch_all(&c.pool).await?;
    if starts.len() >= 2 {
        rows.push(json!({ "id": "books-series-start", "title": "Start a series", "items": starts.iter().map(BookRow::card).collect::<Vec<_>>() }));
    }
    // short listens and quick reads
    let mut qb = QueryBuilder::<Postgres>::new(format!("SELECT {BOOK_COLS}"));
    base(&mut qb);
    qb.push(" AND (bp.percent IS NULL OR bp.percent = 0) AND ((b.kind = 'audiobook' AND b.duration_ms > 0 AND b.duration_ms < 21600000) OR (b.kind = 'ebook' AND b.pages > 0 AND b.pages < 250)) ORDER BY md5(b.id::text || current_date::text) LIMIT 15");
    let short: Vec<BookRow> = qb.build_query_as().fetch_all(&c.pool).await?;
    if short.len() >= 3 {
        let title = match kind.as_deref() {
            Some("audiobook") => "Short listens",
            Some("ebook") => "Quick reads",
            _ => "Short listens and quick reads",
        };
        rows.push(json!({ "id": "books-short", "title": title, "items": short.iter().map(BookRow::card).collect::<Vec<_>>() }));
    }
    // something from the shelf, a different pick each day
    let mut qb = QueryBuilder::<Postgres>::new(format!("SELECT {BOOK_COLS}"));
    base(&mut qb);
    qb.push(" AND (bp.percent IS NULL OR bp.percent = 0) ORDER BY md5(b.id::text || current_date::text) LIMIT 15");
    let shelf: Vec<BookRow> = qb.build_query_as().fetch_all(&c.pool).await?;
    if shelf.len() >= 4 {
        rows.push(json!({ "id": "books-shelf", "title": "From your shelves", "items": shelf.iter().map(BookRow::card).collect::<Vec<_>>() }));
    }
    // the hero: something half-read, else a recent book with a cover
    let mut qb = QueryBuilder::<Postgres>::new(format!("SELECT {BOOK_COLS}"));
    base(&mut qb);
    qb.push(" AND b.art_key IS NOT NULL AND (bp.percent IS NULL OR bp.percent < 95) ORDER BY (bp.percent > 0) DESC NULLS LAST, md5(b.id::text || current_date::text || ")
        .push_bind(extra.pick.unwrap_or(0).to_string())
        .push(") LIMIT 1");
    shown.extend(qb.build_query_as::<BookRow>().fetch_all(&c.pool).await?);
    let hero = shown.first().map(|b| {
        let why = if b.percent.unwrap_or(0.0) > 0.0 {
            "You're partway through"
        } else {
            "From your library"
        };
        json!({ "item": b.card(), "reason": why })
    });
    // the whole library's size for this form, for an empty page
    let mut qb = QueryBuilder::<Postgres>::new("SELECT count(*)");
    base(&mut qb);
    let total: i64 = qb.build_query_scalar().fetch_one(&c.pool).await?;

    // other books to request
    let requests = crate::requests::fulfiller(&c.pool).await?.is_some();
    let mut suggested = vec![];
    let mut suggested_title = "More by authors you read".to_string();
    let genres: Vec<serde_json::Value> = if requests {
        crate::book_requests::SUBJECTS
            .iter()
            .map(|(id, name)| json!({ "id": id, "name": name }))
            .collect()
    } else {
        vec![]
    };
    if requests {
        if let Some(g) = extra.genre.as_deref().filter(|g| !g.is_empty()) {
            suggested = crate::book_requests::by_subject(&c.pool, g).await;
            let name = crate::book_requests::SUBJECTS
                .iter()
                .find(|s| s.0 == g)
                .map_or(g, |s| s.1);
            suggested_title = format!("{name} to request");
            rows.clear();
        } else if let Some(author) = authors.first() {
            suggested = crate::book_requests::by_author(&c.pool, author).await;
        }
        if suggested.is_empty() && extra.genre.is_none() {
            suggested = crate::book_requests::trending(&c.pool).await;
            suggested_title = "Trending to request".to_string();
        }
    }
    // books to request, with covers, among the rows (apps that know `requestRows` show these
    // instead of `suggestedBooks`): a genre chip's row, or for you what the page already found
    // plus trending and two genres that change each day
    let request_rows = if requests {
        let mut planned: Vec<(String, String, Vec<crate::media_wanted::WantedItem>)> = vec![(
            "books-request-first".into(),
            suggested_title.clone(),
            crate::media_wanted::book_cards(&suggested),
        )];
        if extra.genre.as_deref().is_none_or(str::is_empty) {
            if suggested_title != "Trending to request" {
                let t = crate::book_requests::trending(&c.pool).await;
                planned.push((
                    "books-request-trending".into(),
                    "Trending to request".into(),
                    crate::media_wanted::book_cards(&t),
                ));
            }
            let subjects = crate::book_requests::SUBJECTS;
            let day = chrono::Utc::now().ordinal() as usize;
            for k in 0..2 {
                let (id, name) = subjects[(day + k * 3) % subjects.len()];
                let b = crate::book_requests::by_subject(&c.pool, id).await;
                planned.push((
                    format!("books-request-{id}"),
                    format!("{name} to request"),
                    crate::media_wanted::book_cards(&b),
                ));
            }
        }
        // a book shows once, in its first row
        let mut seen = std::collections::HashSet::new();
        for p in &mut planned {
            p.2.retain(|i| seen.insert(i.id.clone()));
        }
        let mut placed = crate::media_wanted::place(planned, rows.len());
        let kinds: &[&str] = match kind.as_deref() {
            Some("audiobook") => &["audiobook"],
            Some("ebook") => &["ebook"],
            _ => &["audiobook", "ebook"],
        };
        crate::media_wanted::mark_requested(&c.pool, a.user, c.profile.0, kinds, &mut placed).await;
        placed
    } else {
        vec![]
    };
    let what = match kind.as_deref() {
        Some("audiobook") => "audiobooks",
        Some("ebook") => "e-books",
        Some("comic") => "comics",
        _ => "books",
    };
    let empty = (total == 0).then(|| {
        let how = if requests {
            format!("No {what} in your libraries yet. Request one below and it shows up once it's downloaded.")
        } else {
            format!("No {what} in your libraries yet. Add some to a books library, or an admin can turn on requests in Admin > Requests.")
        };
        json!({ "title": format!("No {what} yet"), "message": how, "canRequest": requests })
    });
    Ok(Json(json!({
        "requestRows": request_rows,
        "rows": rows,
        "suggestedBooks": suggested,
        "suggestedTitle": suggested_title,
        "genres": genres,
        "pick": hero,
        "empty": empty,
        "canRequest": requests,
    })))
}
