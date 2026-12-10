//! Import channels from a running Tunarr: channels, their programming, filler lists and custom shows.
//!
//! Programmes are mapped to Tachyon titles by Plex ratingKey (only trusted for your own server and
//! checked against the title), then by external ids (tmdb, imdb, tvdb), then by title and year or
//! show and SxxExx. Programmes that only a friend's Plex server has are kept as remote references
//! (never streamed by Tachyon on its own); anything else that cannot be matched goes in the report.

use std::collections::{BTreeMap, HashMap, HashSet};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::classify::norm_title;
use crate::model::*;
use crate::store::*;

pub const DEFAULT_BASE_URL: &str = "http://192.168.1.124:8010";

/// Read-only access to Tunarr's HTTP API (a trait so tests can serve fixtures).
#[async_trait]
pub trait TunarrApi: Send + Sync {
    /// GET a path such as `/api/channels`. `Ok(None)` for 404.
    async fn get(&self, path: &str) -> Result<Option<Value>, String>;
}

pub struct HttpTunarr {
    base: String,
    http: reqwest::Client,
}

impl HttpTunarr {
    pub fn new(base_url: &str) -> Self {
        let base = if base_url.trim().is_empty() {
            DEFAULT_BASE_URL
        } else {
            base_url.trim()
        };
        Self {
            base: base.trim_end_matches('/').to_owned(),
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(120))
                .build()
                .unwrap_or_default(),
        }
    }
}

#[async_trait]
impl TunarrApi for HttpTunarr {
    async fn get(&self, path: &str) -> Result<Option<Value>, String> {
        let r = self
            .http
            .get(format!("{}{path}", self.base))
            .send()
            .await
            .map_err(|e| format!("GET {path}: {e}"))?;
        if r.status().as_u16() == 404 {
            return Ok(None);
        }
        if !r.status().is_success() {
            return Err(format!("GET {path} -> {}", r.status()));
        }
        let body = r.bytes().await.map_err(|e| format!("GET {path}: {e}"))?;
        serde_json::from_slice::<Value>(&body)
            .map(Some)
            .map_err(|e| format!("GET {path}: bad JSON: {e}"))
    }
}

/// Serves canned responses by path (tests).
#[derive(Default)]
pub struct FixtureTunarr(pub HashMap<String, Value>);

#[async_trait]
impl TunarrApi for FixtureTunarr {
    async fn get(&self, path: &str) -> Result<Option<Value>, String> {
        Ok(self.0.get(path).cloned())
    }
}

// ------------------------------------------------------------------ a Tunarr programme

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Prog {
    pub kind: String, // episode | movie | other
    pub title: String,
    pub show: Option<String>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub year: Option<i32>,
    pub duration_ms: i64,
    pub rating: Option<String>,
    /// The Plex ratingKey (`externalId`), only for Plex sources.
    pub rating_key: Option<String>,
    pub plex_guid: Option<String>,
    /// The Tunarr media source (Plex server) uuid.
    pub source_id: Option<String>,
    /// TMDB id of the episode or movie itself.
    pub tmdb: Option<i64>,
    pub imdb: Option<String>,
    pub tvdb: Option<i64>,
    pub show_tmdb: Option<i64>,
    pub show_tvdb: Option<i64>,
    pub show_imdb: Option<String>,
}

