//! Music requests: find an artist or album on MusicBrainz, request one album, every studio album
//! of an artist, or watch an artist for new albums. Approved requests are searched on the same
//! indexer and sent to the same download client as films and shows (Tachyon's own requests),
//! FLAC first and MP3 320 when there is no FLAC. An album request is done when the music library
//! has the album (by MusicBrainz id, or by artist and album name).

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::PgPool;
use tachyon_media::names::match_key;
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::error::ApiError;
use crate::releases::Release;
use crate::{ApiState, Authed};

const MB: &str = "https://musicbrainz.org/ws/2";
const UA: &str = "Tachyon/0.1 (https://github.com/moderniselife/Tachyon)";
/// Newznab audio categories: lossless (3040) and MP3 (3010), each with "any audio" (3000).
const CAT_LOSSLESS: &str = "3040,3000";
const CAT_MP3: &str = "3010,3000";
/// A sent album gets this long to arrive before the next release is tried.
const ARRIVAL_HOURS: i64 = 12;
pub(crate) const MAX_ATTEMPTS: i32 = 8;
/// A watched artist is checked for new albums this often.
const WATCH_EVERY_HOURS: i64 = 24;

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/music/catalog/search", get(search))
        .route("/music/catalog/artists/:mbid/albums", get(artist_albums))
        .route("/music/catalog/artists/:mbid", get(artist_page))
        .route("/music/catalog/albums/:mbid", get(album_page))
        .route("/music/requests", get(list).post(create))
        .route("/music/requests/:id/approve", post(approve))
        .route("/music/requests/:id/decline", post(decline))
        .route("/music/requests/:id", axum::routing::delete(remove))
}

// ---------- MusicBrainz ----------

/// MusicBrainz asks for at most one request a second from each client.
pub(crate) async fn mb(path: &str, query: &[(&str, &str)]) -> Result<Value, ApiError> {
    static LAST: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    static CACHE: OnceLock<std::sync::Mutex<HashMap<String, (Instant, Value)>>> = OnceLock::new();
    let key = format!("{path}?{query:?}");
    let cache = CACHE.get_or_init(Default::default);
    if let Some((at, v)) = cache.lock().unwrap().get(&key) {
        if at.elapsed() < Duration::from_secs(600) {
            return Ok(v.clone());
        }
    }
    // MusicBrainz answers 503 when it's busy or this address has asked too often (the music
    // indexer shares the address): wait and ask again, a few times, before giving up.
    let client = reqwest::Client::builder()
        .user_agent(UA)
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| ApiError::outside(&e.to_string()))?;
    let mut tries = 0;
    let res = loop {
        {
            let mut last = LAST.get_or_init(Default::default).lock().await;
            if let Some(at) = *last {
                let next = at + Duration::from_millis(1100);
                if next > Instant::now() {
                    tokio::time::sleep_until(next).await;
                }
            }
            *last = Some(Instant::now());
        }
        let res = client
            .get(format!("{MB}{path}"))
            .query(&[("fmt", "json")])
            .query(query)
            .send()
            .await
            .map_err(|e| ApiError::outside(&format!("MusicBrainz: {}", e.without_url())))?;
        let busy = matches!(res.status().as_u16(), 429 | 503);
        if busy && tries < 3 {
            tries += 1;
            tokio::time::sleep(Duration::from_millis(1500 * (1 << tries))).await;
            continue;
        }
        if busy {
            return Err(ApiError::outside(
                "MusicBrainz is busy right now. Try again in a minute.",
            ));
        }
        if !res.status().is_success() {
            return Err(ApiError::outside(&format!(
                "MusicBrainz answered {}",
                res.status()
            )));
        }
        break res;
    };
    let bytes = res
        .bytes()
        .await
        .map_err(|e| ApiError::outside(&format!("MusicBrainz: {}", e.without_url())))?;
    let v: Value = serde_json::from_slice(&bytes)
        .map_err(|_| ApiError::outside("MusicBrainz answered something that isn't JSON"))?;
    let mut c = cache.lock().unwrap();
    if c.len() > 500 {
        c.clear();
    }
    c.insert(key, (Instant::now(), v.clone()));
    Ok(v)
}

fn cover_of(release_group: &str) -> String {
    format!("https://coverartarchive.org/release-group/{release_group}/front-250")
}

/// An album as MusicBrainz has it (a release group).
#[derive(Debug, Clone, PartialEq)]
pub struct Album {
    pub mbid: String,
    pub title: String,
    pub artist: String,
    pub artist_mbid: Option<String>,
    pub year: Option<i32>,
    /// `Album`, `EP`, `Single`.
    pub kind: String,
    /// Studio album: an album with no secondary type (not live, a compilation, a soundtrack...).
    pub studio: bool,
}

pub fn album_from(v: &Value) -> Option<Album> {
    let credit = v.get("artist-credit").and_then(Value::as_array);
    let artist = credit
        .map(|c| {
            c.iter()
                .map(|a| {
                    format!(
                        "{}{}",
                        a.get("name").and_then(Value::as_str).unwrap_or(""),
                        a.get("joinphrase").and_then(Value::as_str).unwrap_or("")
                    )
                })
                .collect::<String>()
        })
        .unwrap_or_default();
    let kind = v
        .get("primary-type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let secondary = v
        .get("secondary-types")
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty());
    Some(Album {
        mbid: v.get("id")?.as_str()?.to_string(),
        title: v.get("title")?.as_str()?.to_string(),
        artist_mbid: credit
            .and_then(|c| c.first())
            .and_then(|a| a.pointer("/artist/id"))
            .and_then(Value::as_str)
            .map(String::from),
        artist,
        year: v
            .get("first-release-date")
            .and_then(Value::as_str)
            .and_then(|d| d.get(..4))
            .and_then(|y| y.parse().ok()),
        studio: kind == "Album" && !secondary,
        kind,
    })
}

