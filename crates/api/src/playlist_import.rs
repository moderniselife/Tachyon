//! Playlist import: a person pastes the link of a playlist from another service (YouTube and
//! YouTube Music today), and the server builds a Tachyon music playlist from it. Songs the library
//! has go in at once; the others are looked up on MusicBrainz and requested through the music
//! request pipeline (which hands them to SchroDrive), and join the playlist, in their place, when
//! they arrive. Nothing needs doing by hand: the queue lives in the database, so a playlist longer
//! than the daily limit carries on over the following days, and a restart loses nothing.
//!
//! Each import can also keep following its source (`sync_mode`): add new songs only, or add and
//! remove so the playlist matches. A background pass re-reads the source every few hours.
//!
//! Other services plug in through [`Source`]: it names the service, recognises its links and
//! lists a playlist's songs.

use std::collections::HashSet;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;
use tachyon_media::names::match_key;

use crate::admin::AdminAuthed;
use crate::error::ApiError;
use crate::{ApiState, Authed};

const SETTING: &str = "playlist_import";
/// Name of a playlist until the source's own name is known.
const DEFAULT_NAME: &str = "Imported playlist";
/// New imports a person may start an hour, and how many may be fetching or working at once.
const PER_HOUR: i64 = 6;
const ACTIVE_MAX: i64 = 3;
/// Songs looked up on MusicBrainz in one pass over an import (it allows about one a second).
const MATCH_PER_PASS: i64 = 20;

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/music/imports", get(list).post(create))
        .route("/music/imports/:id", get(detail).put(update).delete(remove))
}

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/playlist-import", get(admin_get).put(admin_put))
        .route(
            "/users/:id/playlist-import-limit",
            axum::routing::put(admin_user_limit),
        )
}

// ---------- settings and limits ----------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub enabled: bool,
    /// Songs one person's imports may request in 24 hours (a person's own limit overrides it).
    pub daily_limit: i32,
    /// Longest playlist taken; the rest is left out and the person is told.
    pub max_tracks: i32,
    /// How often an import that follows its source reads it again.
    pub sync_hours: i32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            daily_limit: 200,
            max_tracks: 2000,
            sync_hours: 6,
        }
    }
}

impl Settings {
    fn clamped(mut self) -> Self {
        self.daily_limit = self.daily_limit.clamp(0, 100_000);
        self.max_tracks = self.max_tracks.clamp(1, 10_000);
        self.sync_hours = self.sync_hours.clamp(1, 168);
        self
    }
}

async fn settings(pool: &PgPool) -> Settings {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
        .bind(SETTING)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    v.and_then(|v| serde_json::from_value::<Settings>(v).ok())
        .unwrap_or_default()
        .clamped()
}

/// What one person may request a day: their own limit if the admin set one, else the server's.
pub fn effective_limit(server_default: i32, user: Option<i32>) -> i64 {
    i64::from(user.unwrap_or(server_default).max(0))
}

/// How many queued songs may be requested now: what's left of the limit, never more than waiting.
pub fn batch_size(limit: i64, used: i64, waiting: i64) -> i64 {
    waiting.min((limit - used).max(0)).max(0)
}

/// Days a queue of `waiting` songs takes at `limit` a day (none when the limit is 0).
pub fn days_needed(waiting: i64, limit: i64) -> Option<i64> {
    (limit > 0).then(|| (waiting + limit - 1) / limit)
}

struct Allowance {
    limit: i64,
    used: i64,
    /// When the oldest request in the last 24 hours stops counting.
    resumes_at: Option<chrono::DateTime<chrono::Utc>>,
}

async fn allowance(pool: &PgPool, user: i64, s: &Settings) -> Result<Allowance, ApiError> {
    let over: Option<i32> =
        sqlx::query_scalar("SELECT playlist_import_limit FROM users WHERE id = $1")
            .bind(user)
            .fetch_optional(pool)
            .await?
            .flatten();
    let (used, oldest): (i64, Option<chrono::DateTime<chrono::Utc>>) = sqlx::query_as(
        "SELECT count(*), min(at) FROM playlist_import_usage WHERE user_id = $1 AND at > now() - interval '24 hours'",
    )
    .bind(user)
    .fetch_one(pool)
    .await?;
    Ok(Allowance {
        limit: effective_limit(s.daily_limit, over),
        used,
        resumes_at: oldest.map(|o| o + chrono::Duration::hours(24)),
    })
}

// ---------- sources ----------

/// A service a playlist can be imported from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    YouTube,
}

/// One song of a source playlist as the source shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct SrcItem {
    pub id: String,
    pub title: String,
    pub channel: Option<String>,
}

/// A source playlist: its name and songs.
pub struct SrcList {
    pub title: Option<String>,
    pub items: Vec<SrcItem>,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::YouTube => "youtube",
        }
    }

    /// Which service a link is from, and the playlist's id there. Only links to the service's own
    /// sites are accepted: the address that is fetched is built from the id, never taken from
    /// the link.
    pub fn parse(raw: &str) -> Result<(Source, String), String> {
        parse_youtube(raw).map(|id| (Source::YouTube, id))
    }

    async fn fetch(self, state: &ApiState, id: &str, max: usize) -> Result<SrcList, String> {
        match self {
            Source::YouTube => {
                let yt = state
                    .youtube
                    .clone()
                    .ok_or("YouTube isn't set up on this server.")?;
                let got = yt.playlist(id, max + 1).await.map_err(|e| match e {
                    tachyon_youtube::YtError::Timeout => {
                        "YouTube took too long to answer. It will try again later.".to_string()
                    }
                    tachyon_youtube::YtError::BadRequest(m) => m,
                    _ => "Couldn't read that playlist. Is it public (or unlisted)?".to_string(),
                })?;
                Ok(SrcList {
                    title: got.value.title.clone(),
                    items: got
                        .value
                        .entries
                        .iter()
                        .map(|e| SrcItem {
                            id: e.id.clone(),
                            title: e.title.clone(),
                            channel: e.channel.clone(),
                        })
                        .collect(),
                })
            }
        }
    }
}

const YT_HOSTS: [&str; 5] = [
    "youtube.com",
    "www.youtube.com",
    "m.youtube.com",
    "music.youtube.com",
    "youtu.be",
];

/// The playlist id in a YouTube or YouTube Music link (`/playlist?list=`, `/watch?v=..&list=..`,
/// `youtu.be/..?list=..`).
pub fn parse_youtube(raw: &str) -> Result<String, String> {
    let sorry = || "That doesn't look like a YouTube playlist link.".to_string();
    let t = raw.trim();
    if t.is_empty() || t.len() > 600 || t.chars().any(|c| c.is_control() || c == ' ') {
        return Err(sorry());
    }
    let lower = t.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("https://") {
        &t[t.len() - r.len()..]
    } else if let Some(r) = lower.strip_prefix("http://") {
        &t[t.len() - r.len()..]
    } else if lower.contains("://") {
        return Err(sorry());
    } else {
        t
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = rest[..end].to_ascii_lowercase();
    // no user names, ports or look-alike hosts
    if !YT_HOSTS.contains(&host.as_str()) {
        return Err(sorry());
    }
    let after = &rest[end..];
    let after = after.split('#').next().unwrap_or("");
    let query = after.split_once('?').map(|q| q.1).unwrap_or("");
    let list = query
        .split('&')
        .find_map(|kv| kv.strip_prefix("list="))
        .ok_or_else(|| "That link has no playlist in it (it needs list=...).".to_string())?;
    if !tachyon_youtube::model::valid_playlist_id(list) {
        return Err(sorry());
    }
    if list.starts_with("RD") {
        return Err(
            "That is a YouTube Mix, which changes every time. Open a real playlist and copy its link."
                .into(),
        );
    }
    if matches!(list, "WL" | "LL" | "LM") {
        return Err("Watch Later and Liked videos are private. Make a playlist from them first, set to unlisted or public.".into());
    }
    Ok(list.to_string())
}

// ---------- cleaning video titles ----------

#[derive(Debug, Clone, PartialEq)]
pub struct Cleaned {
    pub artist: Option<String>,
    pub track: String,
}

const NOISE: [&str; 22] = [
    "official",
    "video",
    "audio",
    "lyrics",
    "lyric",
    "visualizer",
    "visualiser",
    "hd",
    "hq",
    "4k",
    "1080p",
    "720p",
    "mv",
    "explicit",
    "clip",
    "remastered",
    "remaster",
    "letra",
    "subtitulado",
    "sub",
    "music",
    "version",
];
const FEAT: [&str; 4] = ["feat", "ft", "featuring", "with"];
/// Trailing words that aren't part of a name, lowercase.
const TAILS: [&str; 14] = [
    "official music video",
    "official video",
    "official audio",
    "official lyric video",
    "lyric video",
    "music video",
    "with lyrics",
    "lyrics",
    "audio",
    "hd",
    "hq",
    "4k",
    "visualizer",
    "official",
];

fn tokens(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric() && c != '/')
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase())
        .collect()
}