fn s(v: &Value, key: &str) -> Option<String> {
    match v.get(key) {
        Some(Value::String(x)) if !x.is_empty() => Some(x.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

fn n(v: &Value, key: &str) -> Option<i64> {
    match v.get(key) {
        Some(Value::Number(x)) => x.as_i64(),
        Some(Value::String(x)) => x.parse().ok(),
        _ => None,
    }
}

/// `identifiers: [{type, id}]` -> the id of one type.
fn ident(v: &Value, ty: &str) -> Option<String> {
    v.get("identifiers")?
        .as_array()?
        .iter()
        .find(|i| i.get("type").and_then(Value::as_str) == Some(ty))
        .and_then(|i| s(i, "id"))
}

/// Read a content program (the `program` object of `/api/channels/{id}/programming`).
pub fn parse_prog(p: &Value, fallback_duration: i64) -> Prog {
    let kind = match s(p, "type").unwrap_or_default().as_str() {
        "episode" => "episode",
        "movie" => "movie",
        _ => "other",
    };
    let show = p.get("show").filter(|v| v.is_object());
    let source_plex = s(p, "sourceType").is_none_or(|t| t == "plex");
    Prog {
        kind: kind.to_owned(),
        title: s(p, "title").unwrap_or_default(),
        show: show.and_then(|sh| s(sh, "title")),
        season: p
            .get("season")
            .and_then(|x| n(x, "index"))
            .map(|x| x as i32),
        episode: n(p, "episodeNumber").map(|x| x as i32),
        year: n(p, "year").map(|x| x as i32),
        duration_ms: n(p, "duration")
            .filter(|d| *d > 0)
            .unwrap_or(fallback_duration),
        rating: s(p, "rating").or_else(|| show.and_then(|sh| s(sh, "rating"))),
        rating_key: if source_plex {
            s(p, "externalId")
        } else {
            None
        },
        plex_guid: ident(p, "plex-guid"),
        source_id: s(p, "mediaSourceId"),
        tmdb: ident(p, "tmdb").and_then(|i| i.parse().ok()),
        imdb: ident(p, "imdb"),
        tvdb: ident(p, "tvdb").and_then(|i| i.parse().ok()),
        show_tmdb: show
            .and_then(|sh| ident(sh, "tmdb"))
            .and_then(|i| i.parse().ok()),
        show_tvdb: show
            .and_then(|sh| ident(sh, "tvdb"))
            .and_then(|i| i.parse().ok()),
        show_imdb: show.and_then(|sh| ident(sh, "imdb")),
    }
}

/// One entry of a channel's lineup after resolving program references.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Prog(Prog),
    Flex(i64),
    Redirect(String),
}

/// Turn `/api/channels/{id}/programming` into entries in air order: `lineup` items name a key of
/// `programs`; `content` and `custom` programs carry a `program`; `flex` and `redirect` do not.
pub fn parse_programming(v: &Value) -> Vec<Entry> {
    let programs = v.get("programs").and_then(Value::as_object);
    let mut out = vec![];
    for it in v
        .get("lineup")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        let dur = n(it, "durationMs")
            .or_else(|| n(it, "duration"))
            .unwrap_or(0);
        let def = s(it, "id").and_then(|id| programs.and_then(|m| m.get(&id)));
        let ty = s(it, "type")
            .or_else(|| def.and_then(|d| s(d, "type")))
            .unwrap_or_default();
        match (ty.as_str(), def.and_then(|d| d.get("program"))) {
            (_, Some(p)) if p.is_object() => out.push(Entry::Prog(parse_prog(p, dur))),
            ("redirect", _) => out.push(Entry::Redirect(
                s(it, "channel")
                    .or_else(|| def.and_then(|d| s(d, "channel")))
                    .unwrap_or_default(),
            )),
            _ => out.push(Entry::Flex(dur)),
        }
    }
    out
}

// ------------------------------------------------------------------ the local library index

#[derive(Debug, Clone)]
pub struct LibRow {
    pub id: i64,
    pub kind: String,
    pub name: String,
    pub year: Option<i32>,
    pub tmdb: Option<i64>,
    pub tvdb: Option<i64>,
    pub imdb: Option<String>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub plex_key: Option<String>,
    pub plex_guid: Option<String>,
    pub show: Option<String>,
    pub show_tmdb: Option<i64>,
    pub show_tvdb: Option<i64>,
    pub show_imdb: Option<String>,
    pub duration_ms: i64,
}

/// Show titles compare without a trailing "(2023)" year.
fn show_key(t: &str) -> String {
    let t = t.trim();
    let t = match t.rfind(" (") {
        Some(i)
            if t.ends_with(')')
                && t[i + 2..t.len() - 1].len() == 4
                && t[i + 2..t.len() - 1].bytes().all(|b| b.is_ascii_digit()) =>
        {
            &t[..i]
        }
        _ => t,
    };
    norm_title(t)
}

#[derive(Default)]
pub struct LibIndex {
    rows: Vec<LibRow>,
    by_plex: HashMap<String, Vec<usize>>,
    by_guid: HashMap<String, usize>,
    by_tmdb: HashMap<(bool, i64), Vec<usize>>,
    by_tvdb: HashMap<(bool, i64), Vec<usize>>,
    by_imdb: HashMap<String, Vec<usize>>,
    movies: HashMap<String, Vec<usize>>,
    episodes: HashMap<(String, i32, i32), usize>,
    by_show_tmdb: HashMap<(i64, i32, i32), usize>,
    by_show_tvdb: HashMap<(i64, i32, i32), usize>,
    by_show_imdb: HashMap<(String, i32, i32), usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum By {
    EpisodeTmdb,
    ShowIds,
    PlexGuid,
    PlexKey,
    ExternalId,
    ShowEpisode,
    TitleYear,
}

impl LibIndex {
    pub fn from_rows(rows: Vec<LibRow>) -> Self {
        let mut ix = LibIndex::default();
        for (i, r) in rows.iter().enumerate() {
            let is_ep = r.kind == "episode";
            if let Some(k) = &r.plex_key {
                ix.by_plex.entry(k.clone()).or_default().push(i);
            }
            if let Some(g) = &r.plex_guid {
                ix.by_guid.entry(g.clone()).or_insert(i);
            }
            if let Some(t) = r.tmdb {
                ix.by_tmdb.entry((is_ep, t)).or_default().push(i);
            }
            if let Some(t) = r.tvdb {
                ix.by_tvdb.entry((is_ep, t)).or_default().push(i);
            }
            if let Some(t) = &r.imdb {
                ix.by_imdb.entry(t.to_lowercase()).or_default().push(i);
            }
            if is_ep {
                if let (Some(se), Some(ep)) = (r.season, r.episode) {
                    if let Some(sh) = &r.show {
                        ix.episodes.entry((show_key(sh), se, ep)).or_insert(i);
                    }
                    if let Some(t) = r.show_tmdb {
                        ix.by_show_tmdb.entry((t, se, ep)).or_insert(i);
                    }
                    if let Some(t) = r.show_tvdb {
                        ix.by_show_tvdb.entry((t, se, ep)).or_insert(i);
                    }
                    if let Some(t) = &r.show_imdb {
                        ix.by_show_imdb
                            .entry((t.to_lowercase(), se, ep))
                            .or_insert(i);
                    }
                }
            } else {
                ix.movies.entry(norm_title(&r.name)).or_default().push(i);
            }
        }
        ix.rows = rows;
        ix
    }

    pub fn row(&self, id: i64) -> Option<&LibRow> {
        self.rows.iter().find(|r| r.id == id)
    }

    /// Does a candidate agree with the programme's names? (ratingKeys collide between servers.)
    fn agrees(&self, r: &LibRow, p: &Prog) -> bool {
        if (p.kind == "episode") != (r.kind == "episode") {
            return false;
        }
        if r.kind == "episode" {
            match (&p.show, &r.show) {
                (Some(a), Some(b)) => show_key(a) == show_key(b),
                _ => p.season == r.season && p.episode == r.episode,
            }
        } else {
            norm_title(&p.title) == norm_title(&r.name)
        }
    }

    /// Match a programme, in order: the episode's own TMDB id; the show's TMDB (then TVDB, IMDb)
    /// id with season and episode; Plex guid; Plex ratingKey; the movie's ids; show title with
    /// SxxExx; movie title and year. `trust_key` says the programme's server is your own, so a
    /// ratingKey match is accepted outright; otherwise it must also agree on names.
    pub fn find(&self, p: &Prog, trust_key: bool) -> Option<(&LibRow, By)> {
        if p.kind == "other" {
            return None;
        }
        let is_ep = p.kind == "episode";
        let first = |c: Option<&Vec<usize>>| c.and_then(|c| c.first().copied());
        let hit = |i: usize, by: By| Some((&self.rows[i], by));
        if is_ep {
            if let Some(i) = p.tmdb.and_then(|t| first(self.by_tmdb.get(&(true, t)))) {
                return hit(i, By::EpisodeTmdb);
            }
            if let (Some(se), Some(ep)) = (p.season, p.episode) {
                let i = p
                    .show_tmdb
                    .and_then(|t| self.by_show_tmdb.get(&(t, se, ep)))
                    .or_else(|| {
                        p.show_tvdb
                            .and_then(|t| self.by_show_tvdb.get(&(t, se, ep)))
                    })
                    .or_else(|| {
                        p.show_imdb
                            .as_ref()
                            .and_then(|t| self.by_show_imdb.get(&(t.to_lowercase(), se, ep)))
                    });
                if let Some(i) = i {
                    return hit(*i, By::ShowIds);
                }
            }
        }
        if let Some(i) = p.plex_guid.as_ref().and_then(|g| self.by_guid.get(g)) {
            if (self.rows[*i].kind == "episode") == is_ep {
                return hit(*i, By::PlexGuid);
            }
        }
        if let Some(c) = p.rating_key.as_ref().and_then(|k| self.by_plex.get(k)) {
            if let Some(i) = c.iter().find(|i| {
                (self.rows[**i].kind == "episode") == is_ep
                    && (trust_key || self.agrees(&self.rows[**i], p))
            }) {
                return hit(*i, By::PlexKey);
            }
        }
        if !is_ep {
            let ext = p
                .tmdb
                .and_then(|t| first(self.by_tmdb.get(&(false, t))))
                .or_else(|| p.tvdb.and_then(|t| first(self.by_tvdb.get(&(false, t)))))
                .or_else(|| {
                    p.imdb.as_ref().and_then(|t| {
                        first(self.by_imdb.get(&t.to_lowercase()))
                            .filter(|i| self.rows[*i].kind != "episode")
                    })
                });
            if let Some(i) = ext {
                return hit(i, By::ExternalId);
            }
        }
        if is_ep {
            if let (Some(sh), Some(se), Some(ep)) = (&p.show, p.season, p.episode) {
                if let Some(i) = self.episodes.get(&(show_key(sh), se, ep)) {
                    return hit(*i, By::ShowEpisode);
                }
            }
        } else if let Some(c) = self.movies.get(&norm_title(&p.title)) {
            if let Some(i) = c.iter().find(|i| {
                p.year.is_none() || self.rows[**i].year.is_none() || self.rows[**i].year == p.year
            }) {
                return hit(*i, By::TitleYear);
            }
        }
        None
    }
}

#[allow(clippy::type_complexity)]
type LibQueryRow = (
    i64,
    String,
    String,
    Option<i32>,
    Option<i64>,
    Option<i64>,
    Option<String>,
    Option<i32>,
    Option<i32>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<i64>,
    Option<String>,
    Option<i64>,
);

pub async fn load_index(pool: &PgPool) -> Result<LibIndex, sqlx::Error> {
    let rows: Vec<LibQueryRow> = sqlx::query_as(
        "SELECT t.id, t.kind, t.name, t.year, t.tmdb_id, t.tvdb_id, t.imdb_id, COALESCE(se.season_number, t.season_number), t.episode_number, t.metadata->>'plexKey', t.metadata->>'plexGuid', sh.name, sh.tmdb_id, sh.tvdb_id, sh.imdb_id,
                (SELECT max(f.duration_ms) FROM files f WHERE f.title_id = t.id AND f.state = 'available')
         FROM titles t
         LEFT JOIN titles se ON se.id = t.parent_id AND se.kind = 'season' AND t.kind = 'episode'
         LEFT JOIN titles sh ON sh.kind = 'show' AND sh.id = COALESCE(se.parent_id, CASE WHEN t.kind = 'episode' THEN t.parent_id END)
         WHERE t.kind IN ('movie', 'episode') AND EXISTS (SELECT 1 FROM files f WHERE f.title_id = t.id AND f.state = 'available')",
    )
    .fetch_all(pool)
    .await?;
    Ok(LibIndex::from_rows(
        rows.into_iter()
            .map(
                |(
                    id,
                    kind,
                    name,
                    year,
                    tmdb,
                    tvdb,
                    imdb,
                    season,
                    episode,
                    plex_key,
                    plex_guid,
                    show,
                    show_tmdb,
                    show_tvdb,
                    show_imdb,
                    dur,
                )| LibRow {
                    id,
                    kind,
                    name,
                    year,
                    tmdb,
                    tvdb,
                    imdb,
                    season,
                    episode,
                    plex_key,
                    plex_guid,
                    show,
                    show_tmdb,
                    show_tvdb,
                    show_imdb,
                    duration_ms: dur.unwrap_or(0),
                },
            )
            .collect(),
    ))
}

// ------------------------------------------------------------------ the import

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TunarrOptions {
    pub base_url: String,
    /// Names or machine identifiers of Plex servers that are yours (their ratingKeys are trusted).
    pub own_servers: Vec<String>,
    /// Channels made by the import keep friend-server programmes in their lineups.
    pub allow_friend_servers: bool,
    /// Where channel logos are copied to, so they do not depend on Tunarr staying up. Without it
    /// the logo is dropped (a Tunarr address would only break later).
    #[serde(skip)]
    pub art: Option<tachyon_metadata::art::ArtStore>,
}

/// Copies a Tunarr icon into the art store: the address Tunarr gave, then the same path on the
/// base URL the import used (Tunarr reports its icons on a port it does not serve them on). None
/// when neither works.
pub async fn store_logo(
    art: &tachyon_metadata::art::ArtStore,
    base_url: &str,
    icon: &str,
) -> Option<String> {
    let icon = icon.trim();
    if icon.is_empty() {
        return None;
    }
    if tachyon_metadata::art::key_from_url(icon).is_some() {
        return Some(icon.to_owned());
    }
    let base = if base_url.trim().is_empty() {
        DEFAULT_BASE_URL
    } else {
        base_url.trim()
    }
    .trim_end_matches('/')
    .to_owned();
    let mut candidates: Vec<String> = vec![];
    if icon.starts_with("http://") || icon.starts_with("https://") {
        candidates.push(icon.to_owned());
        if let Ok(u) = reqwest::Url::parse(icon) {
            let mut path = u.path().to_owned();
            if let Some(q) = u.query() {
                path = format!("{path}?{q}");
            }
            candidates.push(format!("{base}{path}"));
        }
    } else {
        candidates.push(format!("{base}/{}", icon.trim_start_matches('/')));
    }
    candidates.dedup();
    for url in candidates {
        match art.fetch(&url, &url, &[]).await {
            Ok(key) => return Some(tachyon_metadata::art::url_for(&key)),
            Err(e) => tracing::debug!(url, "copying a Tunarr logo: {e}"),
        }
    }
    None
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunarrSummary {
    /// The channels this import created or updated (they are planned right after).
    pub channel_ids: Vec<i64>,
    /// Of those, the ones with nothing to air yet (only flex or missing programmes).
    pub empty: usize,
    pub run_id: i64,
    pub channels: usize,
    pub created: usize,
    pub updated: usize,
    pub skipped: usize,
    pub programmes: usize,
    pub matched: usize,
    pub friend_server: usize,
    pub unmatched: usize,
    pub flex: usize,
    pub filler_lists: usize,
}

fn label_of(p: &Prog) -> String {
    match (p.season, p.episode) {
        (Some(s), Some(e)) => format!("S{s:02}E{e:02} {}", p.title).trim().to_owned(),
        _ => p.year.map(|y| y.to_string()).unwrap_or_default(),
    }
}

fn show_title(p: &Prog) -> String {
    p.show.clone().unwrap_or_else(|| p.title.clone())
}

/// A Tunarr media source (a Plex server).
#[derive(Default, Clone)]
struct Source {
    name: String,
    machine: Option<String>,
}

/// A programme matched (or not) against the library, before the own/friend decision.
struct Pending {
    prog: Prog,
    hit: Option<(i64, String, By)>, // title id, Tachyon title, how
}

enum Slot {
    Flex(i64),
    Redirect(String, i64),
    Prog(Pending),
}

/// Import everything from Tunarr into Tachyon. A Plex server is yours when it is listed in
/// `own_servers` or most of its programmes match your library; unmatched programmes from any other
/// server are reported as "on a friend's server" and kept as remote references. Flex and
/// unmatched programmes stay in the lineup as gaps so the schedule keeps Tunarr's timing.
pub async fn import_tunarr(
    pool: &PgPool,
    api: &dyn TunarrApi,
    opts: &TunarrOptions,
) -> Result<TunarrSummary, ChannelError> {
    let run_id: i64 = sqlx::query_scalar(
        "INSERT INTO vchannel_import_runs (source) VALUES ('tunarr') RETURNING id",
    )
    .fetch_one(pool)
    .await?;
    let res = run_import(pool, api, opts, run_id).await;
    if let Err(e) = &res {
        sqlx::query("UPDATE vchannel_import_runs SET finished_at = now(), ok = false, summary = $2 WHERE id = $1").bind(run_id).bind(json!({"error": e.to_string()})).execute(pool).await?;
    }
    res
}

async fn run_import(
    pool: &PgPool,
    api: &dyn TunarrApi,
    opts: &TunarrOptions,
    run_id: i64,
) -> Result<TunarrSummary, ChannelError> {
    let bad = ChannelError::Invalid;
    let channels = api
        .get("/api/channels")
        .await
        .map_err(bad)?
        .ok_or_else(|| bad("Tunarr has no /api/channels".into()))?;
    let channels = channels
        .as_array()
        .cloned()
        .ok_or_else(|| bad("/api/channels did not return a list".into()))?;
    let mut sources: HashMap<String, Source> = HashMap::new();
    for src in api
        .get("/api/media-sources")
        .await
        .ok()
        .flatten()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
    {
        if let Some(id) = s(&src, "id") {
            sources.insert(
                id.clone(),
                Source {
                    name: s(&src, "name").unwrap_or(id),
                    machine: s(&src, "clientIdentifier").or_else(|| s(&src, "machineIdentifier")),
                },
            );
        }
    }
    let src_of = |id: &str| {
        sources.get(id).cloned().unwrap_or_else(|| Source {
            name: id.to_owned(),
            machine: None,
        })
    };
    let is_listed = |id: &str| {
        let so = src_of(id);
        opts.own_servers.iter().any(|o| {
            o.eq_ignore_ascii_case(id)
                || o.eq_ignore_ascii_case(&so.name)
                || so
                    .machine
                    .as_deref()
                    .is_some_and(|m| m.eq_ignore_ascii_case(o))
        })
    };
    let index = load_index(pool).await?;

    struct ChanData {
        tid: String,
        number: i32,
        name: String,
        logo: Option<String>,
        group: Option<String>,
        start_ms: Option<i64>,
        slots: Vec<Slot>,
    }
    let mut data: Vec<ChanData> = vec![];
    let mut per_source: HashMap<String, (usize, usize)> = HashMap::new(); // media source -> (matched, total)
    let mut report: Vec<Value> = vec![];
    for c in &channels {
        let Some(tid) = s(c, "id") else { continue };
        let number = n(c, "number").unwrap_or(0) as i32;
        let name = s(c, "name").unwrap_or_else(|| format!("Channel {number}"));
        if number <= 0 {
            continue;
        }
        let Some(prog_json) = api
            .get(&format!("/api/channels/{tid}/programming"))
            .await
            .ok()
            .flatten()
        else {
            report.push(json!({"status": "skipped", "channel": number, "channelName": name, "note": "no programming returned"}));
            continue;
        };
        let mut slots = vec![];
        for e in parse_programming(&prog_json) {
            match e {
                Entry::Flex(d) => slots.push(Slot::Flex(d)),
                Entry::Redirect(to) => slots.push(Slot::Redirect(to, 0)),
                Entry::Prog(p) => {
                    let src = p.source_id.clone().unwrap_or_default();
                    let hit = index.find(&p, is_listed(&src)).map(|(r, by)| {
                        (
                            r.id,
                            if r.kind == "episode" {
                                r.show.clone().unwrap_or_default()
                            } else {
                                r.name.clone()
                            },
                            by,
                        )
                    });
                    let e = per_source.entry(src).or_default();
                    e.1 += 1;
                    e.0 += usize::from(hit.is_some());
                    slots.push(Slot::Prog(Pending { prog: p, hit }));
                }
            }
        }
        // redirect items keep the lineup's duration
        let lineup_durs: Vec<i64> = prog_json
            .get("lineup")
            .and_then(Value::as_array)
            .map(|l| {
                l.iter()
                    .map(|i| n(i, "durationMs").or_else(|| n(i, "duration")).unwrap_or(0))
                    .collect()
            })
            .unwrap_or_default();
        for (i, sl) in slots.iter_mut().enumerate() {
            if let Slot::Redirect(_, d) = sl {
                *d = lineup_durs.get(i).copied().unwrap_or(0);
            }
        }
        let icon = c
            .get("icon")
            .and_then(|i| i.get("path"))
            .and_then(Value::as_str)
            .filter(|p| !p.is_empty())
            .map(str::to_owned);
        let logo = match (&opts.art, icon) {
            (Some(art), Some(i)) => store_logo(art, &opts.base_url, &i).await,
            _ => None,
        };
        data.push(ChanData {
            tid,
            number,
            name,
            logo,
            group: s(c, "groupTitle"),
            start_ms: n(c, "startTime"),
            slots,
        });
    }

    // which servers are yours
    let own: HashSet<String> = per_source
        .iter()
        .filter(|(k, (m, t))| is_listed(k) || (*t > 0 && *m * 2 >= *t && !k.is_empty()))
        .map(|(k, _)| k.clone())
        .collect();

    let mut sum = TunarrSummary {
        run_id,
        channels: data.len(),
        ..Default::default()
    };
    for cd in data {
        let (mut items, mut matched, mut friend, mut unmatched) = (vec![], 0usize, 0usize, 0usize);
        for sl in cd.slots {
            match sl {
                Slot::Flex(d) => {
                    sum.flex += 1;
                    items.push(LineupItem {
                        duration_ms: d,
                        flex: true,
                        ..Default::default()
                    });
                }
                Slot::Redirect(to, d) => {
                    unmatched += 1;
                    report.push(json!({"status": "unmatched", "channel": cd.number, "channelName": cd.name, "title": "", "note": format!("redirect to channel {to}")}));
                    items.push(LineupItem {
                        duration_ms: d,
                        flex: true,
                        ..Default::default()
                    });
                }
                Slot::Prog(Pending {
                    prog,
                    hit: Some((id, title, by)),
                }) => {
                    matched += 1;
                    report.push(json!({"status": "matched", "channel": cd.number, "channelName": cd.name, "title": prog.title, "show": prog.show, "season": prog.season, "episode": prog.episode, "year": prog.year, "by": by, "titleId": id}));
                    items.push(LineupItem {
                        title_id: Some(id),
                        duration_ms: prog.duration_ms,
                        title,
                        label: label_of(&prog),
                        ..Default::default()
                    });
                }
                Slot::Prog(Pending { prog, hit: None }) => {
                    let src_id = prog.source_id.clone().unwrap_or_default();
                    let src = src_of(&src_id);
                    let is_friend = prog.rating_key.is_some()
                        && !src_id.is_empty()
                        && !own.contains(&src_id)
                        && prog.kind != "other";
                    if is_friend {
                        let remote = RemoteRef {
                            machine_identifier: src
                                .machine
                                .clone()
                                .unwrap_or_else(|| src_id.clone()),
                            rating_key: prog.rating_key.clone().unwrap_or_default(),
                            title: prog.title.clone(),
                            show: prog.show.clone(),
                            season: prog.season,
                            episode: prog.episode,
                            duration_ms: prog.duration_ms,
                            rating: prog.rating.clone(),
                        };
                        friend += 1;
                        report.push(json!({"status": "friend_server", "channel": cd.number, "channelName": cd.name, "title": prog.title, "show": prog.show, "season": prog.season, "episode": prog.episode, "year": prog.year, "server": src.name, "remote": remote}));
                        items.push(LineupItem {
                            remote: Some(remote),
                            duration_ms: prog.duration_ms,
                            title: show_title(&prog),
                            label: label_of(&prog),
                            ..Default::default()
                        });
                    } else {
                        unmatched += 1;
                        report.push(json!({"status": "unmatched", "channel": cd.number, "channelName": cd.name, "title": prog.title, "show": prog.show, "season": prog.season, "episode": prog.episode, "year": prog.year, "server": src.name, "note": "not in your library"}));
                        items.push(LineupItem {
                            duration_ms: prog.duration_ms,
                            title: show_title(&prog),
                            label: label_of(&prog),
                            missing: true,
                            ..Default::default()
                        });
                    }
                }
            }
        }
        sum.programmes += matched + friend + unmatched;
        sum.matched += matched;
        sum.friend_server += friend;
        sum.unmatched += unmatched;

        let config = json!({ "lineup": items, "keepTimes": true, "startMs": cd.start_ms, "tunarr": { "id": cd.tid, "matched": matched, "friendServer": friend, "unmatched": unmatched } });
        let existing: Option<(i64, String)> =
            sqlx::query_as("SELECT id, origin FROM vchannels WHERE number = $1")
                .bind(cd.number)
                .fetch_optional(pool)
                .await?;
        match existing {
            None => {
                let c = create_channel(
                    pool,
                    NewChannel {
                        number: cd.number,
                        name: cd.name.clone(),
                        logo: cd.logo.clone(),
                        group_title: cd.group.clone(),
                        kind: Some("manual".into()),
                        template: None,
                        config: Some(config),
                        brief: None,
                        classification: Some("none".into()),
                        enabled: Some(true),
                        filler_list_ids: None,
                        allow_friend_servers: Some(opts.allow_friend_servers),
                        origin: Some("tunarr".into()),
                    },
                )
                .await?;
                sum.channel_ids.push(c.id);
                sum.empty += usize::from(matched + friend == 0);
                sum.created += 1;
            }
            Some((id, origin)) if origin == "tunarr" => {
                let patch = json!({"name": cd.name, "logo": cd.logo, "groupTitle": cd.group, "config": config});
                update_channel(
                    pool,
                    id,
                    &ChannelPatch(patch.as_object().cloned().unwrap_or_default()),
                )
                .await?;
                sum.channel_ids.push(id);
                sum.empty += usize::from(matched + friend == 0);
                sum.updated += 1;
            }
            Some(_) => {
                sum.skipped += 1;
                report.push(json!({"status": "skipped", "channel": cd.number, "channelName": cd.name, "note": "a channel with this number was made by hand or by another import"}));
            }
        }
    }

    // filler lists: /api/filler-lists/{id}/programs is a list of program objects
    if let Some(lists) = api
        .get("/api/filler-lists")
        .await
        .ok()
        .flatten()
        .and_then(|v| v.as_array().cloned())
    {
        for fl in lists {
            let (Some(fid), Some(name)) = (s(&fl, "id"), s(&fl, "name")) else {
                continue;
            };
            let progs = api
                .get(&format!("/api/filler-lists/{fid}/programs"))
                .await
                .ok()
                .flatten()
                .and_then(|v| v.as_array().cloned())
                .unwrap_or_default();
            let list_id: i64 = sqlx::query_scalar("INSERT INTO vchannel_filler_lists (name) VALUES ($1) ON CONFLICT (name) DO UPDATE SET name = EXCLUDED.name RETURNING id").bind(&name).fetch_one(pool).await?;
            sqlx::query("DELETE FROM vchannel_filler_items WHERE list_id = $1")
                .bind(list_id)
                .execute(pool)
                .await?;
            let mut pos = 0;
            for pj in progs {
                let p = parse_prog(
                    pj.get("program").filter(|v| v.is_object()).unwrap_or(&pj),
                    0,
                );
                if let Some((r, _)) = index.find(&p, false) {
                    sqlx::query("INSERT INTO vchannel_filler_items (list_id, title_id, duration_ms, position) VALUES ($1,$2,$3,$4)").bind(list_id).bind(r.id).bind(if r.duration_ms > 0 { r.duration_ms } else { p.duration_ms }).bind(pos).execute(pool).await?;
                    pos += 1;
                } else {
                    report.push(json!({"status": "unmatched", "list": name, "title": p.title, "note": "filler item not in your library"}));
                    sum.unmatched += 1;
                }
            }
            sum.filler_lists += 1;
        }
    }

    let by_status: BTreeMap<&str, usize> = BTreeMap::from([
        ("matched", sum.matched),
        ("friend_server", sum.friend_server),
        ("unmatched", sum.unmatched),
    ]);
    sqlx::query("UPDATE vchannel_import_runs SET finished_at = now(), ok = true, summary = $2, report = $3 WHERE id = $1")
        .bind(run_id)
        .bind(json!({"channels": sum.channels, "created": sum.created, "updated": sum.updated, "skipped": sum.skipped, "programmes": sum.programmes, "flex": sum.flex, "counts": by_status, "fillerLists": sum.filler_lists}))
        .bind(Value::Array(report))
        .execute(pool)
        .await?;
    Ok(sum)
}