/// An artist's studio albums, oldest first.
async fn studio_albums(artist_mbid: &str) -> Result<Vec<Album>, ApiError> {
    let v = mb(
        "/release-group",
        &[("artist", artist_mbid), ("type", "album"), ("limit", "100")],
    )
    .await?;
    let mut out: Vec<Album> = v
        .get("release-groups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(album_from)
        .filter(|a| a.studio)
        .collect();
    out.sort_by_key(|a| (a.year.unwrap_or(9999), a.title.clone()));
    Ok(out)
}

// ---------- the library and requests ----------

/// Which albums (release group ids or "artist|album" keys) the music library has.
async fn have_albums(pool: &PgPool, albums: &[Album]) -> Result<Vec<bool>, ApiError> {
    let mbids: Vec<String> = albums.iter().map(|a| a.mbid.clone()).collect();
    let keys: Vec<String> = albums
        .iter()
        .map(|a| format!("{}|{}", match_key(&a.artist), match_key(&a.title)))
        .collect();
    let found: Vec<(Option<String>, String)> = sqlx::query_as(
        "SELECT al.mbid, ar.match_key || '|' || al.match_key FROM music_albums al
           JOIN music_artists ar ON ar.id = al.artist_id
          WHERE al.mbid = ANY($1) OR ar.match_key || '|' || al.match_key = ANY($2)",
    )
    .bind(&mbids)
    .bind(&keys)
    .fetch_all(pool)
    .await?;
    Ok(albums
        .iter()
        .zip(&keys)
        .map(|(a, k)| {
            found
                .iter()
                .any(|(m, fk)| m.as_deref() == Some(a.mbid.as_str()) || fk == k)
        })
        .collect())
}

/// The caller's requests by (kind, MusicBrainz id): their status.
async fn my_requests(
    pool: &PgPool,
    a: &Authed,
) -> Result<HashMap<(String, String), String>, ApiError> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT kind, ext_id, status FROM extra_requests
          WHERE user_id = $1 AND (profile_id IS NULL OR profile_id = $2) AND kind IN ('album', 'artist', 'track')",
    )
    .bind(a.user)
    .bind(a.profile.0)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|(k, e, s)| ((k, e), s)).collect())
}

fn album_json(a: &Album, have: bool, requested: Option<&String>) -> Value {
    json!({
        "mbid": a.mbid, "title": a.title, "artist": a.artist, "artistMbid": a.artist_mbid,
        "year": a.year, "type": a.kind, "studio": a.studio, "cover": cover_of(&a.mbid),
        "inLibrary": have, "requested": requested,
    })
}

pub(crate) async fn may_request_music(
    state: &ApiState,
    a: &Authed,
) -> Result<crate::reqperm::Perms, ApiError> {
    let pool = state.catalog.pool();
    if crate::requests::fulfiller(pool).await?.is_none() {
        return Err(ApiError::not_found(
            "music requests need Tachyon's own requests with an indexer and download client (Admin › Requests)",
        ));
    }
    if state.qa(a).await?.max_age.is_some() {
        return Err(ApiError::forbidden("this profile can't request"));
    }
    let p = crate::reqperm::perms_of(pool, a.user).await?;
    if !p.request_movies && !p.request_series {
        return Err(ApiError::forbidden("you don't have permission to request"));
    }
    Ok(p)
}

#[derive(Deserialize)]
struct SearchQ {
    q: String,
}

async fn search(
    State(state): State<ApiState>,
    a: Authed,
    Query(sq): Query<SearchQ>,
) -> Result<Json<Value>, ApiError> {
    may_request_music(&state, &a).await?;
    let q = sq.q.trim();
    if q.len() < 2 {
        return Ok(Json(json!({ "artists": [], "albums": [] })));
    }
    let pool = state.catalog.pool();
    let artists_v = mb("/artist", &[("query", q), ("limit", "6")]).await?;
    let albums_v = mb("/release-group", &[("query", q), ("limit", "15")]).await?;
    let mine = my_requests(pool, &a).await?;
    let artists: Vec<Value> = artists_v
        .get("artists")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|v| v.get("score").and_then(Value::as_i64).unwrap_or(0) >= 60)
        .filter_map(|v| {
            let id = v.get("id")?.as_str()?;
            Some(json!({
                "mbid": id,
                "name": v.get("name")?.as_str()?,
                "disambiguation": v.get("disambiguation").and_then(Value::as_str),
                "country": v.get("country").and_then(Value::as_str),
                "requested": mine.get(&("artist".to_string(), id.to_string())),
            }))
        })
        .collect();
    let albums: Vec<Album> = albums_v
        .get("release-groups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(album_from)
        .filter(|al| matches!(al.kind.as_str(), "Album" | "EP"))
        .collect();
    let have = have_albums(pool, &albums).await?;
    let albums: Vec<Value> = albums
        .iter()
        .zip(have)
        .map(|(al, h)| album_json(al, h, mine.get(&("album".to_string(), al.mbid.clone()))))
        .collect();
    Ok(Json(json!({ "artists": artists, "albums": albums })))
}