/// A bracketed group is noise ("(Official Video)", "[Lyrics]") or a featured artist.
fn drop_group(inner: &str) -> bool {
    let t = tokens(inner);
    let Some(first) = t.first() else { return true };
    FEAT.contains(&first.as_str())
        || t.iter()
            .any(|w| NOISE.contains(&w.as_str()) || w == "m/v" || w == "full")
            && t.iter().all(|w| {
                NOISE.contains(&w.as_str())
                    || [
                        "m/v", "full", "song", "with", "and", "new", "the", "of", "a", "from",
                    ]
                    .contains(&w.as_str())
                    || w.chars().all(|c| c.is_ascii_digit())
            })
}

fn strip_groups(s: &str) -> String {
    let cs: Vec<char> = s.chars().collect();
    let close = |c: char| match c {
        '(' => Some(')'),
        '[' => Some(']'),
        '【' => Some('】'),
        '{' => Some('}'),
        _ => None,
    };
    let mut out = String::new();
    let mut i = 0;
    while i < cs.len() {
        if let Some(cl) = close(cs[i]) {
            if let Some(j) = cs[i + 1..].iter().position(|c| *c == cl).map(|p| p + i + 1) {
                let inner: String = cs[i + 1..j].iter().collect();
                if drop_group(&inner) {
                    i = j + 1;
                    continue;
                }
            }
        }
        out.push(cs[i]);
        i += 1;
    }
    out
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "Name feat. Other" and "Name ft Other" without the featured part.
fn cut_feat(s: &str) -> String {
    let l = s.to_lowercase();
    let mut cut = s.len();
    for m in [
        " feat. ",
        " feat ",
        " ft. ",
        " ft ",
        " featuring ",
        " (feat",
        " (ft",
    ] {
        if let Some(p) = l.find(m) {
            cut = cut.min(p);
        }
    }
    s[..cut].trim().to_string()
}

fn strip_tails(s: &str) -> String {
    let mut s = squash(s);
    loop {
        let l = s.to_lowercase();
        let Some(t) = TAILS.iter().find(|t| {
            l.ends_with(*t) && {
                let head = &l[..l.len() - t.len()];
                head.is_empty() || head.ends_with(' ') || head.ends_with('-')
            }
        }) else {
            break;
        };
        s = s[..s.len() - t.len()]
            .trim_end_matches([' ', '-', '|', ':'])
            .to_string();
    }
    s
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    for (a, b) in [('"', '"'), ('\'', '\''), ('“', '”'), ('‘', '’')] {
        if s.len() > 2 && s.starts_with(a) && s.ends_with(b) {
            return s[a.len_utf8()..s.len() - b.len_utf8()].trim().to_string();
        }
    }
    s.to_string()
}

/// A channel name as an artist: "Name - Topic" and "NameVEVO" are Name.
fn channel_artist(channel: &str) -> (String, bool) {
    let c = channel.trim();
    if let Some(a) = c.strip_suffix(" - Topic") {
        return (a.trim().to_string(), true);
    }
    let mut a = c.to_string();
    for suffix in ["VEVO", "Vevo", " Official", " official", "Official"] {
        if let Some(x) = a.strip_suffix(suffix) {
            a = x.trim().to_string();
        }
    }
    (a, false)
}

/// The first artist of "A & B", "A x B", "A, B" and "A feat. B": what to search for.
pub fn primary_artist(artist: &str) -> String {
    let a = cut_feat(artist);
    let mut cut = a.len();
    for m in [
        " & ", " x ", " X ", ", ", " and ", " + ", " y ", " vs. ", " vs ",
    ] {
        if let Some(p) = a.find(m) {
            cut = cut.min(p);
        }
    }
    a[..cut].trim().to_string()
}

/// A video's title and channel as an artist and a song name.
pub fn clean_title(title: &str, channel: Option<&str>) -> Cleaned {
    let raw = squash(title);
    let mut s = raw
        .replace(" – ", " - ")
        .replace(" — ", " - ")
        .replace(" ｜ ", " | ")
        .replace('｜', "|");
    for sep in [" | ", " // "] {
        if let Some(p) = s.find(sep) {
            s.truncate(p);
        }
    }
    let s = strip_tails(&strip_groups(&s));
    let (from_channel, topic) = channel.map(channel_artist).unwrap_or_default();
    let from_channel = Some(from_channel).filter(|c| !c.is_empty());
    let (artist, track) = match s.split_once(" - ") {
        Some((a, t)) if !a.trim().is_empty() && !t.trim().is_empty() => {
            (Some(a.trim().to_string()), t.trim().to_string())
        }
        _ => (from_channel.clone(), s.clone()),
    };
    let _ = topic;
    let artist = artist
        .map(|a| unquote(&cut_feat(&a)))
        .filter(|a| !a.is_empty());
    let track = strip_tails(&unquote(&cut_feat(&track)));
    Cleaned {
        artist,
        track: if track.is_empty() { raw } else { track },
    }
}

// ---------- the diff a sync makes ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncMode {
    Off,
    Add,
    Mirror,
}

impl SyncMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "off" => Some(Self::Off),
            "add" => Some(Self::Add),
            "mirror" => Some(Self::Mirror),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Add => "add",
            Self::Mirror => "mirror",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Diff {
    /// Source ids not imported yet, in source order.
    pub add: Vec<String>,
    /// Imported ids the source no longer has (only when the playlist should match it).
    pub remove: Vec<String>,
}

/// What a re-read of the source changes. A source that came back empty removes nothing: that is
/// more likely a failed read than a person emptying the playlist.
pub fn diff(have: &[String], source: &[String], mode: SyncMode) -> Diff {
    let have_set: HashSet<&str> = have.iter().map(String::as_str).collect();
    let src_set: HashSet<&str> = source.iter().map(String::as_str).collect();
    let mut seen = HashSet::new();
    let add = source
        .iter()
        .filter(|s| !have_set.contains(s.as_str()) && seen.insert(s.as_str()))
        .cloned()
        .collect();
    let remove = if mode == SyncMode::Mirror && !source.is_empty() {
        have.iter()
            .filter(|h| !src_set.contains(h.as_str()))
            .cloned()
            .collect()
    } else {
        vec![]
    };
    Diff { add, remove }
}

// ---------- progress ----------

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub total: i64,
    pub ready: i64,
    /// Asked for; they join the playlist when they arrive.
    pub requested: i64,
    /// Found, waiting for the daily limit.
    pub queued: i64,
    /// Not looked up yet.
    pub finding: i64,
    /// No match, declined or no download found.
    pub not_found: i64,
}

