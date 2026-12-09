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
        let base = if base_url.trim().is_empty() { DEFAULT_BASE_URL } else { base_url.trim() };
        Self { base: base.trim_end_matches('/').to_owned(), http: reqwest::Client::builder().timeout(std::time::Duration::from_secs(120)).build().unwrap_or_default() }
    }
}

#[async_trait]
impl TunarrApi for HttpTunarr {
    async fn get(&self, path: &str) -> Result<Option<Value>, String> {
        let r = self.http.get(format!("{}{path}", self.base)).send().await.map_err(|e| format!("GET {path}: {e}"))?;
        if r.status().as_u16() == 404 {
            return Ok(None);
        }
        if !r.status().is_success() {
            return Err(format!("GET {path} -> {}", r.status()));
        }
        let body = r.bytes().await.map_err(|e| format!("GET {path}: {e}"))?;
        serde_json::from_slice::<Value>(&body).map(Some).map_err(|e| format!("GET {path}: bad JSON: {e}"))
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
    pub rating_key: Option<String>,
    pub source_name: Option<String>,
    pub source_id: Option<String>,
    pub machine_id: Option<String>,
    pub tmdb: Option<i64>,
    pub imdb: Option<String>,
    pub tvdb: Option<i64>,
}

fn s(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| match v.get(*k) {
        Some(Value::String(x)) if !x.is_empty() => Some(x.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    })
}

fn n(v: &Value, keys: &[&str]) -> Option<i64> {
    keys.iter().find_map(|k| match v.get(*k) {
        Some(Value::Number(x)) => x.as_i64(),
        Some(Value::String(x)) => x.parse().ok(),
        _ => None,
    })
}

/// Read a program object in any of Tunarr's shapes (current and older).
pub fn parse_prog(p: &Value, fallback_duration: i64) -> Prog {
    let sub = s(p, &["subtype", "type"]).unwrap_or_default().to_lowercase();
    let kind = match sub.as_str() {
        "episode" => "episode",
        "movie" => "movie",
        _ => "other",
    }
    .to_owned();
    let nested = |a: &str, b: &str| p.get(a).and_then(|x| x.get(b)).and_then(|x| x.as_str()).map(str::to_owned);
    let show = s(p, &["showTitle", "showName", "grandparentTitle"]).or_else(|| nested("show", "title")).or_else(|| nested("grandparent", "title"));
    let mut prog = Prog {
        kind: if kind == "other" && show.is_some() { "episode".into() } else { kind },
        title: s(p, &["title", "episodeTitle"]).unwrap_or_default(),
        show,
        season: n(p, &["seasonNumber", "season", "parentIndex"]).map(|x| x as i32).or_else(|| p.get("season").and_then(|x| x.get("index")).and_then(|x| x.as_i64()).map(|x| x as i32)),
        episode: n(p, &["episodeNumber", "episode", "index"]).map(|x| x as i32),
        year: n(p, &["year"]).map(|x| x as i32).or_else(|| s(p, &["date", "originallyAvailableAt"]).and_then(|d| d.get(..4).and_then(|y| y.parse().ok()))),
        duration_ms: n(p, &["duration", "durationMs"]).filter(|d| *d > 0).unwrap_or(fallback_duration),
        rating: s(p, &["rating", "contentRating"]),
        rating_key: s(p, &["externalKey", "ratingKey", "plexRatingKey", "serverKey"]),
        source_name: s(p, &["externalSourceName", "serverName"]),
        source_id: s(p, &["externalSourceId", "mediaSourceId"]),
        machine_id: s(p, &["machineIdentifier", "serverMachineIdentifier"]),
        ..Default::default()
    };
    if let Some(src) = s(p, &["externalSourceType"]) {
        if src != "plex" && prog.rating_key.is_some() {
            // a Jellyfin/Emby key is not a Plex ratingKey
            prog.rating_key = None;
        }
    }
    if let Some(ids) = p.get("externalIds").and_then(|v| v.as_array()) {
        for e in ids {
            let src = s(e, &["source", "type"]).unwrap_or_default().to_lowercase();
            let id = s(e, &["id", "sourceId", "value"]);
            match (src.as_str(), id) {
                ("tmdb", Some(i)) => prog.tmdb = i.parse().ok(),
                ("imdb", Some(i)) => prog.imdb = Some(i),
                ("tvdb", Some(i)) => prog.tvdb = i.parse().ok(),
                _ => {}
            }
        }
    }
    prog.tmdb = prog.tmdb.or_else(|| n(p, &["tmdbId"]));
    prog.tvdb = prog.tvdb.or_else(|| n(p, &["tvdbId"]));
    prog.imdb = prog.imdb.clone().or_else(|| s(p, &["imdbId"]));
    prog
}

/// One entry of a channel's lineup after resolving program references.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Prog(Prog),
    Flex(i64),
    Redirect(String),
    Custom(String),
}