async fn artist_albums(
    State(state): State<ApiState>,
    a: Authed,
    Path(mbid): Path<String>,
) -> Result<Json<Value>, ApiError> {
    may_request_music(&state, &a).await?;
    let pool = state.catalog.pool();
    let albums = studio_albums(&mbid).await?;
    let have = have_albums(pool, &albums).await?;
    let mine = my_requests(pool, &a).await?;
    Ok(Json(json!({
        "albums": albums.iter().zip(have).map(|(al, h)| album_json(al, h, mine.get(&("album".to_string(), al.mbid.clone())))).collect::<Vec<_>>(),
        "requested": mine.get(&("artist".to_string(), mbid.clone())),
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewMusic {
    /// `album`, `artist` or `track` (a song: its MusicBrainz recording id, or `dz:<id>` for one of
    /// Deezer's top songs).
    kind: String,
    mbid: String,
    /// An artist: also request albums it puts out from now on.
    #[serde(default)]
    watch: bool,
}

async fn insert(
    pool: &PgPool,
    a: &Authed,
    album: &Album,
    status: &str,
    parent: Option<i64>,
) -> Result<Option<i64>, ApiError> {
    Ok(sqlx::query_scalar(
        "INSERT INTO extra_requests (kind, ext_id, title, creator, year, cover, parent_id, user_id, profile_id, status)
         VALUES ('album', $1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (kind, ext_id, user_id, (coalesce(profile_id, 0))) DO UPDATE
            SET status = CASE WHEN extra_requests.status IN ('declined', 'failed') THEN EXCLUDED.status ELSE extra_requests.status END,
                attempts = CASE WHEN extra_requests.status IN ('declined', 'failed') THEN 0 ELSE extra_requests.attempts END,
                parent_id = coalesce(extra_requests.parent_id, EXCLUDED.parent_id), updated_at = now()
         RETURNING id",
    )
    .bind(&album.mbid)
    .bind(&album.title)
    .bind(&album.artist)
    .bind(album.year)
    .bind(cover_of(&album.mbid))
    .bind(parent)
    .bind(a.user)
    .bind(a.profile.0)
    .bind(status)
    .fetch_optional(pool)
    .await?)
}

async fn create(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<NewMusic>,
) -> Result<Json<Value>, ApiError> {
    let p = may_request_music(&state, &a).await?;
    let pool = state.catalog.pool();
    let mbid = b.mbid.trim();
    let deezer_song = b.kind == "track"
        && mbid.strip_prefix("dz:").is_some_and(|d| {
            !d.is_empty() && d.len() < 20 && d.chars().all(|c| c.is_ascii_digit())
        });
    if !deezer_song && !is_mbid(mbid) {
        return Err(ApiError::bad_request("mbid must be a MusicBrainz id"));
    }
    let auto = crate::requests::fulfiller(pool)
        .await?
        .is_some_and(|f| f.auto_approve)
        || p.auto_approves("movie");
    let status = if auto { "approved" } else { "pending" };
    match b.kind.as_str() {
        "album" => {
            let v = mb(
                &format!("/release-group/{mbid}"),
                &[("inc", "artist-credits")],
            )
            .await?;
            let album = album_from(&v)
                .ok_or_else(|| ApiError::not_found("MusicBrainz has no such album"))?;
            let id = insert(pool, &a, &album, status, None).await?;
            notify_pending(pool, status, &album.title, &album.artist, a.user).await;
            if let (Some(id), "approved") = (id, status) {
                notify_extra(pool, id, "request_approved", Some(a.user), true).await;
            }
            Ok(Json(
                json!({ "id": id.map(|i| i.to_string()), "status": status, "title": album.title }),
            ))
        }
        "artist" => {
            let v = mb(&format!("/artist/{mbid}"), &[]).await?;
            let name = v
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| ApiError::not_found("MusicBrainz has no such artist"))?
                .to_string();
            let parent: i64 = sqlx::query_scalar(
                "INSERT INTO extra_requests (kind, ext_id, title, creator, watch, user_id, profile_id, status, checked_at)
                 VALUES ('artist', $1, $2, $2, $3, $4, $5, $6, now())
                 ON CONFLICT (kind, ext_id, user_id, (coalesce(profile_id, 0))) DO UPDATE
                    SET watch = extra_requests.watch OR EXCLUDED.watch,
                        status = CASE WHEN extra_requests.status IN ('declined', 'failed') THEN EXCLUDED.status ELSE extra_requests.status END,
                        updated_at = now()
                 RETURNING id",
            )
            .bind(mbid)
            .bind(&name)
            .bind(b.watch)
            .bind(a.user)
            .bind(a.profile.0)
            .bind(status)
            .fetch_one(pool)
            .await?;
            let albums = studio_albums(mbid).await?;
            let have = have_albums(pool, &albums).await?;
            let mut added = 0;
            for (al, h) in albums.iter().zip(have) {
                if !h && insert(pool, &a, al, status, Some(parent)).await?.is_some() {
                    added += 1;
                }
            }
            notify_pending(pool, status, &name, "every studio album", a.user).await;
            if status == "approved" {
                notify_extra(pool, parent, "request_approved", Some(a.user), true).await;
            }
            Ok(Json(
                json!({ "id": parent.to_string(), "status": status, "title": name, "albums": added }),
            ))
        }
        "track" => {
            let song = if deezer_song {
                deezer_song_of(&mbid[3..]).await
            } else {
                recording_song(mbid).await?
            }
            .ok_or_else(|| ApiError::not_found("no such song"))?;
            let id: Option<i64> = sqlx::query_scalar(
                "INSERT INTO extra_requests (kind, ext_id, title, creator, album, cover, user_id, profile_id, status)
                 VALUES ('track', $1, $2, $3, $4, $5, $6, $7, $8)
                 ON CONFLICT (kind, ext_id, user_id, (coalesce(profile_id, 0))) DO UPDATE
                    SET status = CASE WHEN extra_requests.status IN ('declined', 'failed') THEN EXCLUDED.status ELSE extra_requests.status END,
                        attempts = CASE WHEN extra_requests.status IN ('declined', 'failed') THEN 0 ELSE extra_requests.attempts END,
                        updated_at = now()
                 RETURNING id",
            )
            .bind(mbid)
            .bind(&song.title)
            .bind(&song.artist)
            .bind(&song.album)
            .bind(&song.cover)
            .bind(a.user)
            .bind(a.profile.0)
            .bind(status)
            .fetch_optional(pool)
            .await?;
            notify_pending(pool, status, &song.title, &song.artist, a.user).await;
            if let (Some(id), "approved") = (id, status) {
                notify_extra(pool, id, "request_approved", Some(a.user), true).await;
            }
            Ok(Json(
                json!({ "id": id.map(|i| i.to_string()), "status": status, "title": song.title }),
            ))
        }
        _ => Err(ApiError::bad_request("kind must be album, artist or track")),
    }
}

fn is_mbid(s: &str) -> bool {
    s.len() == 36 && s.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

// ---------- an artist's page and an album's page ----------

/// A song to show or request: `id` is its MusicBrainz recording id or `dz:<Deezer id>`.
#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub seconds: Option<i64>,
    pub cover: Option<String>,
    pub position: Option<i64>,
}

/// Deezer's public API (no key), for an artist's most played songs; a day's cache.
async fn deezer(path: &str, query: &[(&str, &str)]) -> Option<Value> {
    type Cache = std::sync::Mutex<HashMap<String, (Instant, Value)>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let key = format!("{path}?{query:?}");
    let cache = CACHE.get_or_init(Default::default);
    if let Some((at, v)) = cache.lock().unwrap().get(&key) {
        if at.elapsed() < Duration::from_secs(86_400) {
            return Some(v.clone());
        }
    }
    let res = reqwest::Client::builder()
        .user_agent(UA)
        .timeout(Duration::from_secs(6))
        .build()
        .ok()?
        .get(format!("https://api.deezer.com{path}"))
        .query(query)
        .send()
        .await
        .ok()?;
    if !res.status().is_success() {
        return None;
    }
    let v: Value = serde_json::from_slice(&res.bytes().await.ok()?).ok()?;
    if v.get("error").is_some() {
        return None;
    }
    let mut c = cache.lock().unwrap();
    if c.len() > 500 {
        c.clear();
    }
    c.insert(key, (Instant::now(), v.clone()));
    Some(v)
}

/// A song from Deezer's answer for a track.
pub fn song_from_deezer(v: &Value) -> Option<Song> {
    Some(Song {
        id: format!("dz:{}", v.get("id")?.as_i64()?),
        title: v.get("title")?.as_str()?.to_string(),
        artist: v.pointer("/artist/name")?.as_str()?.to_string(),
        album: v
            .pointer("/album/title")
            .and_then(Value::as_str)
            .map(String::from),
        seconds: v.get("duration").and_then(Value::as_i64),
        cover: v
            .pointer("/album/cover_xl")
            .or_else(|| v.pointer("/album/cover_big"))
            .and_then(Value::as_str)
            .map(String::from),
        position: None,
    })
}

async fn deezer_song_of(id: &str) -> Option<Song> {
    song_from_deezer(&deezer(&format!("/track/{id}"), &[]).await?)
}

/// An artist's ten most played songs, from Deezer (when it knows an artist of that name).
async fn top_songs(name: &str) -> Vec<Song> {
    let Some(found) = deezer("/search/artist", &[("q", name), ("limit", "1")]).await else {
        return vec![];
    };
    let Some(first) = found.pointer("/data/0") else {
        return vec![];
    };
    let same = first
        .get("name")
        .and_then(Value::as_str)
        .is_some_and(|n| match_key(n) == match_key(name));
    let Some(id) = first.get("id").and_then(Value::as_i64).filter(|_| same) else {
        return vec![];
    };
    deezer(&format!("/artist/{id}/top"), &[("limit", "10")])
        .await
        .and_then(|v| v.get("data").and_then(Value::as_array).cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(song_from_deezer)
        .collect()
}

/// A song by MusicBrainz recording id: its title, artist and the first album it's on.
async fn recording_song(mbid: &str) -> Result<Option<Song>, ApiError> {
    let v = mb(
        &format!("/recording/{mbid}"),
        &[("inc", "artist-credits+releases")],
    )
    .await?;
    let artist =
        album_from(&json!({ "id": "", "title": "", "artist-credit": v.get("artist-credit") }))
            .map(|a| a.artist)
            .unwrap_or_default();
    let release = v.pointer("/releases/0");
    Ok(v.get("title").and_then(Value::as_str).map(|t| Song {
        id: mbid.to_string(),
        title: t.to_string(),
        artist,
        album: release
            .and_then(|r| r.get("title"))
            .and_then(Value::as_str)
            .map(String::from),
        seconds: v.get("length").and_then(Value::as_i64).map(|ms| ms / 1000),
        cover: release
            .and_then(|r| r.get("id"))
            .and_then(Value::as_str)
            .map(|id| format!("https://coverartarchive.org/release/{id}/front-500")),
        position: None,
    }))
}

/// Which songs the music library has, by artist and title.
async fn have_songs(pool: &PgPool, songs: &[Song]) -> Result<Vec<bool>, ApiError> {
    let artists: Vec<String> = songs.iter().map(|s| match_key(&s.artist)).collect();
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT ar.match_key, t.title FROM music_tracks t JOIN music_artists ar ON ar.id = t.artist_id
          WHERE ar.match_key = ANY($1)",
    )
    .bind(&artists)
    .fetch_all(pool)
    .await?;
    let have: std::collections::HashSet<(String, String)> =
        rows.into_iter().map(|(a, t)| (a, song_key(&t))).collect();
    Ok(songs
        .iter()
        .map(|s| have.contains(&(match_key(&s.artist), song_key(&s.title))))
        .collect())
}

/// A song title to match on: without "(Remastered 2011)", "- Radio Edit" and the like.
pub fn song_key(title: &str) -> String {
    let cut = title
        .find(" (")
        .or_else(|| title.find(" ["))
        .or_else(|| title.find(" - "))
        .unwrap_or(title.len());
    let base = if cut == 0 { title } else { &title[..cut] };
    match_key(base)
}

fn song_json(s: &Song, have: bool, requested: Option<&String>) -> Value {
    json!({
        "id": s.id, "title": s.title, "artist": s.artist, "album": s.album, "seconds": s.seconds,
        "cover": s.cover, "position": s.position, "inLibrary": have, "requested": requested,
    })
}

/// An artist's page: who they are, their most played songs, studio albums, and singles and EPs,
/// each marked as in the library or already requested.
async fn artist_page(
    State(state): State<ApiState>,
    a: Authed,
    Path(mbid): Path<String>,
) -> Result<Json<Value>, ApiError> {
    may_request_music(&state, &a).await?;
    if !is_mbid(&mbid) {
        return Err(ApiError::bad_request("not a MusicBrainz id"));
    }
    let pool = state.catalog.pool();
    let who = mb(&format!("/artist/{mbid}"), &[]).await?;
    let name = who
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::not_found("MusicBrainz has no such artist"))?
        .to_string();
    let groups = mb(
        "/release-group",
        &[
            ("artist", mbid.as_str()),
            ("type", "album|ep|single"),
            ("limit", "100"),
        ],
    )
    .await?;
    let mut all: Vec<Album> = groups
        .get("release-groups")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(album_from)
        .collect();
    // newest first on the page
    all.sort_by_key(|a| (std::cmp::Reverse(a.year.unwrap_or(0)), a.title.clone()));
    let (image, songs) = tokio::join!(crate::media_wanted::artist_image(&name), top_songs(&name));
    let have = have_albums(pool, &all).await?;
    let have_s = have_songs(pool, &songs).await?;
    let mine = my_requests(pool, &a).await?;
    let pick = |studio: bool, small: bool| -> Vec<Value> {
        all.iter()
            .zip(&have)
            .filter(|(al, _)| {
                if small {
                    matches!(al.kind.as_str(), "Single" | "EP")
                } else {
                    al.studio == studio && al.kind == "Album"
                }
            })
            .map(|(al, h)| album_json(al, *h, mine.get(&("album".to_string(), al.mbid.clone()))))
            .collect()
    };
    Ok(Json(json!({
        "artist": {
            "mbid": mbid, "name": name, "image": image,
            "disambiguation": who.get("disambiguation").and_then(Value::as_str).filter(|d| !d.is_empty()),
            "country": who.get("country").and_then(Value::as_str),
        },
        "requested": mine.get(&("artist".to_string(), mbid.clone())),
        "songs": songs.iter().zip(have_s).map(|(s, h)| song_json(s, h, mine.get(&("track".to_string(), s.id.clone())))).collect::<Vec<_>>(),
        "albums": pick(true, false),
        "otherAlbums": pick(false, false),
        "singles": pick(false, true),
    })))
}

/// An album's page: the album and its songs (from its first official release), each requestable.
async fn album_page(
    State(state): State<ApiState>,
    a: Authed,
    Path(mbid): Path<String>,
) -> Result<Json<Value>, ApiError> {
    may_request_music(&state, &a).await?;
    if !is_mbid(&mbid) {
        return Err(ApiError::bad_request("not a MusicBrainz id"));
    }
    let pool = state.catalog.pool();
    let g = mb(
        &format!("/release-group/{mbid}"),
        &[("inc", "artist-credits+releases")],
    )
    .await?;
    let album =
        album_from(&g).ok_or_else(|| ApiError::not_found("MusicBrainz has no such album"))?;
    let releases = g
        .get("releases")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let release = releases
        .iter()
        .filter(|r| r.get("status").and_then(Value::as_str) == Some("Official"))
        .min_by_key(|r| {
            r.get("date")
                .and_then(Value::as_str)
                .unwrap_or("9999")
                .to_string()
        })
        .or(releases.first());
    let mut songs: Vec<Song> = vec![];
    if let Some(rid) = release.and_then(|r| r.get("id")).and_then(Value::as_str) {
        let r = mb(&format!("/release/{rid}"), &[("inc", "recordings")]).await?;
        let mut n = 0;
        for medium in r
            .get("media")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            for t in medium
                .get("tracks")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                n += 1;
                let Some(rec) = t.pointer("/recording/id").and_then(Value::as_str) else {
                    continue;
                };
                songs.push(Song {
                    id: rec.to_string(),
                    title: t
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    artist: album.artist.clone(),
                    album: Some(album.title.clone()),
                    seconds: t.get("length").and_then(Value::as_i64).map(|ms| ms / 1000),
                    cover: None,
                    position: Some(n),
                });
            }
        }
    }
    let have = have_albums(pool, std::slice::from_ref(&album)).await?;
    let have_s = have_songs(pool, &songs).await?;
    let mine = my_requests(pool, &a).await?;
    Ok(Json(json!({
        "album": album_json(&album, have.first().copied().unwrap_or(false), mine.get(&("album".to_string(), album.mbid.clone()))),
        "songs": songs.iter().zip(have_s).map(|(s, h)| song_json(s, h, mine.get(&("track".to_string(), s.id.clone())))).collect::<Vec<_>>(),
    })))
}

/// What an extra request (music or a book) is called in a sentence.
fn extra_noun(kind: &str) -> &'static str {
    match kind {
        "album" => "album",
        "artist" => "artist",
        "track" => "song",
        "audiobook" => "audiobook",
        "ebook" => "e-book",
        _ => "request",
    }
}

/// The Discord and webhook event for a music or book request reaching `kind` (one of the
/// `request_*` kinds). Nobody gets it in the app or by email: only the admin's channels.
#[allow(clippy::too_many_arguments)]
fn extra_event(
    kind: &str,
    id: i64,
    req_kind: &str,
    title: &str,
    creator: Option<&str>,
    cover: Option<String>,
    who: &str,
    actor: Option<i64>,
) -> Option<crate::notify::Event> {
    let noun = extra_noun(req_kind);
    let by = creator
        .filter(|c| !c.is_empty() && *c != title)
        .map(|c| format!(" by {c}"))
        .unwrap_or_default();
    let (prefix, message) = match kind {
        "request_approved" => (
            "Approved",
            format!("The {noun} request from {who} was approved."),
        ),
        "request_declined" => (
            "Declined",
            format!("The {noun} request from {who} was declined."),
        ),
        "request_searching" => (
            "Searching",
            format!("Looking for the {noun}, asked for by {who}."),
        ),
        "request_downloading" => (
            "Downloading",
            format!("The {noun} (asked for by {who}) was sent to the download client."),
        ),
        "request_available" => (
            "Available",
            format!("The {noun} (asked for by {who}) is in the library."),
        ),
        "request_failed" => (
            "Couldn't get",
            format!("Nothing could be downloaded for the {noun} (asked for by {who}) yet."),
        ),
        _ => return None,
    };
    let mut ev = crate::notify::Event {
        kind: kind.into(),
        subject: format!("{prefix}: {title}{by}"),
        message: message.clone(),
        link: Some("/requests".into()),
        image: cover,
        recipients: Vec::new(),
        actor,
        vars: Default::default(),
        raw_body: None,
    };
    for (k, v) in [
        ("media_type", req_kind.to_string()),
        ("media_title", title.to_string()),
        ("request_id", id.to_string()),
        ("requestedBy_username", who.to_string()),
        ("channel_message", message),
    ] {
        ev.vars.insert(k.into(), v);
    }
    Some(ev)
}

/// Tells the admin's Discord channel and webhook what happened to a music or book request (best
/// effort). `fresh_only` skips a request that isn't new, so asking again for something already
/// there doesn't repeat "approved".
pub async fn notify_extra(
    pool: &PgPool,
    id: i64,
    kind: &str,
    actor: Option<i64>,
    fresh_only: bool,
) {
    type R = (String, String, Option<String>, Option<String>, String);
    let row: Result<Option<R>, _> = sqlx::query_as(
        "SELECT r.kind, r.title, r.creator, r.cover, u.name FROM extra_requests r JOIN users u ON u.id = r.user_id
          WHERE r.id = $1 AND (NOT $2 OR r.created_at > now() - interval '1 minute')",
    )
    .bind(id)
    .bind(fresh_only)
    .fetch_optional(pool)
    .await;
    match row {
        Ok(Some((req_kind, title, creator, cover, who))) => {
            if let Some(ev) = extra_event(
                kind,
                id,
                &req_kind,
                &title,
                creator.as_deref(),
                cover,
                &who,
                actor,
            ) {
                crate::notify::emit(pool, ev).await;
            }
        }
        Ok(None) => {}
        Err(e) => tracing::warn!("request notification: {e}"),
    }
}

/// People who manage requests hear about one that waits for them.
async fn notify_pending(pool: &PgPool, status: &str, title: &str, by: &str, actor: i64) {
    if status != "pending" {
        return;
    }
    let Ok(recipients) = crate::notify::managers(pool, true).await else {
        return;
    };
    crate::notify::emit(
        pool,
        crate::notify::Event {
            kind: "request_pending".into(),
            subject: format!("Music request: {title}"),
            message: format!("{title} ({by}) is waiting for approval."),
            link: Some("/requests".into()),
            image: None,
            recipients,
            actor: Some(actor),
            vars: Default::default(),
            raw_body: None,
        },
    )
    .await;
}

#[derive(sqlx::FromRow)]
struct ListRow {
    id: i64,
    kind: String,
    ext_id: String,
    title: String,
    creator: Option<String>,
    year: Option<i32>,
    cover: Option<String>,
    watch: bool,
    parent_id: Option<i64>,
    status: String,
    detail: Option<String>,
    tried: serde_json::Value,
    username: String,
    created_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Deserialize)]