/// "52 of 800 ready, 148 requested, 600 waiting for tomorrow".
pub fn progress_text(p: &Progress) -> String {
    let mut t = format!("{} of {} ready", p.ready, p.total);
    if p.requested > 0 {
        t += &format!(", {} requested", p.requested);
    }
    if p.queued > 0 {
        t += &format!(", {} waiting for tomorrow", p.queued);
    }
    if p.finding > 0 {
        t += &format!(", {} still being looked up", p.finding);
    }
    if p.not_found > 0 {
        t += &format!(", {} not found", p.not_found);
    }
    t
}

/// What to tell a person whose import is held back by the daily limit.
pub fn limit_text(queued: i64, limit: i64) -> Option<String> {
    if queued == 0 {
        return None;
    }
    Some(match days_needed(queued, limit) {
        None => format!("Your limit is 0 songs a day, so {queued} can't be requested. Ask the server's admin."),
        Some(d) => format!(
            "Today's limit of {limit} songs is used up. The other {queued} will be requested automatically over the next {d} day{} and added to your playlist. You don't need to do anything.",
            if d == 1 { "" } else { "s" }
        ),
    })
}

async fn progress(pool: &PgPool, import: i64) -> Result<Progress, ApiError> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT status, count(*) FROM playlist_import_items WHERE import_id = $1 GROUP BY status",
    )
    .bind(import)
    .fetch_all(pool)
    .await?;
    let mut p = Progress::default();
    for (s, n) in rows {
        p.total += n;
        match s.as_str() {
            "ready" => p.ready += n,
            "requested" => p.requested += n,
            "queued" => p.queued += n,
            "new" => p.finding += n,
            _ => p.not_found += n,
        }
    }
    Ok(p)
}

// ---------- the import itself ----------

#[derive(sqlx::FromRow, Clone)]
struct Import {
    id: i64,
    user_id: i64,
    profile_id: i64,
    playlist_id: i64,
    source: String,
    source_id: String,
    url: String,
    title: Option<String>,
    sync_mode: String,
    state: String,
    error: Option<String>,
    truncated: bool,
    last_synced_at: Option<chrono::DateTime<chrono::Utc>>,
}

const IMPORT_COLS: &str = "id, user_id, profile_id, playlist_id, source, source_id, url, title, sync_mode, state, error, truncated, last_synced_at";

/// The service an import came from (the `source` column; only YouTube today).
fn source_of(_name: &str) -> Source {
    Source::YouTube
}

fn is_private_or_deleted(title: &str) -> bool {
    let l = title.to_lowercase();
    l.contains("[private video]")
        || l.contains("[deleted video]")
        || l == "private video"
        || l == "deleted video"
}

/// Put a source's songs into the import: new ones are added (not found if the video is gone),
/// the order follows the source, and, when the playlist should match it, songs the source no
/// longer has leave the Tachyon playlist (the library's files stay). Returns (added, removed).
pub async fn apply_source(
    pool: &PgPool,
    import: i64,
    items: &[SrcItem],
    mode: SyncMode,
) -> Result<(usize, usize), ApiError> {
    let have: Vec<String> = sqlx::query_scalar(
        "SELECT source_item FROM playlist_import_items WHERE import_id = $1 ORDER BY position",
    )
    .bind(import)
    .fetch_all(pool)
    .await?;
    let mut seen = HashSet::new();
    let items: Vec<&SrcItem> = items
        .iter()
        .filter(|i| seen.insert(i.id.as_str()))
        .collect();
    let ids: Vec<String> = items.iter().map(|i| i.id.clone()).collect();
    let d = diff(&have, &ids, mode);
    let add: HashSet<&str> = d.add.iter().map(String::as_str).collect();
    for it in items.iter().filter(|i| add.contains(i.id.as_str())) {
        if is_private_or_deleted(&it.title) {
            sqlx::query(
                "INSERT INTO playlist_import_items (import_id, position, source_item, source_title, source_channel, status, reason)
                 VALUES ($1, 0, $2, $3, $4, 'not_found', 'This video is private or deleted.') ON CONFLICT DO NOTHING",
            )
            .bind(import)
            .bind(&it.id)
            .bind(&it.title)
            .bind(&it.channel)
            .execute(pool)
            .await?;
            continue;
        }
        let c = clean_title(&it.title, it.channel.as_deref());
        sqlx::query(
            "INSERT INTO playlist_import_items (import_id, position, source_item, source_title, source_channel, artist, track)
             VALUES ($1, 0, $2, $3, $4, $5, $6) ON CONFLICT DO NOTHING",
        )
        .bind(import)
        .bind(&it.id)
        .bind(&it.title)
        .bind(&it.channel)
        .bind(&c.artist)
        .bind(&c.track)
        .execute(pool)
        .await?;
    }
    // the source's order
    sqlx::query(
        "UPDATE playlist_import_items i SET position = u.ord::int
           FROM unnest($2::text[]) WITH ORDINALITY AS u(id, ord)
          WHERE i.import_id = $1 AND i.source_item = u.id",
    )
    .bind(import)
    .bind(&ids)
    .execute(pool)
    .await?;
    let removed = d.remove.len();
    if removed > 0 {
        sqlx::query(
            "DELETE FROM music_playlist_items WHERE id IN
               (SELECT playlist_item_id FROM playlist_import_items WHERE import_id = $1 AND source_item = ANY($2) AND playlist_item_id IS NOT NULL)",
        )
        .bind(import)
        .bind(&d.remove)
        .execute(pool)
        .await?;
        sqlx::query(
            "DELETE FROM playlist_import_items WHERE import_id = $1 AND source_item = ANY($2)",
        )
        .bind(import)
        .bind(&d.remove)
        .execute(pool)
        .await?;
    }
    if !d.add.is_empty() || removed > 0 {
        sqlx::query("UPDATE music_playlists SET updated_at = now() WHERE id = (SELECT playlist_id FROM playlist_imports WHERE id = $1)")
            .bind(import)
            .execute(pool)
            .await?;
    }
    Ok((d.add.len(), removed))
}

/// The library file of each wanted song: by MusicBrainz id, else by artist and song name.
pub async fn lookup_library(
    pool: &PgPool,
    wanted: &[(Option<String>, String, Option<String>)],
) -> Result<Vec<Option<i64>>, ApiError> {
    let artists: Vec<String> = wanted
        .iter()
        .filter_map(|w| w.0.as_deref())
        .map(|a| match_key(&primary_artist(a)))
        .collect();
    let mbids: Vec<String> = wanted.iter().filter_map(|w| w.2.clone()).collect();
    let rows: Vec<(i64, Option<String>, String, String)> = sqlx::query_as(
        "SELECT t.file_id, t.mbid, ar.match_key, t.title
           FROM music_tracks t JOIN music_artists ar ON ar.id = t.artist_id
          WHERE ar.match_key = ANY($1) OR t.mbid = ANY($2)
          ORDER BY t.file_id",
    )
    .bind(&artists)
    .bind(&mbids)
    .fetch_all(pool)
    .await?;
    Ok(wanted
        .iter()
        .map(|(artist, track, mbid)| {
            if let Some(m) = mbid {
                if let Some(r) = rows.iter().find(|r| r.1.as_deref() == Some(m.as_str())) {
                    return Some(r.0);
                }
            }
            let a = match_key(&primary_artist(artist.as_deref()?));
            let k = crate::music_requests::song_key(track);
            rows.iter()
                .find(|r| {
                    (r.2 == a
                        || r.2.starts_with(&format!("{a} "))
                        || a.starts_with(&format!("{} ", r.2)))
                        && crate::music_requests::song_key(&r.3) == k
                })
                .map(|r| r.0)
        })
        .collect())
}