/// Turn a `/programming` (or older `/programs`) response into entries.
pub fn parse_programming(v: &Value) -> Vec<Entry> {
    let programs: HashMap<String, Value> = match v.get("programs") {
        Some(Value::Object(m)) => m.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        Some(Value::Array(a)) => a.iter().filter_map(|p| s(p, &["id", "uniqueId"]).map(|id| (id, p.clone()))).collect(),
        _ => HashMap::new(),
    };
    let lineup: Vec<Value> = match v {
        Value::Array(a) => a.clone(),
        _ => v.get("lineup").and_then(|l| l.as_array()).cloned().unwrap_or_default(),
    };
    let mut out = vec![];
    for it in lineup {
        let t = s(&it, &["type"]).unwrap_or_default().to_lowercase();
        let dur = n(&it, &["durationMs", "duration"]).unwrap_or(0);
        match t.as_str() {
            "flex" | "offline" => out.push(Entry::Flex(dur)),
            "redirect" => out.push(Entry::Redirect(s(&it, &["channel", "channelName", "channelNumber"]).unwrap_or_default())),
            "custom" if !programs.contains_key(&s(&it, &["id"]).unwrap_or_default()) => out.push(Entry::Custom(s(&it, &["customShowId", "customShowName"]).unwrap_or_default())),
            _ => {
                let base = s(&it, &["id", "persisted", "programId"]).and_then(|id| programs.get(&id).cloned());
                let mut merged = base.unwrap_or_else(|| it.clone());
                if merged.get("title").is_none() && it.get("title").is_some() {
                    merged = it.clone();
                }
                out.push(Entry::Prog(parse_prog(&merged, dur)));
            }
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
    pub show: Option<String>,
    pub duration_ms: i64,
}

#[derive(Default)]
pub struct LibIndex {
    rows: Vec<LibRow>,
    by_plex: HashMap<String, Vec<usize>>,
    by_tmdb: HashMap<(bool, i64), Vec<usize>>,
    by_tvdb: HashMap<(bool, i64), Vec<usize>>,
    by_imdb: HashMap<String, Vec<usize>>,
    movies: HashMap<String, Vec<usize>>,
    episodes: HashMap<(String, i32, i32), usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum By {
    PlexKey,
    ExternalId,
    TitleYear,
    ShowEpisode,
}

impl LibIndex {
    pub fn from_rows(rows: Vec<LibRow>) -> Self {
        let mut ix = LibIndex::default();
        for (i, r) in rows.iter().enumerate() {
            let is_ep = r.kind == "episode";
            if let Some(k) = &r.plex_key {
                ix.by_plex.entry(k.clone()).or_default().push(i);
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
                if let (Some(sh), Some(se), Some(ep)) = (&r.show, r.season, r.episode) {
                    ix.episodes.entry((norm_title(sh), se, ep)).or_insert(i);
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
                (Some(a), Some(b)) => norm_title(a) == norm_title(b),
                _ => p.season == r.season && p.episode == r.episode,
            }
        } else {
            norm_title(&p.title) == norm_title(&r.name)
        }
    }

    /// Match a programme. `trust_key` says the programme's server is your own, so a ratingKey
    /// match is accepted outright; otherwise it must also agree on names.
    pub fn find(&self, p: &Prog, trust_key: bool) -> Option<(&LibRow, By)> {
        if p.kind == "other" {
            return None;
        }
        let is_ep = p.kind == "episode";
        if let Some(k) = &p.rating_key {
            if let Some(c) = self.by_plex.get(k) {
                if let Some(i) = c.iter().find(|i| (self.rows[**i].kind == "episode") == is_ep && (trust_key || self.agrees(&self.rows[**i], p))) {
                    return Some((&self.rows[*i], By::PlexKey));
                }
            }
        }
        let pick = |c: Option<&Vec<usize>>| c.and_then(|c| c.first().copied());
        let ext = p.tmdb.and_then(|t| pick(self.by_tmdb.get(&(is_ep, t)))).or_else(|| p.tvdb.and_then(|t| pick(self.by_tvdb.get(&(is_ep, t))))).or_else(|| p.imdb.as_ref().and_then(|t| pick(self.by_imdb.get(&t.to_lowercase())).filter(|i| (self.rows[*i].kind == "episode") == is_ep)));
        if let Some(i) = ext {
            return Some((&self.rows[i], By::ExternalId));
        }
        if is_ep {
            if let (Some(sh), Some(se), Some(ep)) = (&p.show, p.season, p.episode) {
                if let Some(i) = self.episodes.get(&(norm_title(sh), se, ep)) {
                    return Some((&self.rows[*i], By::ShowEpisode));
                }
            }
        } else if let Some(c) = self.movies.get(&norm_title(&p.title)) {
            let best = c.iter().find(|i| p.year.is_none() || self.rows[**i].year.is_none() || self.rows[**i].year == p.year).or(None);
            if let Some(i) = best {
                return Some((&self.rows[*i], By::TitleYear));
            }
        }
        None
    }
}

pub async fn load_index(pool: &PgPool) -> Result<LibIndex, sqlx::Error> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(i64, String, String, Option<i32>, Option<i64>, Option<i64>, Option<String>, Option<i32>, Option<i32>, Option<String>, Option<String>, Option<i64>)> = sqlx::query_as(
        "SELECT t.id, t.kind, t.name, t.year, t.tmdb_id, t.tvdb_id, t.imdb_id, se.season_number, t.episode_number, t.metadata->>'plexKey', sh.name,
                (SELECT max(f.duration_ms) FROM files f WHERE f.title_id = t.id AND f.state = 'available')
         FROM titles t
         LEFT JOIN titles se ON se.id = t.parent_id AND se.kind = 'season' AND t.kind = 'episode'
         LEFT JOIN titles sh ON sh.kind = 'show' AND sh.id = COALESCE(se.parent_id, CASE WHEN t.kind = 'episode' THEN t.parent_id END)
         WHERE t.kind IN ('movie', 'episode') AND EXISTS (SELECT 1 FROM files f WHERE f.title_id = t.id AND f.state = 'available')",
    )
    .fetch_all(pool)
    .await?;
    Ok(LibIndex::from_rows(
        rows.into_iter().map(|(id, kind, name, year, tmdb, tvdb, imdb, season, episode, plex_key, show, dur)| LibRow { id, kind, name, year, tmdb, tvdb, imdb, season, episode, plex_key, show, duration_ms: dur.unwrap_or(0) }).collect(),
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
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TunarrSummary {
    pub run_id: i64,
    pub channels: usize,
    pub created: usize,
    pub updated: usize,
    pub skipped: usize,
    pub programmes: usize,
    pub matched: usize,
    pub friend_server: usize,
    pub unmatched: usize,
    pub filler_lists: usize,
}

struct Mapped {
    items: Vec<LineupItem>,
    report: Vec<Value>,
    matched: usize,
    friend: usize,
    unmatched: usize,
    total: usize,
}

/// A resolved programme before the own/friend decision.
struct Pending {
    prog: Prog,
    hit: Option<(i64, i64, String, String, By)>, // id, local duration, title, label, how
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

/// Import everything from Tunarr into Tachyon. `own` sources are decided after matching: a server
/// whose programmes mostly match your library is yours, and unmatched programmes from any other
/// Plex server are reported as "on a friend's server" and kept as remote references.
pub async fn import_tunarr(pool: &PgPool, api: &dyn TunarrApi, opts: &TunarrOptions) -> Result<TunarrSummary, ChannelError> {
    let run_id: i64 = sqlx::query_scalar("INSERT INTO vchannel_import_runs (source) VALUES ('tunarr') RETURNING id").fetch_one(pool).await?;
    let res = run_import(pool, api, opts, run_id).await;
    match &res {
        Ok(_) => {}
        Err(e) => {
            sqlx::query("UPDATE vchannel_import_runs SET finished_at = now(), ok = false, summary = $2 WHERE id = $1").bind(run_id).bind(json!({"error": e.to_string()})).execute(pool).await?;
        }
    }
    res
}

async fn run_import(pool: &PgPool, api: &dyn TunarrApi, opts: &TunarrOptions, run_id: i64) -> Result<TunarrSummary, ChannelError> {
    let bad = ChannelError::Invalid;
    let channels = api.get("/api/channels").await.map_err(bad)?.ok_or_else(|| bad("Tunarr has no /api/channels".into()))?;
    let channels = channels.as_array().cloned().ok_or_else(|| bad("/api/channels did not return a list".into()))?;
    let sources = api.get("/api/media-sources").await.ok().flatten().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    let mut machine_by_source: HashMap<String, String> = HashMap::new();
    for src in &sources {
        let m = s(src, &["uuid", "machineIdentifier", "clientIdentifier"]);
        for key in [s(src, &["id"]), s(src, &["name"])].into_iter().flatten() {
            if let Some(m) = &m {
                machine_by_source.insert(key, m.clone());
            }
        }
    }
    let index = load_index(pool).await?;

    // custom shows can be referenced from lineups
    let mut custom: HashMap<String, Vec<Prog>> = HashMap::new();
    if let Some(list) = api.get("/api/custom-shows").await.ok().flatten().and_then(|v| v.as_array().cloned()) {
        for cs in list {
            let (Some(id), name) = (s(&cs, &["id"]), s(&cs, &["name"])) else { continue };
            let progs = api.get(&format!("/api/custom-shows/{id}/programs")).await.ok().flatten().map(|v| parse_programming(&json!({"lineup": v.as_array().cloned().unwrap_or_default()}))).unwrap_or_default();
            let progs: Vec<Prog> = progs.into_iter().filter_map(|e| if let Entry::Prog(p) = e { Some(p) } else { None }).collect();
            custom.insert(id, progs.clone());
            if let Some(nm) = name {
                custom.insert(nm, progs);
            }
        }
    }

    // pass 1: read every channel's lineup and match locally
    struct ChanData {
        tid: String,
        number: i32,
        name: String,
        logo: Option<String>,
        group: Option<String>,
        pend: Vec<Result<Pending, String>>, // Err = redirect/other note
        flex: usize,
    }
    let mut data: Vec<ChanData> = vec![];
    let mut per_source: HashMap<String, (usize, usize)> = HashMap::new(); // source -> (matched, total)
    for c in &channels {
        let Some(tid) = s(c, &["id"]) else { continue };
        let number = n(c, &["number"]).unwrap_or(0) as i32;
        if number <= 0 {
            continue;
        }
        let name = s(c, &["name"]).unwrap_or_else(|| format!("Channel {number}"));
        let prog_json = match api.get(&format!("/api/channels/{tid}/programming")).await {
            Ok(Some(v)) => Some(v),
            _ => match api.get(&format!("/api/channels/{tid}/lineup")).await {
                Ok(Some(v)) => Some(v),
                _ => api.get(&format!("/api/channels/{tid}/programs")).await.ok().flatten(),
            },
        };
        let entries = prog_json.as_ref().map(parse_programming).unwrap_or_default();
        let mut pend = vec![];
        let mut flex = 0;
        let mut queue: Vec<Entry> = entries;
        let mut i = 0;
        while i < queue.len() {
            match queue[i].clone() {
                Entry::Flex(_) => flex += 1,
                Entry::Redirect(to) => pend.push(Err(format!("redirect to channel {to}"))),
                Entry::Custom(id) => match custom.get(&id) {
                    Some(ps) => {
                        let at = i + 1;
                        for (k, p) in ps.iter().enumerate() {
                            queue.insert(at + k, Entry::Prog(p.clone()));
                        }
                    }
                    None => pend.push(Err(format!("custom show {id} not found"))),
                },
                Entry::Prog(p) => {
                    let src = p.source_name.clone().or(p.source_id.clone()).unwrap_or_default();
                    let hit = index.find(&p, opts.own_servers.iter().any(|o| o.eq_ignore_ascii_case(&src) || p.machine_id.as_deref() == Some(o)));
                    let e = per_source.entry(src).or_default();
                    e.1 += 1;
                    let hit = hit.map(|(r, by)| {
                        e.0 += 1;
                        (r.id, r.duration_ms, if r.kind == "episode" { r.show.clone().unwrap_or_default() } else { r.name.clone() }, label_of(&p), by)
                    });
                    pend.push(Ok(Pending { prog: p, hit }));
                }
            }
            i += 1;
        }
        data.push(ChanData { tid, number, name, logo: c.get("icon").and_then(|i| i.get("path")).and_then(|p| p.as_str()).filter(|p| !p.is_empty()).map(str::to_owned), group: s(c, &["groupTitle"]), pend, flex });
    }

    // which servers are yours
    let own: HashSet<String> = per_source.iter().filter(|(k, (m, t))| opts.own_servers.iter().any(|o| o.eq_ignore_ascii_case(k)) || (*t > 0 && *m * 2 >= *t && !k.is_empty())).map(|(k, _)| k.clone()).collect();

    let mut sum = TunarrSummary { run_id, channels: data.len(), ..Default::default() };
    let mut report: Vec<Value> = vec![];
    for cd in data {
        let mut m = Mapped { items: vec![], report: vec![], matched: 0, friend: 0, unmatched: 0, total: 0 };
        for p in cd.pend {
            m.total += 1;
            match p {
                Err(note) => {
                    m.unmatched += 1;
                    m.report.push(json!({"status": "unmatched", "channel": cd.number, "channelName": cd.name, "title": "", "note": note}));
                }
                Ok(Pending { prog, hit: Some((id, dur, title, label, by)) }) => {
                    m.matched += 1;
                    m.items.push(LineupItem { title_id: Some(id), remote: None, duration_ms: if dur > 0 { dur } else { prog.duration_ms }, title, label });
                    let _ = by;
                }
                Ok(Pending { prog, hit: None }) => {
                    let src = prog.source_name.clone().or(prog.source_id.clone()).unwrap_or_default();
                    let is_friend = prog.rating_key.is_some() && !src.is_empty() && !own.contains(&src) && prog.kind != "other";
                    if is_friend {
                        let machine = prog.machine_id.clone().or_else(|| machine_by_source.get(&src).cloned()).or_else(|| prog.source_id.as_ref().and_then(|i| machine_by_source.get(i).cloned())).unwrap_or_else(|| src.clone());
                        let remote = RemoteRef { machine_identifier: machine, rating_key: prog.rating_key.clone().unwrap_or_default(), title: prog.title.clone(), show: prog.show.clone(), season: prog.season, episode: prog.episode, duration_ms: prog.duration_ms, rating: prog.rating.clone() };
                        m.friend += 1;
                        m.report.push(json!({"status": "friend_server", "channel": cd.number, "channelName": cd.name, "title": prog.title, "show": prog.show, "season": prog.season, "episode": prog.episode, "server": src, "remote": remote}));
                        m.items.push(LineupItem { title_id: None, remote: Some(remote), duration_ms: prog.duration_ms, title: show_title(&prog), label: label_of(&prog) });
                    } else {
                        m.unmatched += 1;
                        m.report.push(json!({"status": "unmatched", "channel": cd.number, "channelName": cd.name, "title": prog.title, "show": prog.show, "season": prog.season, "episode": prog.episode, "year": prog.year, "server": src, "note": "not in your library"}));
                    }
                }
            }
        }
        sum.programmes += m.total;
        sum.matched += m.matched;
        sum.friend_server += m.friend;
        sum.unmatched += m.unmatched;
        report.extend(m.report);
        let _ = cd.flex;

        let config = json!({ "lineup": m.items, "tunarr": { "id": cd.tid, "matched": m.matched, "friendServer": m.friend, "unmatched": m.unmatched } });
        let existing: Option<(i64, String)> = sqlx::query_as("SELECT id, origin FROM vchannels WHERE number = $1").bind(cd.number).fetch_optional(pool).await?;
        match existing {
            None => {
                create_channel(pool, NewChannel { number: cd.number, name: cd.name.clone(), logo: cd.logo.clone(), group_title: cd.group.clone(), kind: Some("manual".into()), template: None, config: Some(config), brief: None, classification: Some("none".into()), enabled: Some(true), filler_list_ids: None, allow_friend_servers: Some(opts.allow_friend_servers), origin: Some("tunarr".into()) }).await?;
                sum.created += 1;
            }
            Some((id, origin)) if origin == "tunarr" => {
                let patch = json!({"name": cd.name, "logo": cd.logo, "groupTitle": cd.group, "config": config});
                update_channel(pool, id, &ChannelPatch(patch.as_object().cloned().unwrap_or_default())).await?;
                sum.updated += 1;
            }
            Some(_) => {
                sum.skipped += 1;
                report.push(json!({"status": "skipped", "channel": cd.number, "channelName": cd.name, "note": "a channel with this number was made by hand or by another import"}));
            }
        }
    }

    // filler lists
    if let Some(lists) = api.get("/api/filler-lists").await.ok().flatten().and_then(|v| v.as_array().cloned()) {
        for fl in lists {
            let (Some(fid), Some(name)) = (s(&fl, &["id"]), s(&fl, &["name"])) else { continue };
            let progs = api.get(&format!("/api/filler-lists/{fid}/programs")).await.ok().flatten().map(|v| parse_programming(&json!({"lineup": v.as_array().cloned().unwrap_or_default()}))).unwrap_or_default();
            let list_id: i64 = sqlx::query_scalar("INSERT INTO vchannel_filler_lists (name) VALUES ($1) ON CONFLICT (name) DO UPDATE SET name = EXCLUDED.name RETURNING id").bind(&name).fetch_one(pool).await?;
            sqlx::query("DELETE FROM vchannel_filler_items WHERE list_id = $1").bind(list_id).execute(pool).await?;
            let mut pos = 0;
            for e in progs {
                if let Entry::Prog(p) = e {
                    if let Some((r, _)) = index.find(&p, false) {
                        sqlx::query("INSERT INTO vchannel_filler_items (list_id, title_id, duration_ms, position) VALUES ($1,$2,$3,$4)").bind(list_id).bind(r.id).bind(if r.duration_ms > 0 { r.duration_ms } else { p.duration_ms }).bind(pos).execute(pool).await?;
                        pos += 1;
                    } else {
                        report.push(json!({"status": "unmatched", "list": name, "title": p.title, "note": "filler item not in your library"}));
                        sum.unmatched += 1;
                    }
                }
            }
            sum.filler_lists += 1;
        }
    }

    let by_status: BTreeMap<&str, usize> = BTreeMap::from([("matched", sum.matched), ("friend_server", sum.friend_server), ("unmatched", sum.unmatched)]);
    sqlx::query("UPDATE vchannel_import_runs SET finished_at = now(), ok = true, summary = $2, report = $3 WHERE id = $1")
        .bind(run_id)
        .bind(json!({"channels": sum.channels, "created": sum.created, "updated": sum.updated, "skipped": sum.skipped, "programmes": sum.programmes, "counts": by_status, "fillerLists": sum.filler_lists}))
        .bind(Value::Array(report))
        .execute(pool)
        .await?;
    Ok(sum)
}