struct ListQ {
    scope: Option<String>,
}

async fn list(
    State(state): State<ApiState>,
    a: Authed,
    Query(lq): Query<ListQ>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let p = crate::reqperm::perms_of(pool, a.user).await?;
    let all = lq.scope.as_deref() == Some("all") && p.manage_requests;
    let rows: Vec<ListRow> =
        sqlx::query_as(
            "SELECT r.id, r.kind, r.ext_id, r.title, r.creator, r.year, r.cover, r.watch, r.parent_id, r.status, r.detail, r.tried, u.name AS username, r.created_at
               FROM extra_requests r JOIN users u ON u.id = r.user_id
              WHERE r.kind IN ('album', 'artist', 'track') AND ($1 OR (r.user_id = $2 AND (r.profile_id IS NULL OR r.profile_id = $3)))
              ORDER BY r.created_at DESC, r.id DESC LIMIT 500",
        )
        .bind(all)
        .bind(a.user)
        .bind(a.profile.0)
        .fetch_all(pool)
        .await?;
    let torrents = if rows.iter().any(|r| r.status == "sent") {
        crate::progress::feed(pool).await
    } else {
        None
    };
    Ok(Json(json!({
        "requests": rows.into_iter().map(|r| json!({
            "progress": if r.kind == "artist" { None } else {
                crate::progress::describe(
                    &crate::progress::Input { kind: &r.kind, status: &r.status, detail: r.detail.as_deref(), tried: &r.tried, episodes: None, hidden: None },
                    torrents.as_deref().map(|v| v.as_slice()),
                )
            },
            "id": r.id.to_string(), "kind": r.kind, "mbid": r.ext_id, "title": r.title, "artist": r.creator,
            "year": r.year, "cover": r.cover, "watch": r.watch, "parentId": r.parent_id.map(|p| p.to_string()),
            "status": r.status, "detail": r.detail, "userName": r.username, "createdAt": r.created_at,
        })).collect::<Vec<_>>(),
        "canManage": p.manage_requests,
    })))
}