/// Put a song in its place in the playlist: right after the nearest earlier song of the source
/// that is already there. The item is then ready.
async fn place(
    pool: &PgPool,
    import: &Import,
    item: i64,
    position: i32,
    file: i64,
) -> Result<(), ApiError> {
    let mut tx = pool.begin().await?;
    let exists: Option<i64> =
        sqlx::query_scalar("SELECT id FROM music_playlists WHERE id = $1 FOR UPDATE")
            .bind(import.playlist_id)
            .fetch_optional(&mut *tx)
            .await?;
    if exists.is_none() {
        return Ok(());
    }
    let already: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM music_playlist_items WHERE playlist_id = $1 AND file_id = $2 LIMIT 1",
    )
    .bind(import.playlist_id)
    .bind(file)
    .fetch_optional(&mut *tx)
    .await?;
    let new_item = if let Some(i) = already {
        i
    } else {
        let prev: Option<i32> = sqlx::query_scalar(
            "SELECT max(pi.position) FROM playlist_import_items ii
               JOIN music_playlist_items pi ON pi.id = ii.playlist_item_id
              WHERE ii.import_id = $1 AND ii.position < $2 AND pi.playlist_id = $3",
        )
        .bind(import.id)
        .bind(position)
        .bind(import.playlist_id)
        .fetch_one(&mut *tx)
        .await?;
        let at = prev.map_or(0, |p| p + 1);
        sqlx::query("UPDATE music_playlist_items SET position = position + 1 WHERE playlist_id = $1 AND position >= $2")
            .bind(import.playlist_id)
            .bind(at)
            .execute(&mut *tx)
            .await?;
        sqlx::query_scalar(
            "INSERT INTO music_playlist_items (playlist_id, file_id, position) VALUES ($1, $2, $3) RETURNING id",
        )
        .bind(import.playlist_id)
        .bind(file)
        .bind(at)
        .fetch_one(&mut *tx)
        .await?
    };
    sqlx::query(
        "UPDATE playlist_import_items SET status = 'ready', reason = NULL, file_id = $2, playlist_item_id = $3 WHERE id = $1",
    )
    .bind(item)
    .bind(file)
    .bind(if already.is_some() { None } else { Some(new_item) })
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE music_playlists SET updated_at = now() WHERE id = $1")
        .bind(import.playlist_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Songs the library has now (new, queued or requested ones) join the playlist. Returns how many.
#[allow(clippy::type_complexity)]
async fn resolve_arrivals(pool: &PgPool, import: &Import) -> Result<usize, ApiError> {
    let open: Vec<(i64, i32, Option<String>, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT id, position, artist, track, mbid FROM playlist_import_items
          WHERE import_id = $1 AND status IN ('new', 'queued', 'requested') ORDER BY position",
    )
    .bind(import.id)
    .fetch_all(pool)
    .await?;
    if open.is_empty() {
        return Ok(0);
    }
    let wanted: Vec<_> = open
        .iter()
        .map(|o| (o.2.clone(), o.3.clone().unwrap_or_default(), o.4.clone()))
        .collect();
    let found = lookup_library(pool, &wanted).await?;
    let mut n = 0;
    for (o, f) in open.iter().zip(found) {
        if let Some(file) = f {
            place(pool, import, o.0, o.1, file).await?;
            n += 1;
        }
    }
    Ok(n)
}

/// Requests that were declined or ran out of tries show on their item.
async fn refresh_requested(pool: &PgPool, import: i64) -> Result<(), ApiError> {
    sqlx::query(
        "UPDATE playlist_import_items i SET
                status = CASE WHEN r.status = 'declined' THEN 'declined'
                              WHEN r.status = 'failed' AND r.attempts >= $2 THEN 'failed'
                              ELSE i.status END,
                reason = CASE WHEN r.status = 'declined' THEN 'The request was declined.'
                              WHEN r.status = 'failed' AND r.attempts >= $2 THEN 'No download was found for this song.'
                              WHEN r.status = 'pending' THEN 'Waiting for an admin to approve it.'
                              ELSE NULL END
           FROM playlist_imports p, extra_requests r
          WHERE p.id = i.import_id AND i.import_id = $1 AND i.status = 'requested'
            AND r.kind = 'track' AND r.ext_id = i.mbid AND r.user_id = p.user_id
            AND coalesce(r.profile_id, 0) = p.profile_id",
    )
    .bind(import)
    .bind(crate::music_requests::MAX_ATTEMPTS)
    .execute(pool)
    .await?;
    Ok(())
}

/// Request as many queued songs as today's allowance lets through, in playlist order. Returns
/// how many were requested.
#[allow(clippy::type_complexity)]
async fn request_queued(
    pool: &PgPool,
    import: &Import,
    auto: bool,
    s: &Settings,
) -> Result<usize, ApiError> {
    let al = allowance(pool, import.user_id, s).await?;
    let waiting: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM playlist_import_items WHERE import_id = $1 AND status = 'queued'",
    )
    .bind(import.id)
    .fetch_one(pool)
    .await?;
    let n = batch_size(al.limit, al.used, waiting);
    if n == 0 {
        return Ok(0);
    }
    let rows: Vec<(i64, String, Option<String>, Option<String>, Option<String>, Option<String>)> =
        sqlx::query_as(
            "SELECT id, mbid, track, artist, album, cover FROM playlist_import_items
              WHERE import_id = $1 AND status = 'queued' AND mbid IS NOT NULL ORDER BY position LIMIT $2",
        )
        .bind(import.id)
        .bind(n)
        .fetch_all(pool)
        .await?;
    let status = if auto { "approved" } else { "pending" };
    for (id, mbid, track, artist, album, cover) in &rows {
        sqlx::query(
            "INSERT INTO extra_requests (kind, ext_id, title, creator, album, cover, user_id, profile_id, status)
             VALUES ('track', $1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (kind, ext_id, user_id, (coalesce(profile_id, 0))) DO UPDATE
                SET status = CASE WHEN extra_requests.status IN ('declined', 'failed') THEN EXCLUDED.status ELSE extra_requests.status END,
                    attempts = CASE WHEN extra_requests.status IN ('declined', 'failed') THEN 0 ELSE extra_requests.attempts END,
                    updated_at = now()",
        )
        .bind(mbid)
        .bind(track)
        .bind(artist)
        .bind(album)
        .bind(cover)
        .bind(import.user_id)
        .bind(import.profile_id)
        .bind(status)
        .execute(pool)
        .await?;
        sqlx::query("INSERT INTO playlist_import_usage (user_id) VALUES ($1)")
            .bind(import.user_id)
            .execute(pool)
            .await?;
        sqlx::query(
            "UPDATE playlist_import_items SET status = 'requested', reason = $2 WHERE id = $1",
        )
        .bind(id)
        .bind((!auto).then_some("Waiting for an admin to approve it."))
        .execute(pool)
        .await?;
    }
    Ok(rows.len())
}

struct Found {
    mbid: String,
    title: String,
    artist: String,
    album: Option<String>,
    cover: Option<String>,
}

/// The best MusicBrainz recording for a cleaned title, if one fits.
#[allow(clippy::type_complexity)]
pub fn pick_recording(
    v: &Value,
    artist: Option<&str>,
    track: &str,
) -> Option<(String, String, String, Option<String>, Option<String>)> {
    let want = crate::music_requests::song_key(track);
    let wa = artist.map(|a| match_key(&primary_artist(a)));
    let t = match_key(track);
    for r in v.get("recordings")?.as_array()? {
        let title = r.get("title").and_then(Value::as_str)?;
        let disamb = r
            .get("disambiguation")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_lowercase();
        if ["live", "karaoke", "cover", "demo", "tribute"]
            .iter()
            .any(|w| disamb.contains(w) && !track.to_lowercase().contains(w))
        {
            continue;
        }
        if crate::music_requests::song_key(title) != want && match_key(title) != t {
            continue;
        }
        let credit = crate::music_requests::album_from(
            &json!({ "id": "", "title": "", "artist-credit": r.get("artist-credit") }),
        )
        .map(|a| a.artist)
        .unwrap_or_default();
        if let Some(wa) = &wa {
            let ca = match_key(&credit);
            if !(ca.contains(wa.as_str()) || wa.contains(ca.as_str())) || ca.is_empty() {
                continue;
            }
        } else if r.get("score").and_then(Value::as_i64).unwrap_or(0) < 95 {
            continue;
        }
        let id = r.get("id").and_then(Value::as_str)?;
        let rel = r.pointer("/releases/0");
        return Some((
            id.to_string(),
            title.to_string(),
            credit,
            rel.and_then(|x| x.get("title"))
                .and_then(Value::as_str)
                .map(String::from),
            rel.and_then(|x| x.get("id"))
                .and_then(Value::as_str)
                .map(|i| format!("https://coverartarchive.org/release/{i}/front-500")),
        ));
    }
    None
}

async fn find_recording(artist: Option<&str>, track: &str) -> Result<Option<Found>, ApiError> {
    let clean = |s: &str| s.replace(['"', '\\'], " ");
    let q = match artist {
        Some(a) => format!(
            "recording:\"{}\" AND artist:\"{}\"",
            clean(track),
            clean(&primary_artist(a))
        ),
        None => format!("recording:\"{}\"", clean(track)),
    };
    let v =
        crate::music_requests::mb("/recording", &[("query", q.as_str()), ("limit", "10")]).await?;
    Ok(
        pick_recording(&v, artist, track).map(|(mbid, title, artist, album, cover)| Found {
            mbid,
            title,
            artist,
            album,
            cover,
        }),
    )
}

/// Look up songs not looked up yet on MusicBrainz. Stops quietly when MusicBrainz is busy: the
/// rest are tried again on the next pass.
async fn match_new(pool: &PgPool, import: &Import) -> Result<(), ApiError> {
    let rows: Vec<(i64, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT id, artist, track FROM playlist_import_items WHERE import_id = $1 AND status = 'new' ORDER BY position LIMIT $2",
    )
    .bind(import.id)
    .bind(MATCH_PER_PASS)
    .fetch_all(pool)
    .await?;
    for (id, artist, track) in rows {
        let track = track.unwrap_or_default();
        let found = match find_recording(artist.as_deref(), &track).await {
            Ok(f) => f,
            Err(e) => {
                tracing::warn!("playlist import: MusicBrainz: {}", e.message);
                return Ok(());
            }
        };
        match found {
            Some(f) => {
                sqlx::query(
                    "UPDATE playlist_import_items SET status = 'queued', mbid = $2, track = $3, artist = $4, album = $5, cover = $6 WHERE id = $1",
                )
                .bind(id)
                .bind(&f.mbid)
                .bind(&f.title)
                .bind(&f.artist)
                .bind(&f.album)
                .bind(&f.cover)
                .execute(pool)
                .await?;
            }
            None => {
                let reason = match &artist {
                    Some(a) => format!("No match for \"{a} - {track}\" on MusicBrainz."),
                    None => "Couldn't tell the artist from the video, and found no match on MusicBrainz.".into(),
                };
                sqlx::query("UPDATE playlist_import_items SET status = 'not_found', reason = $2 WHERE id = $1")
                    .bind(id)
                    .bind(reason)
                    .execute(pool)
                    .await?;
            }
        }
    }
    Ok(())
}

/// One pass over one import: read the source when due, then look up, place and request.
async fn step(state: &ApiState, id: i64) -> Result<(), ApiError> {
    let pool = state.catalog.pool();
    // only one pass at a time works on an import
    let claimed: Option<i64> = sqlx::query_scalar(
        "UPDATE playlist_imports SET locked_until = now() + interval '10 minutes'
          WHERE id = $1 AND (locked_until IS NULL OR locked_until < now()) RETURNING id",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    if claimed.is_none() {
        return Ok(());
    }
    let r = step_locked(state, id).await;
    sqlx::query("UPDATE playlist_imports SET locked_until = NULL WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    r
}

async fn step_locked(state: &ApiState, id: i64) -> Result<(), ApiError> {
    let pool = state.catalog.pool();
    let s = settings(pool).await;
    let Some(import): Option<Import> = sqlx::query_as(&format!(
        "SELECT {IMPORT_COLS} FROM playlist_imports WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(pool)
    .await?
    else {
        return Ok(());
    };
    let mode = SyncMode::parse(&import.sync_mode).unwrap_or(SyncMode::Off);
    let due = import.state == "fetching"
        || (mode != SyncMode::Off
            && import.state != "failed"
            && import.last_synced_at.is_none_or(|t| {
                t < chrono::Utc::now() - chrono::Duration::hours(i64::from(s.sync_hours))
            }));
    if due {
        let first = import.state == "fetching";
        match source_of(&import.source)
            .fetch(state, &import.source_id, s.max_tracks as usize)
            .await
        {
            Ok(mut list) => {
                let truncated = list.items.len() > s.max_tracks as usize;
                list.items.truncate(s.max_tracks as usize);
                let (added, removed) = apply_source(pool, id, &list.items, mode).await?;
                if first || added + removed > 0 {
                    tracing::info!(
                        import = id,
                        added,
                        removed,
                        "playlist import: read the source"
                    );
                }
                let note = if list.items.is_empty() && mode == SyncMode::Mirror && !first {
                    Some("The source looked empty, so nothing was removed.".to_string())
                } else {
                    None
                };
                sqlx::query(
                    "UPDATE playlist_imports SET state = 'working', error = $2, truncated = $3, last_synced_at = now(),
                            title = coalesce($4, title), updated_at = now() WHERE id = $1",
                )
                .bind(id)
                .bind(note)
                .bind(truncated)
                .bind(&list.title)
                .execute(pool)
                .await?;
                if let Some(t) = list.title.as_deref().filter(|t| !t.trim().is_empty()) {
                    sqlx::query("UPDATE music_playlists SET name = left($2, 120) WHERE id = $1 AND name = $3")
                        .bind(import.playlist_id)
                        .bind(t.trim())
                        .bind(DEFAULT_NAME)
                        .execute(pool)
                        .await?;
                }
            }
            Err(e) => {
                // a first read that fails ends the import; a later one is tried again
                sqlx::query(
                    "UPDATE playlist_imports SET state = CASE WHEN $3 THEN 'failed' ELSE state END, error = $2,
                            last_synced_at = CASE WHEN $3 THEN last_synced_at ELSE now() END, updated_at = now() WHERE id = $1",
                )
                .bind(id)
                .bind(&e)
                .bind(first)
                .execute(pool)
                .await?;
                if first {
                    return Ok(());
                }
            }
        }
    }
    let import: Import = sqlx::query_as(&format!(
        "SELECT {IMPORT_COLS} FROM playlist_imports WHERE id = $1"
    ))
    .bind(id)
    .fetch_one(pool)
    .await?;
    // songs the library already has need no lookup
    resolve_arrivals(pool, &import).await?;
    match_new(pool, &import).await?;
    let mut requests = None;
    if let Some(f) = crate::requests::fulfiller(pool).await? {
        let p = crate::reqperm::perms_of(pool, import.user_id).await?;
        if p.request_movies || p.request_series {
            requests = Some(f.auto_approve || p.auto_approves("movie"));
        } else {
            sqlx::query("UPDATE playlist_import_items SET status = 'failed', reason = 'You no longer have permission to request.' WHERE import_id = $1 AND status = 'queued'")
                .bind(id)
                .execute(pool)
                .await?;
        }
    }
    advance(pool, id, requests).await
}

/// The part of a pass that needs no other service: arrivals join the playlist, declined requests
/// show on their songs, queued songs are requested within today's allowance (`requests` is
/// whether they are approved at once; none: requests aren't possible now), and the import is
/// working or done.
pub async fn advance(pool: &PgPool, id: i64, requests: Option<bool>) -> Result<(), ApiError> {
    let s = settings(pool).await;
    let import: Import = sqlx::query_as(&format!(
        "SELECT {IMPORT_COLS} FROM playlist_imports WHERE id = $1"
    ))
    .bind(id)
    .fetch_one(pool)
    .await?;
    resolve_arrivals(pool, &import).await?;
    refresh_requested(pool, id).await?;
    if let Some(auto) = requests {
        request_queued(pool, &import, auto, &s).await?;
    }
    let open: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM playlist_import_items WHERE import_id = $1 AND status IN ('new', 'queued', 'requested')",
    )
    .bind(id)
    .fetch_one(pool)
    .await?;
    sqlx::query("UPDATE playlist_imports SET state = $2, updated_at = now() WHERE id = $1 AND state IN ('working', 'done')")
        .bind(id)
        .bind(if open > 0 { "working" } else { "done" })
        .execute(pool)
        .await?;
    Ok(())
}

/// The background pass: every import that is fetching or working, and the synced ones that are
/// due. Returns what it did, for "Scheduled tasks".
async fn pass(state: &ApiState) -> Option<String> {
    let pool = state.catalog.pool();
    let s = settings(pool).await;
    if !s.enabled {
        return None;
    }
    let _ = sqlx::query("DELETE FROM playlist_import_usage WHERE at < now() - interval '3 days'")
        .execute(pool)
        .await;
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT id FROM playlist_imports
          WHERE state IN ('fetching', 'working')
             OR (state = 'done' AND sync_mode <> 'off' AND (last_synced_at IS NULL OR last_synced_at < now() - make_interval(hours => $1)))
          ORDER BY created_at, id",
    )
    .bind(s.sync_hours)
    .fetch_all(pool)
    .await
    .ok()?;
    if ids.is_empty() {
        return None;
    }
    let mut failed = 0;
    for id in &ids {
        if let Err(e) = step(state, *id).await {
            failed += 1;
            tracing::warn!(import = id, "playlist import: {}", e.message);
        }
    }
    Some(format!(
        "looked at {} imports, {failed} stopped by an error",
        ids.len()
    ))
}

/// Works on imports: every 20 seconds while there is work (a long playlist is looked up in
/// pieces), every minute otherwise; syncing ones are re-read every `sync_hours`.
pub fn spawn_worker(state: ApiState) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(25)).await;
        loop {
            let did = pass(&state).await;
            if let Some(r) = did.clone() {
                state.admin.hooks.task_report(
                    "playlist-import",
                    "Playlist imports",
                    "Looks up the songs of imported playlists, requests them within each person's daily limit, adds them to the playlist when they arrive and re-reads playlists that follow their source.",
                    Duration::from_secs(60),
                    r,
                );
            }
            tokio::time::sleep(Duration::from_secs(if did.is_some() { 20 } else { 60 })).await;
        }
    });
}