/// Approve or decline any extra request (music or books) and the albums it brought along.
pub(crate) async fn set_status(
    state: &ApiState,
    a: &Authed,
    id: &str,
    status: &str,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    if !crate::reqperm::perms_of(pool, a.user)
        .await?
        .manage_requests
    {
        return Err(ApiError::forbidden("you can't approve or decline requests"));
    }
    let id: i64 = id.parse().map_err(|_| ApiError::bad_request("bad id"))?;
    let before: Option<String> =
        sqlx::query_scalar("SELECT status FROM extra_requests WHERE id = $1")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    let n = sqlx::query(
        "UPDATE extra_requests SET status = $2, attempts = 0, next_try_at = NULL, updated_at = now()
          WHERE (id = $1 OR parent_id = $1) AND status IN ('pending', 'failed', 'declined', 'approved')",
    )
    .bind(id)
    .bind(status)
    .execute(pool)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(ApiError::not_found("no such request waiting"));
    }
    if before.as_deref() != Some(status) {
        let kind = if status == "approved" {
            "request_approved"
        } else {
            "request_declined"
        };
        notify_extra(pool, id, kind, Some(a.user), false).await;
    }
    Ok(Json(json!({ "ok": true, "status": status })))
}

async fn approve(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    set_status(&state, &a, &id, "approved").await
}

async fn decline(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    set_status(&state, &a, &id, "declined").await
}

async fn remove(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    remove_request(&state, &a, &id).await
}

/// Remove an extra request (music or books): your own, or anyone's if you manage requests.
pub(crate) async fn remove_request(
    state: &ApiState,
    a: &Authed,
    id: &str,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let id: i64 = id.parse().map_err(|_| ApiError::bad_request("bad id"))?;
    let manage = crate::reqperm::perms_of(pool, a.user)
        .await?
        .manage_requests;
    let n = sqlx::query("DELETE FROM extra_requests WHERE id = $1 AND ($2 OR user_id = $3)")
        .bind(id)
        .bind(manage)
        .bind(a.user)
        .execute(pool)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(ApiError::not_found("no such request"));
    }
    Ok(Json(json!({ "ok": true })))
}

// ---------- fulfilment ----------

/// FLAC, or MP3 at 320 kbps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Format {
    Flac,
    Mp3_320,
}

fn words(s: &str) -> Vec<String> {
    match_key(s)
        .split(' ')
        .filter(|w| !w.is_empty() && *w != "the" && *w != "and")
        .map(String::from)
        .collect()
}

/// The release to send for an album: one whose name has the artist's and album's words, isn't a
/// discography, karaoke or tribute (unless the album is called that), not tried before, and is
/// FLAC (best seeded first) or else MP3 320.
pub fn pick<'a>(
    rs: &'a [Release],
    artist: &str,
    album: &str,
    tried: &[String],
) -> Option<(&'a Release, Format)> {
    let (aw, bw) = (words(artist), words(album));
    let album_key = match_key(album);
    let mut ok: Vec<(&Release, Format)> = rs
        .iter()
        .filter(|r| r.seeders > 0 && !tried.contains(&r.title))
        .filter_map(|r| {
            let t = match_key(&r.title);
            let tw: Vec<&str> = t.split(' ').collect();
            let has = |w: &String| tw.contains(&w.as_str());
            if !aw.iter().all(has) || !bw.iter().all(has) {
                return None;
            }
            let bad = [
                "discography",
                "karaoke",
                "tribute",
                "anthology",
                "complete",
                "collection",
            ];
            if bad.iter().any(|b| tw.contains(b) && !album_key.contains(b)) {
                return None;
            }
            let format = if tw
                .iter()
                .any(|w| matches!(*w, "flac" | "alac" | "lossless"))
            {
                Format::Flac
            } else if tw.contains(&"320") || t.contains("320kbps") || t.contains("320 kbps") {
                Format::Mp3_320
            } else {
                return None;
            };
            Some((r, format))
        })
        .collect();
    ok.sort_by(|a, b| {
        (a.0.last.cmp(&b.0.last))
            .then(a.1.cmp(&b.1))
            .then(b.0.seeders.cmp(&a.0.seeders))
    });
    ok.into_iter().next()
}

#[derive(sqlx::FromRow)]
struct Job {
    id: i64,
    kind: String,
    title: String,
    creator: Option<String>,
    album: Option<String>,
    status: String,
    tried: Value,
    attempts: i32,
}