// ---------- the people's routes ----------

#[allow(clippy::type_complexity)]
async fn import_json(pool: &PgPool, im: &Import, s: &Settings) -> Result<Value, ApiError> {
    let p = progress(pool, im.id).await?;
    let al = allowance(pool, im.user_id, s).await?;
    let unmatched: Vec<(i32, String, Option<String>, Option<String>, String)> = sqlx::query_as(
        "SELECT position, coalesce(track, source_title), artist, reason, status FROM playlist_import_items
          WHERE import_id = $1 AND status IN ('not_found', 'declined', 'failed') ORDER BY position LIMIT 500",
    )
    .bind(im.id)
    .fetch_all(pool)
    .await?;
    let limit_message = limit_text(p.queued, al.limit);
    Ok(json!({
        "id": im.id.to_string(),
        "playlistId": im.playlist_id.to_string(),
        "source": im.source,
        "url": im.url,
        "title": im.title,
        "syncMode": im.sync_mode,
        "state": im.state,
        "error": im.error,
        "truncated": im.truncated,
        "maxTracks": s.max_tracks,
        "lastSyncedAt": im.last_synced_at,
        "progress": p,
        "progressText": progress_text(&p),
        "limitMessage": limit_message,
        "resumesAt": if p.queued > 0 { al.resumes_at } else { None },
        "unmatched": unmatched.iter().map(|u| json!({ "position": u.0, "title": u.1, "artist": u.2, "reason": u.3, "status": u.4 })).collect::<Vec<_>>(),
    }))
}