/// Every minute (with the film and show requests): albums the library now has are done, approved
/// ones are searched and sent, sent ones that never arrived are tried again with the next
/// release, and watched artists are checked once a day for new albums.
pub async fn tick(pool: &PgPool) -> Result<(), ApiError> {
    // arrivals: the library has it (by MusicBrainz id, or artist and album name)
    let open: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
        "SELECT id, ext_id, title, creator FROM extra_requests WHERE kind = 'album' AND status NOT IN ('available', 'declined')",
    )
    .fetch_all(pool)
    .await?;
    if !open.is_empty() {
        let albums: Vec<Album> = open
            .iter()
            .map(|(_, mbid, title, creator)| Album {
                mbid: mbid.clone(),
                title: title.clone(),
                artist: creator.clone().unwrap_or_default(),
                artist_mbid: None,
                year: None,
                kind: String::new(),
                studio: true,
            })
            .collect();
        let have = have_albums(pool, &albums).await?;
        let done: Vec<i64> = open
            .iter()
            .zip(have)
            .filter(|(_, h)| *h)
            .map(|(o, _)| o.0)
            .collect();
        if !done.is_empty() {
            sqlx::query(
                "UPDATE extra_requests SET status = 'available', detail = NULL, next_try_at = NULL, updated_at = now() WHERE id = ANY($1)",
            )
            .bind(&done)
            .execute(pool)
            .await?;
            for id in &done {
                notify_extra(pool, *id, "request_available", None, false).await;
            }
        }
    }
    // songs: done when the library has a song of that title by that artist
    let songs: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
        "SELECT id, ext_id, title, creator FROM extra_requests WHERE kind = 'track' AND status NOT IN ('available', 'declined')",
    )
    .fetch_all(pool)
    .await?;
    if !songs.is_empty() {
        let list: Vec<Song> = songs
            .iter()
            .map(|(_, id, title, creator)| Song {
                id: id.clone(),
                title: title.clone(),
                artist: creator.clone().unwrap_or_default(),
                album: None,
                seconds: None,
                cover: None,
                position: None,
            })
            .collect();
        let have = have_songs(pool, &list).await?;
        let done: Vec<i64> = songs
            .iter()
            .zip(have)
            .filter(|(_, h)| *h)
            .map(|(s, _)| s.0)
            .collect();
        if !done.is_empty() {
            sqlx::query(
                "UPDATE extra_requests SET status = 'available', detail = NULL, next_try_at = NULL, updated_at = now() WHERE id = ANY($1)",
            )
            .bind(&done)
            .execute(pool)
            .await?;
            for id in &done {
                notify_extra(pool, *id, "request_available", None, false).await;
            }
        }
    }
    // an artist request is done when all its albums are
    let artists: Vec<i64> = sqlx::query_scalar(
        "UPDATE extra_requests p SET status = 'available', updated_at = now()
          WHERE p.kind = 'artist' AND p.status IN ('approved', 'searching', 'sent')
            AND NOT EXISTS (SELECT 1 FROM extra_requests c WHERE c.parent_id = p.id AND c.status NOT IN ('available', 'declined'))
            AND EXISTS (SELECT 1 FROM extra_requests c WHERE c.parent_id = p.id)
          RETURNING p.id",
    )
    .fetch_all(pool)
    .await?;
    for id in artists {
        notify_extra(pool, id, "request_available", None, false).await;
    }
    let Some(f) = crate::requests::fulfiller(pool).await? else {
        return Ok(());
    };
    watch_artists(pool, f.auto_approve).await;
    let jobs: Vec<Job> = sqlx::query_as(
        "SELECT id, kind, title, creator, album, status, tried, attempts FROM extra_requests
          WHERE kind IN ('album', 'track') AND (status IN ('approved', 'searching', 'sent', 'failed')) AND (next_try_at IS NULL OR next_try_at <= now())
            AND NOT (status = 'failed' AND attempts >= $1)
          ORDER BY updated_at LIMIT 2",
    )
    .bind(MAX_ATTEMPTS)
    .fetch_all(pool)
    .await?;
    for job in jobs {
        if job.status == "approved" {
            notify_extra(pool, job.id, "request_searching", None, false).await;
        }
        let artist = job.creator.clone().unwrap_or_default();
        let tried: Vec<String> = serde_json::from_value(job.tried.clone()).unwrap_or_default();
        let mut found = None;
        // a song: its own release (a single) first, then the album it's on
        let mut wanted: Vec<String> = vec![job.title.clone()];
        if job.kind == "track" {
            if let Some(al) = job
                .album
                .as_ref()
                .filter(|a| match_key(a) != match_key(&job.title))
            {
                wanted.push(al.clone());
            }
        }
        'search: for name in &wanted {
            for (cat, extra) in [(CAT_LOSSLESS, "flac"), (CAT_MP3, "320"), (CAT_LOSSLESS, "")] {
                let q = format!("{artist} {name} {extra}");
                match crate::fulfil::search_in(&f.indexer, q.trim(), cat).await {
                    Ok(rs) => {
                        if let Some((r, fmt)) = pick(&rs, &artist, name, &tried) {
                            found = Some((r.clone(), fmt));
                            break 'search;
                        }
                    }
                    Err(e) => {
                        tracing::warn!(album = %name, "music search: {e}");
                        break 'search;
                    }
                }
            }
        }
        let attempts = job.attempts + 1;
        let backoff = |n: i32| {
            chrono::Duration::hours(match n {
                0..=1 => 1,
                2 => 6,
                _ => 24,
            })
        };
        match found {
            Some((r, fmt)) => match crate::fulfil::send_as(&f.client, &r, Some("music")).await {
                Ok(()) => {
                    let mut t = tried.clone();
                    t.push(r.title.clone());
                    sqlx::query(
                        "UPDATE extra_requests SET status = 'sent', detail = $2, tried = $3, attempts = $4,
                                next_try_at = now() + make_interval(hours => $5), updated_at = now() WHERE id = $1",
                    )
                    .bind(job.id)
                    .bind(format!("Sent {} ({})", r.title, if fmt == Format::Flac { "FLAC" } else { "MP3 320" }))
                    .bind(json!(t))
                    .bind(attempts)
                    .bind(ARRIVAL_HOURS as i32)
                    .execute(pool)
                    .await?;
                    if job.status != "sent" {
                        notify_extra(pool, job.id, "request_downloading", None, false).await;
                    }
                }
                Err(e) => {
                    sqlx::query("UPDATE extra_requests SET status = 'failed', detail = $2, attempts = $3, next_try_at = now() + $4, updated_at = now() WHERE id = $1")
                        .bind(job.id)
                        .bind(format!("The download client refused it: {e}"))
                        .bind(attempts)
                        .bind(backoff(attempts))
                        .execute(pool)
                        .await?;
                    if job.status != "failed" {
                        notify_extra(pool, job.id, "request_failed", None, false).await;
                    }
                }
            },
            None => {
                let status = if attempts >= MAX_ATTEMPTS {
                    "failed"
                } else {
                    "searching"
                };
                let detail = if job.status == "sent" {
                    "What was sent never arrived; looking for another release"
                } else {
                    "No FLAC or MP3 320 release found yet; trying again later"
                };
                sqlx::query("UPDATE extra_requests SET status = $2, detail = $3, attempts = $4, next_try_at = now() + $5, updated_at = now() WHERE id = $1")
                    .bind(job.id)
                    .bind(status)
                    .bind(detail)
                    .bind(attempts)
                    .bind(backoff(attempts))
                    .execute(pool)
                    .await?;
                if status == "failed" && job.status != "failed" {
                    notify_extra(pool, job.id, "request_failed", None, false).await;
                }
            }
        }
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Watched {
    id: i64,
    ext_id: String,
    user_id: i64,
    profile_id: Option<i64>,
    status: String,
    created_at: chrono::DateTime<chrono::Utc>,
}