async fn limit_json(pool: &PgPool, user: i64, s: &Settings) -> Result<Value, ApiError> {
    let al = allowance(pool, user, s).await?;
    Ok(json!({
        "daily": al.limit,
        "used": al.used,
        "remaining": (al.limit - al.used).max(0),
        "resumesAt": al.resumes_at,
    }))
}

async fn owned(pool: &PgPool, a: &Authed, id: &str) -> Result<Import, ApiError> {
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such import"))?;
    sqlx::query_as(&format!(
        "SELECT {IMPORT_COLS} FROM playlist_imports WHERE id = $1 AND profile_id = $2"
    ))
    .bind(id)
    .bind(a.profile.0)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| ApiError::not_found("no such import"))
}

async fn list(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let s = settings(pool).await;
    let rows: Vec<Import> = sqlx::query_as(&format!(
        "SELECT {IMPORT_COLS} FROM playlist_imports WHERE profile_id = $1 ORDER BY created_at DESC, id DESC LIMIT 100"
    ))
    .bind(a.profile.0)
    .fetch_all(pool)
    .await?;
    let mut out = vec![];
    for r in &rows {
        out.push(import_json(pool, r, &s).await?);
    }
    Ok(Json(json!({
        "enabled": s.enabled,
        "youtube": state.youtube.is_some(),
        "limit": limit_json(pool, a.user, &s).await?,
        "imports": out,
    })))
}

async fn detail(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let im = owned(pool, &a, &id).await?;
    let s = settings(pool).await;
    let mut v = import_json(pool, &im, &s).await?;
    v["limit"] = limit_json(pool, a.user, &s).await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewImport {
    url: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    sync_mode: Option<String>,
}

async fn create(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<NewImport>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    crate::music_requests::may_request_music(&state, &a).await?;
    let pool = state.catalog.pool();
    let s = settings(pool).await;
    if !s.enabled {
        return Err(ApiError::forbidden(
            "Playlist import is turned off on this server.",
        ));
    }
    let (source, source_id) = Source::parse(&b.url).map_err(|m| ApiError::bad_request(&m))?;
    if state.youtube.is_none() {
        return Err(ApiError::not_found("YouTube isn't set up on this server."));
    }
    let mode = match b.sync_mode.as_deref() {
        None => SyncMode::Off,
        Some(m) => SyncMode::parse(m)
            .ok_or_else(|| ApiError::bad_request("syncMode must be off, add or mirror"))?,
    };
    let existing: Option<Import> = sqlx::query_as(&format!(
        "SELECT {IMPORT_COLS} FROM playlist_imports WHERE profile_id = $1 AND source = $2 AND source_id = $3"
    ))
    .bind(a.profile.0)
    .bind(source.name())
    .bind(&source_id)
    .fetch_optional(pool)
    .await?;
    if let Some(im) = existing {
        // asking again for one that couldn't be read tries again; otherwise it's the same import
        if im.state == "failed" {
            sqlx::query("UPDATE playlist_imports SET state = 'fetching', error = NULL, updated_at = now() WHERE id = $1")
                .bind(im.id)
                .execute(pool)
                .await?;
            kick(&state, im.id);
        }
        let im: Import = owned(pool, &a, &im.id.to_string()).await?;
        return Ok((StatusCode::OK, Json(import_json(pool, &im, &s).await?)));
    }
    let recent: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM playlist_imports WHERE user_id = $1 AND created_at > now() - interval '1 hour'",
    )
    .bind(a.user)
    .fetch_one(pool)
    .await?;
    if recent >= PER_HOUR {
        return Err(ApiError::too_many_requests(
            "You've started a lot of imports in the last hour. Try again a little later.",
            600,
        ));
    }
    let active: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM playlist_imports WHERE user_id = $1 AND state IN ('fetching', 'working')",
    )
    .bind(a.user)
    .fetch_one(pool)
    .await?;
    if active >= ACTIVE_MAX {
        return Err(ApiError::conflict(
            "You already have imports in progress. Let one finish first.",
        ));
    }
    let name = b
        .name
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| n.chars().take(120).collect::<String>())
        .unwrap_or_else(|| DEFAULT_NAME.to_string());
    let mut tx = pool.begin().await?;
    let playlist: i64 = sqlx::query_scalar(
        "INSERT INTO music_playlists (profile_id, name, description) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(a.profile.0)
    .bind(&name)
    .bind("Imported from YouTube")
    .fetch_one(&mut *tx)
    .await?;
    let url = format!("https://www.youtube.com/playlist?list={source_id}");
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO playlist_imports (user_id, profile_id, playlist_id, source, source_id, url, sync_mode)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(a.user)
    .bind(a.profile.0)
    .bind(playlist)
    .bind(source.name())
    .bind(&source_id)
    .bind(&url)
    .bind(mode.name())
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    kick(&state, id);
    let im = owned(pool, &a, &id.to_string()).await?;
    Ok((StatusCode::CREATED, Json(import_json(pool, &im, &s).await?)))
}