/// Watched artists, once a day: albums released since the artist was requested are requested too.
async fn watch_artists(pool: &PgPool, auto: bool) {
    let due: Vec<Watched> = sqlx::query_as(
        "SELECT id, ext_id, user_id, profile_id, status, created_at FROM extra_requests
          WHERE kind = 'artist' AND watch AND status <> 'declined'
            AND (checked_at IS NULL OR checked_at < now() - make_interval(hours => $1))
          ORDER BY checked_at NULLS FIRST LIMIT 1",
    )
    .bind(WATCH_EVERY_HOURS as i32)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    for Watched {
        id,
        ext_id: mbid,
        user_id: user,
        profile_id: profile,
        status,
        created_at: since,
    } in due
    {
        let _ = sqlx::query("UPDATE extra_requests SET checked_at = now() WHERE id = $1")
            .bind(id)
            .execute(pool)
            .await;
        let Ok(albums) = studio_albums(&mbid).await else {
            continue;
        };
        let since_year = chrono::Datelike::year(&since);
        let child = if auto || status != "pending" {
            "approved"
        } else {
            "pending"
        };
        for al in albums
            .iter()
            .filter(|a| a.year.is_some_and(|y| y >= since_year))
        {
            let _ = sqlx::query(
                "INSERT INTO extra_requests (kind, ext_id, title, creator, year, cover, parent_id, user_id, profile_id, status)
                 VALUES ('album', $1, $2, $3, $4, $5, $6, $7, $8, $9)
                 ON CONFLICT DO NOTHING",
            )
            .bind(&al.mbid)
            .bind(&al.title)
            .bind(&al.artist)
            .bind(al.year)
            .bind(cover_of(&al.mbid))
            .bind(id)
            .bind(user)
            .bind(profile)
            .bind(child)
            .execute(pool)
            .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_requests_make_admin_only_events_naming_the_requester() {
        let ev = extra_event(
            "request_downloading",
            7,
            "album",
            "OK Computer",
            Some("Radiohead"),
            None,
            "ann",
            None,
        )
        .unwrap();
        assert_eq!(ev.subject, "Downloading: OK Computer by Radiohead");
        assert!(ev.recipients.is_empty());
        assert_eq!(ev.vars["requestedBy_username"], "ann");
        assert!(ev.vars["channel_message"].contains("ann"));
        let a = extra_event(
            "request_approved",
            8,
            "artist",
            "Radiohead",
            Some("Radiohead"),
            None,
            "ann",
            Some(1),
        )
        .unwrap();
        assert_eq!(a.subject, "Approved: Radiohead");
        assert!(extra_event("request_pending", 1, "album", "x", None, None, "a", None).is_none());
    }

    fn r(title: &str, seeders: u32) -> Release {
        Release {
            title: title.into(),
            seeders,
            magnet: Some("magnet:?xt=urn:btih:x".into()),
            ..Default::default()
        }
    }

    #[test]
    fn flac_first_then_mp3_320_and_never_the_wrong_album() {
        let rs = vec![
            r("Radiohead - OK Computer (1997) [MP3 320]", 50),
            r("Radiohead - OK Computer OKNOTOK [FLAC]", 90),
            r("Radiohead - OK Computer (1997) FLAC 24bit", 12),
            r("Radiohead - Discography 1993-2016 FLAC", 400),
            r("Radiohead - OK Computer MP3 V0", 80),
            r("Coldplay - Parachutes FLAC", 300),
        ];
        let (best, fmt) = pick(&rs, "Radiohead", "OK Computer", &[]).unwrap();
        assert_eq!(fmt, Format::Flac);
        assert_eq!(
            best.title, "Radiohead - OK Computer OKNOTOK [FLAC]",
            "most seeded FLAC that names it"
        );
        let tried = vec![
            best.title.clone(),
            "Radiohead - OK Computer (1997) FLAC 24bit".to_string(),
        ];
        let (next, fmt) = pick(&rs, "Radiohead", "OK Computer", &tried).unwrap();
        assert_eq!(
            (next.title.as_str(), fmt),
            ("Radiohead - OK Computer (1997) [MP3 320]", Format::Mp3_320)
        );
        assert!(pick(&rs, "Radiohead", "Kid A", &[]).is_none());
        assert!(
            pick(
                &[r("The Beatles - Abbey Road FLAC", 0)],
                "The Beatles",
                "Abbey Road",
                &[]
            )
            .is_none(),
            "no seeders"
        );
        assert!(
            pick(
                &[r("Beatles - Abbey Road (2019 Mix) FLAC", 3)],
                "The Beatles",
                "Abbey Road",
                &[]
            )
            .is_some(),
            "'the' is optional"
        );
    }

    #[test]
    fn songs_match_without_their_version_notes() {
        assert_eq!(
            song_key("Around the World (Radio Edit)"),
            song_key("Around the World")
        );
        assert_eq!(
            song_key("One More Time - Remastered 2021"),
            song_key("one more time")
        );
        assert_ne!(song_key("Get Lucky"), song_key("Lose Yourself to Dance"));
    }

    #[test]
    fn deezer_songs_read_right() {
        let v = json!({"id": 3135556, "title": "Harder, Better, Faster, Stronger", "duration": 224,
            "artist": {"name": "Daft Punk"}, "album": {"title": "Discovery", "cover_xl": "https://e/x.jpg"}});
        let s = song_from_deezer(&v).unwrap();
        assert_eq!(s.id, "dz:3135556");
        assert_eq!(
            (s.artist.as_str(), s.album.as_deref(), s.seconds),
            ("Daft Punk", Some("Discovery"), Some(224))
        );
    }

    #[test]
    fn musicbrainz_release_groups_read_right() {
        let v = json!({
            "id": "b1392450-e666-3926-a536-22c65f834433", "title": "OK Computer", "primary-type": "Album",
            "secondary-types": [], "first-release-date": "1997-05-21",
            "artist-credit": [{"name": "Radiohead", "joinphrase": "", "artist": {"id": "a74b1b7f-71a5-4011-9441-d0b5e4122711"}}]
        });
        let a = album_from(&v).unwrap();
        assert_eq!(
            (a.title.as_str(), a.artist.as_str(), a.year, a.studio),
            ("OK Computer", "Radiohead", Some(1997), true)
        );
        assert_eq!(
            a.artist_mbid.as_deref(),
            Some("a74b1b7f-71a5-4011-9441-d0b5e4122711")
        );
        let live = json!({"id": "x", "title": "I Might Be Wrong", "primary-type": "Album", "secondary-types": ["Live"], "artist-credit": []});
        assert!(!album_from(&live).unwrap().studio);
        let duet = json!({"id": "y", "title": "Under Pressure", "primary-type": "Single",
            "artist-credit": [{"name": "Queen", "joinphrase": " & "}, {"name": "David Bowie", "joinphrase": ""}]});
        assert_eq!(album_from(&duet).unwrap().artist, "Queen & David Bowie");
    }
}