/// Start on an import now instead of at the next pass.
fn kick(state: &ApiState, id: i64) {
    let st = state.clone();
    tokio::spawn(async move {
        if let Err(e) = step(&st, id).await {
            tracing::warn!(import = id, "playlist import: {}", e.message);
        }
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportPatch {
    sync_mode: String,
}

async fn update(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<ImportPatch>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let im = owned(pool, &a, &id).await?;
    let mode = SyncMode::parse(&b.sync_mode)
        .ok_or_else(|| ApiError::bad_request("syncMode must be off, add or mirror"))?;
    // a newly followed playlist is read again at the next pass
    sqlx::query(
        "UPDATE playlist_imports SET sync_mode = $2, updated_at = now(),
                last_synced_at = CASE WHEN $2 <> 'off' AND sync_mode = 'off' THEN NULL ELSE last_synced_at END
          WHERE id = $1",
    )
    .bind(im.id)
    .bind(mode.name())
    .execute(pool)
    .await?;
    let im = owned(pool, &a, &id).await?;
    let s = settings(pool).await;
    Ok(Json(import_json(pool, &im, &s).await?))
}

/// Stop importing: what's in the playlist stays, nothing more is requested or added.
async fn remove(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let pool = state.catalog.pool();
    let im = owned(pool, &a, &id).await?;
    sqlx::query("DELETE FROM playlist_imports WHERE id = $1")
        .bind(im.id)
        .execute(pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// For a playlist's page: the import it came from and how many of its songs are still to arrive.
pub(crate) async fn waiting_in(
    pool: &PgPool,
    playlist: i64,
) -> Result<(Option<i64>, i64), ApiError> {
    let row: Option<(i64, i64)> = sqlx::query_as(
        "SELECT p.id, (SELECT count(*) FROM playlist_import_items i WHERE i.import_id = p.id AND i.status IN ('new', 'queued', 'requested'))
           FROM playlist_imports p WHERE p.playlist_id = $1",
    )
    .bind(playlist)
    .fetch_optional(pool)
    .await?;
    Ok(row.map_or((None, 0), |r| (Some(r.0), r.1)))
}

// ---------- the admin's routes ----------

async fn admin_get(State(state): State<ApiState>, _a: AdminAuthed) -> Json<Value> {
    Json(json!(settings(state.catalog.pool()).await))
}

async fn admin_put(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let mut cur = serde_json::to_value(settings(pool).await).unwrap_or_default();
    if let (Some(o), Some(n)) = (cur.as_object_mut(), b.as_object()) {
        for (k, v) in n {
            if o.contains_key(k) {
                o.insert(k.clone(), v.clone());
            }
        }
    }
    let s: Settings = serde_json::from_value(cur).map_err(|_| {
        ApiError::bad_request("enabled is true or false; the rest are whole numbers")
    })?;
    let s = s.clamped();
    sqlx::query("INSERT INTO settings (key, value, updated_at) VALUES ($1, $2, now()) ON CONFLICT (key) DO UPDATE SET value = $2, updated_at = now()")
        .bind(SETTING)
        .bind(json!(s))
        .execute(pool)
        .await?;
    Ok(Json(json!(s)))
}

#[derive(Deserialize)]
struct UserLimit {
    /// Songs a day for this person; null goes back to the server's default.
    limit: Option<i32>,
}

async fn admin_user_limit(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<String>,
    Json(b): Json<UserLimit>,
) -> Result<Json<Value>, ApiError> {
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such user"))?;
    if b.limit.is_some_and(|l| !(0..=100_000).contains(&l)) {
        return Err(ApiError::bad_request(
            "limit is 0 to 100000 songs a day, or null",
        ));
    }
    let n = sqlx::query("UPDATE users SET playlist_import_limit = $2 WHERE id = $1")
        .bind(id)
        .bind(b.limit)
        .execute(state.catalog.pool())
        .await?
        .rows_affected();
    if n == 0 {
        return Err(ApiError::not_found("no such user"));
    }
    Ok(Json(json!({ "playlistImportLimit": b.limit })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn links_from_youtube_and_music() {
        let id = "PLrAXtmErZgOeiKm4sgNOknGvNjby9efdf";
        for u in [
            format!("https://www.youtube.com/playlist?list={id}"),
            format!("https://music.youtube.com/playlist?list={id}&si=abc"),
            format!("http://youtube.com/watch?v=dQw4w9WgXcQ&list={id}&index=2"),
            format!("https://m.youtube.com/watch?list={id}&v=dQw4w9WgXcQ"),
            format!("https://youtu.be/dQw4w9WgXcQ?list={id}"),
            format!("youtube.com/playlist?list={id}"),
            format!("  HTTPS://WWW.YOUTUBE.COM/playlist?list={id}#x "),
        ] {
            assert_eq!(parse_youtube(&u).as_deref(), Ok(id), "{u}");
        }
    }

    #[test]
    fn other_hosts_and_schemes_are_refused() {
        let id = "PLrAXtmErZgOeiKm4sgNOknGvNjby9efdf";
        for u in [
            format!("https://evil.example/playlist?list={id}"),
            format!("https://youtube.com.evil.example/playlist?list={id}"),
            format!("https://evil.example/?u=youtube.com&list={id}"),
            format!("https://user@youtube.com/playlist?list={id}"),
            format!("https://youtube.com:8080/playlist?list={id}"),
            format!("ftp://youtube.com/playlist?list={id}"),
            format!("file:///etc/passwd?list={id}"),
            format!("https://127.0.0.1/playlist?list={id}"),
            format!("https://notyoutube.com/playlist?list={id}"),
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ".to_string(),
            "https://www.youtube.com/playlist?list=short".to_string(),
            "https://www.youtube.com/playlist?list=PL/../../x1234".to_string(),
            "".to_string(),
        ] {
            assert!(parse_youtube(&u).is_err(), "{u}");
        }
    }

    #[test]
    fn mixes_and_private_lists_say_why() {
        let e = parse_youtube("https://www.youtube.com/watch?v=dQw4w9WgXcQ&list=RDdQw4w9WgXcQ")
            .unwrap_err();
        assert!(e.contains("Mix"), "{e}");
        assert!(parse_youtube("https://www.youtube.com/playlist?list=WL").is_err());
    }

    #[test]
    fn titles_become_artist_and_song() {
        let table: [(&str, Option<&str>, Option<&str>, &str); 20] = [
            (
                "Daft Punk - Get Lucky (Official Video) ft. Pharrell Williams",
                None,
                Some("Daft Punk"),
                "Get Lucky",
            ),
            (
                "Adele - Hello [Official Music Video]",
                Some("AdeleVEVO"),
                Some("Adele"),
                "Hello",
            ),
            (
                "Queen – Bohemian Rhapsody (Official Video Remastered)",
                None,
                Some("Queen"),
                "Bohemian Rhapsody",
            ),
            (
                "Blinding Lights",
                Some("The Weeknd - Topic"),
                Some("The Weeknd"),
                "Blinding Lights",
            ),
            (
                "Coldplay - Yellow (Lyrics)",
                None,
                Some("Coldplay"),
                "Yellow",
            ),
            (
                "Dua Lipa - Levitating (feat. DaBaby) [Official Lyric Video]",
                None,
                Some("Dua Lipa"),
                "Levitating",
            ),
            (
                "Oasis - Wonderwall | Official Video",
                None,
                Some("Oasis"),
                "Wonderwall",
            ),
            (
                "Imagine Dragons - Believer (Official Audio) 4K",
                None,
                Some("Imagine Dragons"),
                "Believer",
            ),
            (
                "\"Hotel California\"",
                Some("Eagles Official"),
                Some("Eagles"),
                "Hotel California",
            ),
            (
                "Drake ft. Rihanna - Take Care",
                None,
                Some("Drake"),
                "Take Care",
            ),
            (
                "Mark Ronson - Uptown Funk (Live at Wembley)",
                None,
                Some("Mark Ronson"),
                "Uptown Funk (Live at Wembley)",
            ),
            ("Song Without A Dash", None, None, "Song Without A Dash"),
            (
                "Song With Lyrics",
                Some("Some Artist"),
                Some("Some Artist"),
                "Song",
            ),
            (
                "Linkin Park - In The End [HD]",
                None,
                Some("Linkin Park"),
                "In The End",
            ),
            (
                "Lorde - Royals - Official Music Video",
                None,
                Some("Lorde"),
                "Royals",
            ),
            (
                "Rihanna - Diamonds",
                Some("Rihanna"),
                Some("Rihanna"),
                "Diamonds",
            ),
            (
                "ＡＢＢＡ - Dancing Queen",
                None,
                Some("ＡＢＢＡ"),
                "Dancing Queen",
            ),
            (
                "Muse - Starlight (Official Video) 【HD】",
                None,
                Some("Muse"),
                "Starlight",
            ),
            (
                "Foo Fighters - Everlong (Official HD Video)",
                None,
                Some("Foo Fighters"),
                "Everlong",
            ),
            (
                "Nirvana - Smells Like Teen Spirit (Official Music Video)",
                Some("NirvanaVEVO"),
                Some("Nirvana"),
                "Smells Like Teen Spirit",
            ),
        ];
        for (title, ch, artist, track) in table {
            let c = clean_title(title, ch);
            assert_eq!(c.artist.as_deref(), artist, "{title}");
            assert_eq!(c.track, track, "{title}");
        }
    }

    #[test]
    fn the_first_artist_is_searched_for() {
        for (a, p) in [
            ("Calvin Harris & Rihanna", "Calvin Harris"),
            ("Drake feat. Rihanna", "Drake"),
            ("Major Lazer x DJ Snake", "Major Lazer"),
            ("Earth, Wind & Fire", "Earth"),
            ("Simon and Garfunkel", "Simon"),
            ("Adele", "Adele"),
        ] {
            assert_eq!(primary_artist(a), p);
        }
    }

    #[test]
    fn limits_and_overrides() {
        assert_eq!(effective_limit(200, None), 200);
        assert_eq!(effective_limit(200, Some(50)), 50);
        assert_eq!(effective_limit(200, Some(1000)), 1000);
        assert_eq!(effective_limit(200, Some(0)), 0);
        assert_eq!(effective_limit(-5, None), 0);
        assert_eq!(batch_size(200, 0, 800), 200);
        assert_eq!(batch_size(200, 150, 800), 50);
        assert_eq!(batch_size(200, 250, 800), 0);
        assert_eq!(batch_size(200, 0, 30), 30);
        assert_eq!(batch_size(0, 0, 30), 0);
        assert_eq!(days_needed(800, 200), Some(4));
        assert_eq!(days_needed(600, 200), Some(3));
        assert_eq!(days_needed(601, 200), Some(4));
        assert_eq!(days_needed(10, 0), None);
    }

    #[test]
    fn a_long_queue_is_paced_over_days() {
        // 800 songs at 200 a day take four days; a per-person 500 takes two
        for (limit, days) in [(200, 4), (500, 2), (1000, 1), (100, 8)] {
            let mut waiting = 800;
            let mut d = 0;
            while waiting > 0 {
                waiting -= batch_size(limit, 0, waiting);
                d += 1;
            }
            assert_eq!(d, days, "limit {limit}");
        }
    }

    #[test]
    fn what_a_sync_changes() {
        let have = s(&["a", "b", "c"]);
        let src = s(&["a", "x", "c", "y", "x"]);
        assert_eq!(
            diff(&have, &src, SyncMode::Add),
            Diff {
                add: s(&["x", "y"]),
                remove: vec![]
            }
        );
        assert_eq!(
            diff(&have, &src, SyncMode::Mirror),
            Diff {
                add: s(&["x", "y"]),
                remove: s(&["b"])
            }
        );
        // an empty read never empties the playlist
        assert_eq!(diff(&have, &[], SyncMode::Mirror), Diff::default());
        assert_eq!(diff(&[], &src, SyncMode::Off).add, s(&["a", "x", "c", "y"]));
    }

    #[test]
    fn progress_reads_plainly() {
        let p = Progress {
            total: 800,
            ready: 52,
            requested: 148,
            queued: 600,
            finding: 0,
            not_found: 0,
        };
        assert_eq!(
            progress_text(&p),
            "52 of 800 ready, 148 requested, 600 waiting for tomorrow"
        );
        let p = Progress {
            total: 52,
            ready: 34,
            requested: 12,
            queued: 0,
            finding: 2,
            not_found: 4,
        };
        assert_eq!(
            progress_text(&p),
            "34 of 52 ready, 12 requested, 2 still being looked up, 4 not found"
        );
        assert!(limit_text(0, 200).is_none());
        assert!(limit_text(600, 200).unwrap().contains("next 3 days"));
        assert!(limit_text(1, 200).unwrap().contains("next 1 day "));
        assert!(limit_text(5, 0).unwrap().contains("Ask the server's admin"));
    }

    #[test]
    fn the_right_recording_is_picked() {
        let v = json!({"recordings": [
            {"id": "live-id", "title": "Hello", "score": 100, "disambiguation": "live", "artist-credit": [{"name": "Adele", "artist": {"id": "x", "name": "Adele"}}]},
            {"id": "other", "title": "Hello", "score": 98, "artist-credit": [{"name": "Lionel Richie", "artist": {"id": "y", "name": "Lionel Richie"}}]},
            {"id": "right", "title": "Hello", "score": 97, "artist-credit": [{"name": "Adele", "artist": {"id": "x", "name": "Adele"}}],
             "releases": [{"id": "rel", "title": "25"}]}
        ]});
        let r = pick_recording(&v, Some("Adele"), "Hello").unwrap();
        assert_eq!(r.0, "right");
        assert_eq!(r.3.as_deref(), Some("25"));
        assert!(pick_recording(&v, Some("Nobody"), "Hello").is_none());
        assert!(pick_recording(&v, Some("Adele"), "Goodbye").is_none());
    }
}
