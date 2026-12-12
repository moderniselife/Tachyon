//! Plex watch history <-> Tachyon, per profile.
//!
//! A profile links its own Plex account with a PIN (plex.tv/link, like any Plex app). From then on
//! Tachyon reads, in this order:
//! 1. the account's rows in an old Plex Media Server database the admin imported (the owner and
//!    everyone who watched on that server; matched by Plex user id or name, or assigned by the admin);
//! 2. the account's watch history on plex.tv (`community.plex.tv` GraphQL), which Plex keeps when
//!    "Sync my watch state" is on, with no Plex server running;
//! 3. the watch state on every Plex server the account can still reach (its own and its friends').
//!
//! What the profile finishes in Tachyon is marked watched on the Plex account (Discover's
//! `actions/scrobble`, what Plex Web's "Mark as watched" does); Plex itself carries it to the
//! account's servers that sync watch state. Older watches sent later get their history entry dated
//! afterwards, slowly (plex.tv allows about six such changes a minute).
//!
//! Plex's own ids (`plex://movie/<id>`, `plex://episode/<id>`) are worked out once into `plex_ids`
//! (tmdb/imdb/tvdb for movies and shows; show and numbers for episodes) and shared by everyone.
//! Nothing here ever un-watches anything, and a newer watch on either side wins. None of the
//! endpoints are documented by Plex; they're the ones Plex Web uses.

#![allow(clippy::type_complexity)]

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use chrono::{DateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;
use tachyon_plexfriends::{account, Identity, PlexTv};
use tokio::sync::Mutex;

use crate::admin::AdminAuthed;
use crate::trakt::{find, local_by_ids, Ids};
use crate::{ApiError, ApiState, Authed};

const KEY: &str = "plex_watch";
const METADATA: &str = "https://metadata.provider.plex.tv";
const DISCOVER: &str = "https://discover.provider.plex.tv";
const COMMUNITY: &str = "https://community.plex.tv/api";
/// Pause between requests to plex.tv's metadata and Discover services (shared by every profile).
const SPACING: Duration = Duration::from_millis(300);
/// Plex ids worked out per sync at most (the rest wait for the next one).
const RESOLVE_BUDGET: usize = 4000;
/// Rows sent to Plex per profile per minute at most.
const SEND_BATCH: i64 = 40;
/// A page of a Plex server's library.
const SERVER_PAGE: usize = 200;

// ---- settings and identity ------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Conf {
    /// `X-Plex-Client-Identifier` when friends' servers aren't set up (they have their own).
    client_id: String,
    /// Overrides for tests: plex.tv, clients.plex.tv, metadata, Discover, community.
    plex_tv: String,
    clients: String,
    metadata: String,
    discover: String,
    community: String,
}

fn or<'a>(v: &'a str, d: &'a str) -> &'a str {
    let v = v.trim_end_matches('/');
    if v.is_empty() {
        d
    } else {
        v
    }
}

async fn conf(pool: &PgPool) -> Result<Conf, sqlx::Error> {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
        .bind(KEY)
        .fetch_optional(pool)
        .await?;
    let mut c: Conf = v
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    if c.client_id.is_empty() {
        c.client_id = Identity::generate_client_id();
        let mut stored: Value = sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
            .bind(KEY)
            .fetch_optional(pool)
            .await?
            .unwrap_or_else(|| json!({}));
        stored["clientId"] = json!(c.client_id);
        sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = $2")
            .bind(KEY)
            .bind(stored)
            .execute(pool)
            .await?;
    }
    Ok(c)
}

#[derive(Debug)]
pub(crate) enum PErr {
    /// Try again later (network, 5xx, rate limits).
    Retry(String),
    /// The token is no good: the link needs signing in again.
    Auth,
    Other(String),
}

impl PErr {
    fn msg(&self) -> String {
        match self {
            PErr::Retry(m) | PErr::Other(m) => m.clone(),
            PErr::Auth => "Plex no longer accepts this sign-in: link the account again".into(),
        }
    }
}

fn db(e: sqlx::Error) -> PErr {
    PErr::Retry(format!("database: {e}"))
}

/// One client for plex.tv's services, paced across every caller.
#[derive(Clone)]
pub(crate) struct Px {
    http: reqwest::Client,
    ident: Identity,
    c: Conf,
}

fn pace() -> &'static Mutex<Option<Instant>> {
    static P: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(None))
}

impl Px {
    async fn new(pool: &PgPool) -> Result<Self, sqlx::Error> {
        let c = conf(pool).await?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .connect_timeout(Duration::from_secs(8))
            .build()
            .expect("http client");
        Ok(Self {
            http,
            ident: Identity::new(c.client_id.clone()),
            c,
        })
    }
    fn tv(&self) -> PlexTv {
        PlexTv::with_bases(
            self.ident.clone(),
            or(&self.c.plex_tv, account::PLEX_TV),
            or(&self.c.clients, account::CLIENTS_PLEX_TV),
        )
    }
    fn metadata(&self) -> &str {
        or(&self.c.metadata, METADATA)
    }
    fn discover(&self) -> &str {
        or(&self.c.discover, DISCOVER)
    }
    fn plex_tv(&self) -> &str {
        or(&self.c.plex_tv, account::PLEX_TV)
    }

    fn req(
        &self,
        m: reqwest::Method,
        url: &str,
        token: &str,
        extra: &[(&str, String)],
    ) -> reqwest::RequestBuilder {
        let mut r = self.http.request(m, url);
        for (k, v) in self.ident.headers("Tachyon", Some(token)) {
            r = r.header(k, v);
        }
        for (k, v) in extra {
            r = r.header(*k, v);
        }
        r
    }

    /// Sends a request to one of plex.tv's services, paced, retrying rate limits a few times.
    /// 404 is `Ok(None)`.
    async fn call(
        &self,
        m: reqwest::Method,
        url: &str,
        token: &str,
        extra: &[(&str, String)],
        body: Option<&Value>,
    ) -> Result<Option<Value>, PErr> {
        for attempt in 0..4 {
            {
                let mut last = pace().lock().await;
                if let Some(t) = *last {
                    let since = t.elapsed();
                    if since < SPACING {
                        tokio::time::sleep(SPACING - since).await;
                    }
                }
                *last = Some(Instant::now());
            }
            let mut r = self.req(m.clone(), url, token, extra);
            if let Some(b) = body {
                r = r
                    .header("Content-Type", "application/json")
                    .body(serde_json::to_vec(b).unwrap_or_default());
            }
            let res = r
                .send()
                .await
                .map_err(|e| PErr::Retry(format!("plex.tv: {}", e.without_url())))?;
            let st = res.status().as_u16();
            if st == 429 || st == 503 {
                let wait = res
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(5 << attempt)
                    .clamp(1, 120);
                if attempt < 3 {
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                    continue;
                }
                return Err(PErr::Retry("plex.tv is rate limiting".into()));
            }
            if st == 401 {
                return Err(PErr::Auth);
            }
            if st == 404 {
                return Ok(None);
            }
            if st >= 500 {
                return Err(PErr::Retry(format!("plex.tv answered {st}")));
            }
            if !(200..300).contains(&st) {
                return Err(PErr::Other(format!("plex.tv answered {st}")));
            }
            let bytes = res
                .bytes()
                .await
                .map_err(|e| PErr::Retry(format!("plex.tv: {}", e.without_url())))?;
            if bytes.iter().all(u8::is_ascii_whitespace) {
                return Ok(Some(Value::Null));
            }
            return Ok(Some(serde_json::from_slice(&bytes).unwrap_or(Value::Null)));
        }
        Err(PErr::Retry("plex.tv is rate limiting".into()))
    }

    async fn get(&self, url: &str, token: &str) -> Result<Option<Value>, PErr> {
        self.call(reqwest::Method::GET, url, token, &[], None).await
    }

    /// GraphQL on community.plex.tv; rate limits there come back as errors with `retryAfter`.
    async fn gql(&self, token: &str, query: &str, vars: Value) -> Result<Value, PErr> {
        let url = or(&self.c.community, COMMUNITY).to_owned();
        let body = json!({ "query": query, "variables": vars });
        for _ in 0..4 {
            let v = self
                .call(reqwest::Method::POST, &url, token, &[], Some(&body))
                .await?
                .unwrap_or(Value::Null);
            let errors = v["errors"].as_array().cloned().unwrap_or_default();
            if let Some(e) = errors.iter().find(|e| {
                e.pointer("/extensions/code").and_then(Value::as_str) == Some("RATE_LIMITED")
            }) {
                let wait = e
                    .pointer("/extensions/retryAfter")
                    .and_then(Value::as_u64)
                    .unwrap_or(60)
                    .clamp(1, 300);
                tokio::time::sleep(Duration::from_secs(wait)).await;
                continue;
            }
            if let Some(e) = errors.first() {
                let m = e["message"].as_str().unwrap_or("error");
                if m.to_ascii_lowercase().contains("unauth") {
                    return Err(PErr::Auth);
                }
                return Err(PErr::Other(format!("plex.tv: {m}")));
            }
            return Ok(v["data"].clone());
        }
        Err(PErr::Retry("plex.tv is rate limiting".into()))
    }

    /// The account: (numeric id, uuid, username).
    async fn user(&self, token: &str) -> Result<(Option<i64>, Option<String>, String), PErr> {
        let v = self
            .get(&format!("{}/api/v2/user", self.plex_tv()), token)
            .await?
            .ok_or(PErr::Auth)?;
        Ok((
            v["id"].as_i64(),
            v["uuid"].as_str().map(str::to_owned),
            v["username"]
                .as_str()
                .or_else(|| v["title"].as_str())
                .unwrap_or_default()
                .to_owned(),
        ))
    }

    /// An item on plex.tv's metadata service, with its external ids.
    async fn item(&self, token: &str, id: &str) -> Result<Option<Value>, PErr> {
        let url = format!(
            "{}/library/metadata/{}?includeGuids=1",
            self.metadata(),
            enc(id)
        );
        Ok(self
            .get(&url, token)
            .await?
            .and_then(|v| v.pointer("/MediaContainer/Metadata/0").cloned()))
    }

    /// A show's seasons, or a season's episodes (paged in headers: plex.tv refuses paging in the URL).
    async fn children(&self, token: &str, id: &str) -> Result<Vec<Value>, PErr> {
        let mut all = Vec::new();
        let mut start = 0usize;
        loop {
            let url = format!("{}/library/metadata/{}/children", self.metadata(), enc(id));
            let page = self
                .call(
                    reqwest::Method::GET,
                    &url,
                    token,
                    &[
                        ("X-Plex-Container-Start", start.to_string()),
                        ("X-Plex-Container-Size", "200".into()),
                    ],
                    None,
                )
                .await?
                .unwrap_or(Value::Null);
            let mc = &page["MediaContainer"];
            let items = mc["Metadata"].as_array().cloned().unwrap_or_default();
            let n = items.len();
            all.extend(items);
            start += 200;
            let total = mc["totalSize"].as_u64().unwrap_or(0) as usize;
            if n == 0 || start >= total || start > 5000 {
                break;
            }
        }
        Ok(all)
    }

    /// The Plex id of a movie (type 1) or show (type 2) with an external id (`tmdb://1`).
    async fn matches(&self, token: &str, ty: u8, guid: &str) -> Result<Option<String>, PErr> {
        let url = format!(
            "{}/library/metadata/matches?type={ty}&guid={}",
            self.metadata(),
            enc(guid)
        );
        Ok(self.get(&url, token).await?.and_then(|v| {
            v.pointer("/MediaContainer/Metadata/0/ratingKey")
                .and_then(Value::as_str)
                .map(str::to_owned)
        }))
    }

    /// Whether the account has the item watched.
    async fn watched(&self, token: &str, id: &str) -> Result<bool, PErr> {
        let url = format!("{}/library/metadata/{}/userState", self.discover(), enc(id));
        let v = self.get(&url, token).await?.unwrap_or(Value::Null);
        let states = v
            .pointer("/MediaContainer/UserState")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(states
            .iter()
            .any(|s| s["viewCount"].as_i64().unwrap_or(0) > 0))
    }

    async fn scrobble(&self, token: &str, id: &str) -> Result<(), PErr> {
        let url = format!(
            "{}/actions/scrobble?identifier=tv.plex.provider.discover&key={}",
            self.discover(),
            enc(id)
        );
        self.call(reqwest::Method::GET, &url, token, &[], None)
            .await?;
        Ok(())
    }
}

fn enc(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

// ---- Plex ids ---------------------------------------------------------------------------------

/// `plex://episode/5d9c...` -> ("episode", "5d9c..."); other schemes -> None.
fn plex_guid(g: &str) -> Option<(&str, &str)> {
    let rest = g.strip_prefix("plex://")?;
    let (kind, id) = rest.split_once('/')?;
    let id = id.split(['?', '/']).next().unwrap_or(id);
    (!id.is_empty()).then_some((kind, id))
}

/// External ids from Plex `Guid` tags (`tmdb://1`, `imdb://tt1`, `tvdb://1`).
fn guid_tags(v: &Value) -> Ids {
    let mut tmdb = None;
    let mut imdb = None;
    let mut tvdb = None;
    for g in v["Guid"].as_array().into_iter().flatten() {
        let id = g["id"].as_str().unwrap_or_default();
        if let Some(x) = id.strip_prefix("tmdb://") {
            tmdb = tmdb.or(x.parse().ok());
        } else if let Some(x) = id.strip_prefix("imdb://") {
            imdb = imdb.or(Some(x.to_owned()));
        } else if let Some(x) = id.strip_prefix("tvdb://") {
            tvdb = tvdb.or(x.parse().ok());
        }
    }
    Ids::new(tmdb, imdb, tvdb)
}

/// External ids in an old-agent guid (`com.plexapp.agents.imdb://tt1?lang=en`,
/// `com.plexapp.agents.thetvdb://123/1/2?lang=en`): the movie's or show's.
fn legacy_ids(g: &str) -> Ids {
    let Some((scheme, rest)) = g.split_once("://") else {
        return Ids::default();
    };
    let first = rest.split(['?', '/']).next().unwrap_or_default();
    match scheme.rsplit('.').next().unwrap_or_default() {
        "imdb" => Ids::new(None, Some(first.to_owned()), None),
        "themoviedb" | "tmdb" => Ids::new(first.parse().ok(), None, None),
        "thetvdb" | "tvdb" => Ids::new(None, None, first.parse().ok()),
        _ => Ids::default(),
    }
}

#[derive(Debug, Clone, Default)]
struct IdRow {
    kind: String,
    ids: Ids,
    show: Option<String>,
    season: Option<i32>,
    episode: Option<i32>,
    expanded: bool,
    missing: bool,
}

async fn load_ids(pool: &PgPool, ids: &[String]) -> Result<HashMap<String, IdRow>, sqlx::Error> {
    let rows: Vec<(String, String, Option<i64>, Option<String>, Option<i64>, Option<String>, Option<i32>, Option<i32>, bool, bool)> = sqlx::query_as(
        "SELECT plex_id, kind, tmdb_id, imdb_id, tvdb_id, show_plex_id, season, episode, expanded, missing FROM plex_ids WHERE plex_id = ANY($1)",
    )
    .bind(ids)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, kind, t, i, v, show, season, episode, expanded, missing)| {
                (
                    id,
                    IdRow {
                        kind,
                        ids: Ids::new(t, i, v),
                        show,
                        season,
                        episode,
                        expanded,
                        missing,
                    },
                )
            },
        )
        .collect())
}

async fn store_id(pool: &PgPool, id: &str, r: &IdRow) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO plex_ids (plex_id, kind, tmdb_id, imdb_id, tvdb_id, show_plex_id, season, episode, expanded, missing)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         ON CONFLICT (plex_id) DO UPDATE SET kind = $2,
             tmdb_id = COALESCE($3, plex_ids.tmdb_id), imdb_id = COALESCE($4, plex_ids.imdb_id), tvdb_id = COALESCE($5, plex_ids.tvdb_id),
             show_plex_id = COALESCE($6, plex_ids.show_plex_id), season = COALESCE($7, plex_ids.season), episode = COALESCE($8, plex_ids.episode),
             expanded = plex_ids.expanded OR $9, missing = $10, resolved_at = now()",
    )
    .bind(id)
    .bind(&r.kind)
    .bind(r.ids.tmdb)
    .bind(&r.ids.imdb)
    .bind(r.ids.tvdb)
    .bind(&r.show)
    .bind(r.season)
    .bind(r.episode)
    .bind(r.expanded)
    .bind(r.missing)
    .execute(pool)
    .await?;
    Ok(())
}

/// A plex.tv metadata item as a row of `plex_ids`.
fn row_of(v: &Value) -> IdRow {
    let kind = v["type"].as_str().unwrap_or("other").to_owned();
    let int = |k: &str| v[k].as_i64().map(|n| n as i32);
    match kind.as_str() {
        "episode" => IdRow {
            show: v["grandparentRatingKey"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| {
                    v["grandparentGuid"]
                        .as_str()
                        .and_then(plex_guid)
                        .map(|(_, id)| id.to_owned())
                }),
            season: int("parentIndex"),
            episode: int("index"),
            kind,
            ..Default::default()
        },
        "season" => IdRow {
            show: v["parentRatingKey"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| {
                    v["parentGuid"]
                        .as_str()
                        .and_then(plex_guid)
                        .map(|(_, id)| id.to_owned())
                }),
            season: int("index"),
            kind,
            ..Default::default()
        },
        _ => IdRow {
            ids: guid_tags(v),
            kind,
            ..Default::default()
        },
    }
}

/// Adds every season and episode of a show to `plex_ids` (one request per season).
async fn expand_show(
    pool: &PgPool,
    px: &Px,
    token: &str,
    show: &str,
    budget: &mut usize,
) -> Result<(), PErr> {
    let seasons = px.children(token, show).await?;
    *budget = budget.saturating_sub(1);
    for s in seasons {
        let (Some(sid), Some(sn)) = (s["ratingKey"].as_str(), s["index"].as_i64()) else {
            continue;
        };
        if *budget == 0 {
            return Ok(());
        }
        let eps = px.children(token, sid).await?;
        *budget = budget.saturating_sub(1);
        for e in eps {
            let (Some(eid), Some(en)) = (e["ratingKey"].as_str(), e["index"].as_i64()) else {
                continue;
            };
            store_id(
                pool,
                eid,
                &IdRow {
                    kind: "episode".into(),
                    show: Some(show.to_owned()),
                    season: Some(sn as i32),
                    episode: Some(en as i32),
                    ..Default::default()
                },
            )
            .await
            .map_err(db)?;
        }
    }
    sqlx::query("UPDATE plex_ids SET expanded = true WHERE plex_id = $1")
        .bind(show)
        .execute(pool)
        .await
        .map_err(db)?;
    Ok(())
}

/// Works out the Plex ids not yet in `plex_ids`, within `budget` requests. An episode's show is
/// expanded the first time it's seen, so the rest of that show costs nothing.
async fn resolve(
    pool: &PgPool,
    px: &Px,
    token: &str,
    ids: &[String],
    budget: &mut usize,
) -> Result<usize, PErr> {
    let mut known = load_ids(pool, ids).await.map_err(db)?;
    let mut left = 0;
    for id in ids {
        if known.contains_key(id) {
            continue;
        }
        if *budget == 0 {
            left += 1;
            continue;
        }
        *budget -= 1;
        let row = match px.item(token, id).await? {
            Some(v) => row_of(&v),
            None => IdRow {
                kind: "other".into(),
                missing: true,
                ..Default::default()
            },
        };
        store_id(pool, id, &row).await.map_err(db)?;
        if row.kind == "episode" {
            if let Some(show) = &row.show {
                let have = load_ids(pool, std::slice::from_ref(show))
                    .await
                    .map_err(db)?;
                if !have.get(show).is_some_and(|s| s.expanded) && *budget > 0 {
                    if !have.contains_key(show) {
                        *budget -= 1;
                        if let Some(v) = px.item(token, show).await? {
                            store_id(pool, show, &row_of(&v)).await.map_err(db)?;
                        }
                    }
                    expand_show(pool, px, token, show, budget).await?;
                    // this show's other episodes are known now
                    for (k, v) in load_ids(pool, ids).await.map_err(db)? {
                        known.entry(k).or_insert(v);
                    }
                }
            }
        }
        known.insert(id.clone(), row);
    }
    // shows of episodes that were known already but whose show wasn't looked up
    let shows: Vec<String> = known
        .values()
        .filter_map(|r| r.show.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let have = load_ids(pool, &shows).await.map_err(db)?;
    for s in shows {
        if have.contains_key(&s) {
            continue;
        }
        if *budget == 0 {
            left += 1;
            continue;
        }
        *budget -= 1;
        let row = match px.item(token, &s).await? {
            Some(v) => row_of(&v),
            None => IdRow {
                kind: "show".into(),
                missing: true,
                ..Default::default()
            },
        };
        store_id(pool, &s, &row).await.map_err(db)?;
    }
    Ok(left)
}

// ---- applying plays ---------------------------------------------------------------------------

/// Something watched (or partly watched) on Plex.
#[derive(Debug, Clone, Default)]
struct Play {
    /// The item's Plex id (movie or episode), when known.
    plex: Option<String>,
    episode: bool,
    /// A movie's external ids, when the source had them.
    ids: Ids,
    /// An episode's show (Plex id, or external ids) and numbers, when the source had them.
    show_plex: Option<String>,
    show_ids: Ids,
    season: Option<i32>,
    number: Option<i32>,
    watched: bool,
    position_ms: i64,
    at: Option<DateTime<Utc>>,
}

#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Applied {
    pub read: i64,
    pub watched: i64,
    pub in_progress: i64,
    pub already: i64,
    pub not_in_library: i64,
    /// Plex ids still to be worked out (next sync).
    pub pending: i64,
}

impl Applied {
    fn add(&mut self, o: &Applied) {
        self.read += o.read;
        self.watched += o.watched;
        self.in_progress += o.in_progress;
        self.already += o.already;
        self.not_in_library += o.not_in_library;
        self.pending += o.pending;
    }
}

/// Maps plays to library titles and writes them to the profile's watch state.
async fn apply(
    pool: &PgPool,
    px: &Px,
    token: &str,
    profile: i64,
    plays: &[Play],
    budget: &mut usize,
) -> Result<Applied, PErr> {
    let mut out = Applied {
        read: plays.len() as i64,
        ..Default::default()
    };
    // what needs plex.tv: items with neither ids nor show+numbers, and shows by Plex id
    let mut need: Vec<String> = Vec::new();
    for p in plays {
        let bare = if p.episode {
            p.show_ids.is_empty()
                && (p.show_plex.is_none() || p.season.is_none() || p.number.is_none())
        } else {
            p.ids.is_empty()
        };
        if bare {
            need.extend(p.plex.clone());
        }
        if p.episode && p.show_ids.is_empty() {
            need.extend(p.show_plex.clone());
        }
    }
    need.sort();
    need.dedup();
    out.pending = resolve(pool, px, token, &need, budget).await? as i64;
    let known = load_ids(pool, &need).await.map_err(db)?;
    // second round: the shows of episodes that were just worked out
    let shows: Vec<String> = known
        .values()
        .filter_map(|r| r.show.clone())
        .filter(|s| !known.contains_key(s))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let show_rows = load_ids(pool, &shows).await.map_err(db)?;
    let lookup = |id: &str| known.get(id).or_else(|| show_rows.get(id));

    // movies
    let mut movies: Vec<(Ids, &Play)> = Vec::new();
    // (show ids, season, episode, play)
    let mut eps: Vec<(Ids, i32, i32, &Play)> = Vec::new();
    for p in plays {
        if !p.episode {
            let ids = if p.ids.is_empty() {
                p.plex
                    .as_deref()
                    .and_then(lookup)
                    .filter(|r| r.kind == "movie")
                    .map(|r| r.ids.clone())
                    .unwrap_or_default()
            } else {
                p.ids.clone()
            };
            if ids.is_empty() {
                out.not_in_library += 1;
            } else {
                movies.push((ids, p));
            }
            continue;
        }
        let item = p.plex.as_deref().and_then(lookup);
        let show_plex = p
            .show_plex
            .clone()
            .or_else(|| item.and_then(|r| r.show.clone()));
        let show_ids = if p.show_ids.is_empty() {
            show_plex
                .as_deref()
                .and_then(lookup)
                .map(|r| r.ids.clone())
                .unwrap_or_default()
        } else {
            p.show_ids.clone()
        };
        let season = p.season.or(item.and_then(|r| r.season));
        let number = p.number.or(item.and_then(|r| r.episode));
        match (season, number) {
            (Some(s), Some(n)) if !show_ids.is_empty() => eps.push((show_ids, s, n, p)),
            _ => out.not_in_library += 1,
        }
    }
    let movie_ids: Vec<&Ids> = movies.iter().map(|m| &m.0).collect();
    let local = local_by_ids(pool, "movie", &movie_ids).await.map_err(db)?;
    let mut writes: Vec<(i64, &Play)> = Vec::new();
    for (ids, p) in &movies {
        match find(&local, ids) {
            Some(t) => writes.push((t, p)),
            None => out.not_in_library += 1,
        }
    }
    let show_ids: Vec<&Ids> = eps.iter().map(|e| &e.0).collect();
    let local_shows = local_by_ids(pool, "show", &show_ids).await.map_err(db)?;
    let wanted: Vec<i64> = local_shows
        .values()
        .copied()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let by_num: HashMap<(i64, i32, i32), i64> = sqlx::query_as::<_, (i64, Option<i32>, Option<i32>, i64)>(
        "SELECT CASE WHEN p.kind = 'season' THEN p.parent_id ELSE p.id END,
                CASE WHEN p.kind = 'season' THEN p.season_number ELSE e.season_number END, e.episode_number, e.id
         FROM titles e JOIN titles p ON p.id = e.parent_id
         WHERE e.kind = 'episode' AND (p.id = ANY($1) OR p.parent_id = ANY($1))",
    )
    .bind(&wanted)
    .fetch_all(pool)
    .await
    .map_err(db)?
    .into_iter()
    .filter_map(|(sh, se, en, id)| Some(((sh, se?, en?), id)))
    .collect();
    for (ids, s, n, p) in &eps {
        match find(&local_shows, ids).and_then(|sh| by_num.get(&(sh, *s, *n))) {
            Some(t) => writes.push((*t, p)),
            None => out.not_in_library += 1,
        }
    }

    // newest play per title
    let mut best: HashMap<i64, &Play> = HashMap::new();
    for (t, p) in writes {
        let keep = match best.get(&t) {
            None => true,
            Some(b) => (p.watched, p.at) > (b.watched, b.at),
        };
        if keep {
            best.insert(t, p);
        }
    }
    let mut w_ids = Vec::new();
    let mut w_at = Vec::new();
    let mut p_ids = Vec::new();
    let mut p_pos = Vec::new();
    let mut p_at = Vec::new();
    for (t, p) in &best {
        if p.watched {
            w_ids.push(*t);
            w_at.push(p.at);
        } else if p.position_ms > 0 {
            p_ids.push(*t);
            p_pos.push(p.position_ms);
            p_at.push(p.at.unwrap_or_else(Utc::now));
        }
    }
    for (ids, at) in w_ids.chunks(2000).zip(w_at.chunks(2000)) {
        let at: Vec<DateTime<Utc>> = at.iter().map(|a| a.unwrap_or_else(Utc::now)).collect();
        out.watched += sqlx::query(
            "INSERT INTO watch_state (profile_id, title_id, position_ms, played, play_count, last_played)
             SELECT $1, x.t, 0, true, 1, x.w FROM unnest($2::bigint[], $3::timestamptz[]) AS x(t, w)
             ON CONFLICT (profile_id, title_id) DO UPDATE SET
                 position_ms = 0, played = true, play_count = GREATEST(watch_state.play_count, 1),
                 last_played = GREATEST(watch_state.last_played, EXCLUDED.last_played), updated_at = now()
             WHERE NOT watch_state.played",
        )
        .bind(profile)
        .bind(ids)
        .bind(&at)
        .execute(pool)
        .await
        .map_err(db)?
        .rows_affected() as i64;
        sqlx::query("INSERT INTO plex_watch_known (profile_id, title_id) SELECT $1, t FROM unnest($2::bigint[]) AS t ON CONFLICT DO NOTHING")
            .bind(profile)
            .bind(ids)
            .execute(pool)
            .await
            .map_err(db)?;
    }
    out.already = w_ids.len() as i64 - out.watched;
    for ((ids, pos), at) in p_ids
        .chunks(2000)
        .zip(p_pos.chunks(2000))
        .zip(p_at.chunks(2000))
    {
        out.in_progress += sqlx::query(
            "INSERT INTO watch_state (profile_id, title_id, position_ms, played, play_count, last_played)
             SELECT $1, x.t, x.p, false, 0, x.w FROM unnest($2::bigint[], $3::bigint[], $4::timestamptz[]) AS x(t, p, w)
             ON CONFLICT (profile_id, title_id) DO UPDATE SET position_ms = EXCLUDED.position_ms,
                 last_played = EXCLUDED.last_played, updated_at = now()
             WHERE NOT watch_state.played AND (watch_state.last_played IS NULL OR watch_state.last_played < EXCLUDED.last_played)",
        )
        .bind(profile)
        .bind(ids)
        .bind(pos)
        .bind(at)
        .execute(pool)
        .await
        .map_err(db)?
        .rows_affected() as i64;
    }
    Ok(out)
}

// ---- reading Plex -----------------------------------------------------------------------------

fn parse_date(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}

fn unix(n: i64) -> Option<DateTime<Utc>> {
    (n > 0).then(|| Utc.timestamp_opt(n, 0).single()).flatten()
}

const HISTORY: &str = "query watchHistory($id: ID!, $first: PaginationInt!, $after: String) { user(id: $id) { watchHistory(first: $first, after: $after) { nodes { id date metadataItem { id type } } pageInfo { hasNextPage endCursor } } } }";

/// The account's plex.tv watch history newer than `since`, newest first: (plays, newest date).
async fn cloud_history(
    px: &Px,
    token: &str,
    uuid: &str,
    since: Option<DateTime<Utc>>,
) -> Result<(Vec<Play>, Vec<String>, Option<DateTime<Utc>>), PErr> {
    let mut plays = Vec::new();
    let mut seasons = Vec::new();
    let mut newest = None;
    let mut after: Option<String> = None;
    'pages: for _ in 0..2000 {
        let d = px
            .gql(
                token,
                HISTORY,
                json!({ "id": uuid, "first": 100, "after": after }),
            )
            .await?;
        let page = &d["user"]["watchHistory"];
        for n in page["nodes"].as_array().into_iter().flatten() {
            let at = n["date"].as_str().and_then(parse_date);
            if let (Some(a), Some(s)) = (at, since) {
                if a <= s {
                    break 'pages;
                }
            }
            if newest.is_none() {
                newest = at;
            }
            let (Some(id), ty) = (
                n.pointer("/metadataItem/id").and_then(Value::as_str),
                n.pointer("/metadataItem/type")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ) else {
                continue;
            };
            match ty.to_ascii_lowercase().as_str() {
                "movie" => plays.push(Play {
                    plex: Some(id.to_owned()),
                    watched: true,
                    at,
                    ..Default::default()
                }),
                "episode" => plays.push(Play {
                    plex: Some(id.to_owned()),
                    episode: true,
                    watched: true,
                    at,
                    ..Default::default()
                }),
                "season" => seasons.push(id.to_owned()),
                _ => {}
            }
        }
        if !page["pageInfo"]["hasNextPage"].as_bool().unwrap_or(false) {
            break;
        }
        after = page["pageInfo"]["endCursor"].as_str().map(str::to_owned);
        if after.is_none() {
            break;
        }
    }
    Ok((plays, seasons, newest))
}

/// A whole season marked watched on plex.tv: its episodes.
async fn season_plays(px: &Px, token: &str, season: &str) -> Result<Vec<Play>, PErr> {
    let Some(s) = px.item(token, season).await? else {
        return Ok(Vec::new());
    };
    let row = row_of(&s);
    let eps = px.children(token, season).await?;
    Ok(eps
        .iter()
        .filter_map(|e| {
            Some(Play {
                plex: e["ratingKey"].as_str().map(str::to_owned),
                episode: true,
                show_plex: row.show.clone(),
                season: row.season,
                number: Some(e["index"].as_i64()? as i32),
                watched: true,
                ..Default::default()
            })
        })
        .collect())
}

/// A Plex server's movie or episode, as a play when it's watched or part-watched.
fn server_play(m: &Value) -> Option<Play> {
    let watched = m["viewCount"].as_i64().unwrap_or(0) > 0;
    let position_ms = m["viewOffset"].as_i64().unwrap_or(0);
    if !watched && position_ms <= 0 {
        return None;
    }
    let at = m["lastViewedAt"].as_i64().and_then(unix);
    let guid = m["guid"].as_str().unwrap_or_default();
    match m["type"].as_str()? {
        "movie" => {
            let mut ids = guid_tags(m);
            if ids.is_empty() {
                ids = legacy_ids(guid);
            }
            Some(Play {
                plex: plex_guid(guid).map(|(_, id)| id.to_owned()),
                ids,
                watched,
                position_ms,
                at,
                ..Default::default()
            })
        }
        "episode" => {
            let g = m["grandparentGuid"].as_str().unwrap_or_default();
            let (show_plex, show_ids) = match plex_guid(g) {
                Some((_, id)) => (Some(id.to_owned()), Ids::default()),
                None => (None, legacy_ids(if g.is_empty() { guid } else { g })),
            };
            Some(Play {
                plex: plex_guid(guid).map(|(_, id)| id.to_owned()),
                episode: true,
                show_plex,
                show_ids,
                season: m["parentIndex"].as_i64().map(|n| n as i32),
                number: m["index"].as_i64().map(|n| n as i32),
                watched,
                position_ms,
                at,
                ..Default::default()
            })
        }
        _ => None,
    }
}

#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ServerReport {
    name: String,
    owned: bool,
    reachable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    #[serde(flatten)]
    applied: Applied,
}

/// The first connection to a server that answers (a short check of `/identity`).
async fn connect(
    http: &reqwest::Client,
    px: &Px,
    r: &tachyon_plexfriends::Resource,
    token: &str,
) -> Option<String> {
    for c in account::order_connections(&r.connections) {
        let url = format!("{}/identity", c.uri.trim_end_matches('/'));
        let mut q = http.get(&url).timeout(Duration::from_secs(5));
        for (k, v) in px.ident.headers("Tachyon", Some(token)) {
            q = q.header(k, v);
        }
        if q.send().await.is_ok_and(|res| res.status().is_success()) {
            return Some(c.uri.trim_end_matches('/').to_owned());
        }
    }
    None
}

/// Every watched or part-watched movie and episode on one server, for the token's user.
async fn server_plays(
    http: &reqwest::Client,
    px: &Px,
    base: &str,
    token: &str,
) -> Result<Vec<Play>, String> {
    let get = |path: String, start: usize| {
        let mut q = http
            .get(format!("{base}{path}"))
            .timeout(Duration::from_secs(60));
        for (k, v) in px.ident.headers("Tachyon", Some(token)) {
            q = q.header(k, v);
        }
        q.header("X-Plex-Container-Start", start.to_string())
            .header("X-Plex-Container-Size", SERVER_PAGE.to_string())
    };
    let body = get("/library/sections".into(), 0)
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?
        .bytes()
        .await
        .map_err(|e| e.without_url().to_string())?;
    let sections: Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for s in sections
        .pointer("/MediaContainer/Directory")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let ty = match s["type"].as_str() {
            Some("movie") => 1,
            Some("show") => 4,
            _ => continue,
        };
        let Some(key) = s["key"].as_str() else {
            continue;
        };
        // watched, then part-watched
        for filter in ["viewCount>>=0", "inProgress=1"] {
            let mut start = 0;
            loop {
                let path = format!("/library/sections/{key}/all?type={ty}&includeGuids=1&{filter}");
                let res = get(path, start)
                    .send()
                    .await
                    .map_err(|e| e.without_url().to_string())?;
                if !res.status().is_success() {
                    break; // an older server without this filter
                }
                let body = res.bytes().await.map_err(|e| e.without_url().to_string())?;
                let v: Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
                let mc = &v["MediaContainer"];
                let items = mc["Metadata"].as_array().cloned().unwrap_or_default();
                out.extend(items.iter().filter_map(server_play));
                start += SERVER_PAGE;
                let total = mc["totalSize"].as_u64().unwrap_or(0) as usize;
                if items.is_empty() || start >= total {
                    break;
                }
                // friends' servers are somebody else's: go gently
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
    }
    Ok(out)
}

// ---- an old Plex database ----------------------------------------------------------------------

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DbImport {
    pub accounts: i64,
    pub plays: i64,
    pub skipped: i64,
}

/// Reads watch state for every account in a Plex Media Server library database
/// (`com.plexapp.plugins.library.db`) into `plex_db_accounts` / `plex_db_plays`, replacing what
/// an earlier import left. Profiles assigned before keep their assignment.
pub async fn import_database(pool: &PgPool, path: &std::path::Path) -> Result<DbImport, String> {
    use sqlx::sqlite::SqliteConnectOptions;
    use sqlx::{ConnectOptions, Row};
    if !path.is_file() {
        return Err(format!("{} is not a file Tachyon can see", path.display()));
    }
    let mut conn = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .connect()
        .await
        .map_err(|e| format!("not a Plex database: {e}"))?;
    let accounts = sqlx::query("SELECT id, COALESCE(name, '') FROM accounts")
        .fetch_all(&mut conn)
        .await
        .map_err(|e| format!("not a Plex database: {e}"))?;
    // episodes still in the library: show and numbers
    let in_lib = sqlx::query(
        "SELECT e.guid, s.\"index\", e.\"index\", sh.guid FROM metadata_items e
         JOIN metadata_items s ON s.id = e.parent_id JOIN metadata_items sh ON sh.id = s.parent_id
         WHERE e.metadata_type = 4 AND e.guid IN (SELECT guid FROM metadata_item_settings WHERE view_count > 0 OR view_offset > 0)",
    )
    .fetch_all(&mut conn)
    .await
    .map_err(|e| e.to_string())?;
    let mut ep_info: HashMap<String, (String, i32, i32)> = HashMap::new();
    for r in &in_lib {
        let (g, s, e, sh): (Option<String>, Option<i64>, Option<i64>, Option<String>) =
            (r.get(0), r.get(1), r.get(2), r.get(3));
        if let (Some(g), Some(s), Some(e), Some(sh)) = (g, s, e, sh) {
            ep_info.insert(g, (sh, s as i32, e as i32));
        }
    }
    // gone from the library, but in the play log
    let views = sqlx::query(
        "SELECT guid, MAX(grandparent_guid), MAX(parent_index), MAX(\"index\") FROM metadata_item_views
         WHERE metadata_type = 4 AND grandparent_guid IS NOT NULL GROUP BY guid",
    )
    .fetch_all(&mut conn)
    .await
    .map_err(|e| e.to_string())?;
    for r in &views {
        let (g, sh, s, e): (Option<String>, Option<String>, Option<i64>, Option<i64>) =
            (r.get(0), r.get(1), r.get(2), r.get(3));
        if let (Some(g), Some(sh), Some(s), Some(e)) = (g, sh, s, e) {
            ep_info.entry(g).or_insert((sh, s as i32, e as i32));
        }
    }
    let rows = sqlx::query(
        "SELECT account_id, guid, COALESCE(view_count, 0), COALESCE(view_offset, 0), last_viewed_at FROM metadata_item_settings
         WHERE (view_count > 0 OR view_offset > 0) AND (guid LIKE 'plex://movie/%' OR guid LIKE 'plex://episode/%')",
    )
    .fetch_all(&mut conn)
    .await
    .map_err(|e| e.to_string())?;
    let mut out = DbImport::default();
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    sqlx::query("DELETE FROM plex_db_plays")
        .execute(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query(
        "UPDATE plex_db_accounts SET plays = 0, in_progress = 0, applied_at = NULL, applied = NULL",
    )
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    for a in &accounts {
        let (id, name): (i64, String) = (a.get(0), a.get(1));
        sqlx::query("INSERT INTO plex_db_accounts (account_id, name) VALUES ($1, $2) ON CONFLICT (account_id) DO UPDATE SET name = $2")
            .bind(id)
            .bind(name)
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?;
    }
    let known: HashSet<i64> = accounts.iter().map(|a| a.get::<i64, _>(0)).collect();
    let mut batch: Vec<(
        i64,
        String,
        String,
        Option<String>,
        Option<i32>,
        Option<i32>,
        bool,
        i64,
        Option<DateTime<Utc>>,
    )> = Vec::new();
    for r in &rows {
        let (acct, guid, count, offset, last): (i64, Option<String>, i64, i64, Option<i64>) =
            (r.get(0), r.get(1), r.get(2), r.get(3), r.get(4));
        let guid = guid.unwrap_or_default();
        let Some((kind, id)) = plex_guid(&guid) else {
            out.skipped += 1;
            continue;
        };
        if !known.contains(&acct) {
            out.skipped += 1;
            continue;
        }
        let (show, s, e) = match ep_info.get(&guid) {
            Some((sh, s, e)) => (plex_guid(sh).map(|(_, x)| x.to_owned()), Some(*s), Some(*e)),
            None => (None, None, None),
        };
        batch.push((
            acct,
            id.to_owned(),
            kind.to_owned(),
            show,
            s,
            e,
            count > 0,
            offset.max(0),
            last.and_then(unix),
        ));
    }
    for chunk in batch.chunks(5000) {
        let mut qb = sqlx::QueryBuilder::<sqlx::Postgres>::new(
            "INSERT INTO plex_db_plays (account_id, plex_id, kind, show_plex_id, season, episode, watched, position_ms, at) ",
        );
        qb.push_values(chunk, |mut b, r| {
            b.push_bind(r.0)
                .push_bind(&r.1)
                .push_bind(&r.2)
                .push_bind(&r.3)
                .push_bind(r.4)
                .push_bind(r.5)
                .push_bind(r.6)
                .push_bind(r.7)
                .push_bind(r.8);
        });
        qb.push(" ON CONFLICT (account_id, plex_id) DO UPDATE SET watched = EXCLUDED.watched OR plex_db_plays.watched, position_ms = EXCLUDED.position_ms, at = GREATEST(plex_db_plays.at, EXCLUDED.at)");
        out.plays += qb
            .build()
            .execute(&mut *tx)
            .await
            .map_err(|e| e.to_string())?
            .rows_affected() as i64;
    }
    sqlx::query(
        "UPDATE plex_db_accounts a SET plays = c.w, in_progress = c.p FROM (
             SELECT account_id, count(*) FILTER (WHERE watched) AS w, count(*) FILTER (WHERE NOT watched) AS p FROM plex_db_plays GROUP BY account_id
         ) c WHERE c.account_id = a.account_id",
    )
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    sqlx::query(
        "DELETE FROM plex_db_accounts WHERE plays = 0 AND in_progress = 0 AND profile_id IS NULL",
    )
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    out.accounts = sqlx::query_scalar("SELECT count(*) FROM plex_db_accounts")
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
    match_accounts(pool).await.map_err(|e| e.to_string())?;
    Ok(out)
}

/// Gives unassigned database accounts to the linked profile with the same Plex user id or name.
/// The server owner is account 1 in its own database, so the name is what matches them.
async fn match_accounts(pool: &PgPool) -> Result<u64, sqlx::Error> {
    Ok(sqlx::query(
        "UPDATE plex_db_accounts a SET profile_id = l.profile_id, applied_at = NULL FROM plex_watch_links l
         WHERE a.profile_id IS NULL AND (l.plex_user_id = a.account_id OR (a.name <> '' AND lower(l.username) = lower(a.name)))
           AND NOT EXISTS (SELECT 1 FROM plex_db_accounts b WHERE b.profile_id = l.profile_id)",
    )
    .execute(pool)
    .await?
    .rows_affected())
}

async fn db_plays(pool: &PgPool, account: i64) -> Result<Vec<Play>, sqlx::Error> {
    let rows: Vec<(String, String, Option<String>, Option<i32>, Option<i32>, bool, i64, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT plex_id, kind, show_plex_id, season, episode, watched, position_ms, at FROM plex_db_plays WHERE account_id = $1",
    )
    .bind(account)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, kind, show, s, e, watched, pos, at)| Play {
            plex: Some(id),
            episode: kind == "episode",
            show_plex: show,
            season: s,
            number: e,
            watched,
            position_ms: pos,
            at,
            ..Default::default()
        })
        .collect())
}

/// Any working Plex token, for looking up ids when an assigned database account's profile isn't
/// linked: the profile's own, another link's, or the friends' servers account.
async fn any_token(pool: &PgPool, profile: Option<i64>) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT t FROM (
             SELECT token AS t, 0 AS o FROM plex_watch_links WHERE profile_id = $1
             UNION ALL SELECT token, 1 FROM plex_watch_links WHERE error IS NULL
             UNION ALL SELECT value->>'token', 2 FROM settings WHERE key = 'plex_account'
         ) x WHERE t IS NOT NULL AND t <> '' ORDER BY o LIMIT 1",
    )
    .bind(profile)
    .fetch_optional(pool)
    .await
}

/// Applies an assigned database account's plays to its profile.
async fn apply_db_account(pool: &PgPool, px: &Px, account: i64) -> Result<Applied, PErr> {
    let profile: Option<i64> =
        sqlx::query_scalar("SELECT profile_id FROM plex_db_accounts WHERE account_id = $1")
            .bind(account)
            .fetch_optional(pool)
            .await
            .map_err(db)?
            .flatten();
    let Some(profile) = profile else {
        return Ok(Applied::default());
    };
    let token = any_token(pool, Some(profile))
        .await
        .map_err(db)?
        .ok_or_else(|| {
            PErr::Other(
                "link a Plex account first: Tachyon asks plex.tv what old items were".into(),
            )
        })?;
    let plays = db_plays(pool, account).await.map_err(db)?;
    let mut budget = RESOLVE_BUDGET * 3;
    let a = apply(pool, px, &token, profile, &plays, &mut budget).await?;
    // finished only when nothing is left to look up
    sqlx::query("UPDATE plex_db_accounts SET applied = $2, applied_at = CASE WHEN $3 THEN now() ELSE NULL END WHERE account_id = $1")
        .bind(account)
        .bind(serde_json::to_value(&a).unwrap_or_default())
        .bind(a.pending == 0)
        .execute(pool)
        .await
        .map_err(db)?;
    Ok(a)
}

// ---- sending to Plex ---------------------------------------------------------------------------

/// The Plex id of a library movie or episode, worked out through plex.tv when needed.
async fn plex_id_of(
    pool: &PgPool,
    px: &Px,
    token: &str,
    title: i64,
) -> Result<Option<String>, PErr> {
    let r: Option<(String, Option<i64>, Option<String>, Option<i64>, Option<i32>, Option<i32>, Option<i64>, Option<String>, Option<i64>)> = sqlx::query_as(
        "SELECT t.kind, t.tmdb_id, COALESCE(t.imdb_id, t.metadata->>'imdbId'), t.tvdb_id,
                CASE WHEN p.kind = 'season' THEN p.season_number ELSE t.season_number END, t.episode_number,
                s.tmdb_id, COALESCE(s.imdb_id, s.metadata->>'imdbId'), s.tvdb_id
         FROM titles t LEFT JOIN titles p ON p.id = t.parent_id
         LEFT JOIN titles s ON s.id = CASE WHEN p.kind = 'season' THEN p.parent_id ELSE p.id END
         WHERE t.id = $1",
    )
    .bind(title)
    .fetch_optional(pool)
    .await
    .map_err(db)?;
    let Some((kind, tm, im, tv, season, number, stm, sim, stv)) = r else {
        return Ok(None);
    };
    let (ids, pkind, ty) = match kind.as_str() {
        "movie" => (Ids::new(tm, im, tv), "movie", 1u8),
        "episode" => (Ids::new(stm, sim, stv), "show", 2u8),
        _ => return Ok(None),
    };
    if ids.is_empty() {
        return Ok(None);
    }
    let cached: Option<String> = sqlx::query_scalar(
        "SELECT plex_id FROM plex_ids WHERE kind = $1 AND NOT missing AND (tmdb_id = $2 OR imdb_id = $3 OR tvdb_id = $4) LIMIT 1",
    )
    .bind(pkind)
    .bind(ids.tmdb)
    .bind(&ids.imdb)
    .bind(ids.tvdb)
    .fetch_optional(pool)
    .await
    .map_err(db)?;
    let id = match cached {
        Some(c) => c,
        None => {
            let mut found = None;
            let tries = [
                ids.tvdb.filter(|_| ty == 2).map(|v| format!("tvdb://{v}")),
                ids.tmdb.map(|v| format!("tmdb://{v}")),
                ids.imdb.as_ref().map(|v| format!("imdb://{v}")),
                ids.tvdb.filter(|_| ty == 1).map(|v| format!("tvdb://{v}")),
            ];
            for g in tries.into_iter().flatten() {
                if let Some(k) = px.matches(token, ty, &g).await? {
                    found = Some(k);
                    break;
                }
            }
            let Some(k) = found else { return Ok(None) };
            let row = match px.item(token, &k).await? {
                Some(v) => row_of(&v),
                None => IdRow {
                    kind: pkind.into(),
                    ids: ids.clone(),
                    ..Default::default()
                },
            };
            store_id(pool, &k, &row).await.map_err(db)?;
            k
        }
    };
    if kind == "movie" {
        return Ok(Some(id));
    }
    let (Some(season), Some(number)) = (season, number) else {
        return Ok(None);
    };
    let find_ep = || async {
        sqlx::query_scalar::<_, String>("SELECT plex_id FROM plex_ids WHERE show_plex_id = $1 AND season = $2 AND episode = $3 LIMIT 1")
            .bind(&id)
            .bind(season)
            .bind(number)
            .fetch_optional(pool)
            .await
            .map_err(db)
    };
    if let Some(e) = find_ep().await? {
        return Ok(Some(e));
    }
    let expanded: bool = sqlx::query_scalar("SELECT expanded FROM plex_ids WHERE plex_id = $1")
        .bind(&id)
        .fetch_optional(pool)
        .await
        .map_err(db)?
        .unwrap_or(false);
    if !expanded {
        let mut budget = 200;
        expand_show(pool, px, token, &id, &mut budget).await?;
        return find_ep().await;
    }
    Ok(None)
}

/// Marks what the profile finished here since the last look as watched on its Plex account.
async fn send_watched(pool: &PgPool, px: &Px, profile: i64) -> Result<i64, PErr> {
    let link: Option<(String, bool, bool, DateTime<Utc>)> = sqlx::query_as(
        "SELECT token, send_to_plex, send_earlier, sent_until FROM plex_watch_links WHERE profile_id = $1 AND error IS NULL",
    )
    .bind(profile)
    .fetch_optional(pool)
    .await
    .map_err(db)?;
    let Some((token, on, earlier, until)) = link else {
        return Ok(0);
    };
    if !on {
        return Ok(0);
    }
    let since = if earlier {
        Utc.timestamp_opt(0, 0).unwrap()
    } else {
        until
    };
    let rows: Vec<(i64, Option<DateTime<Utc>>, DateTime<Utc>)> = sqlx::query_as(
        "SELECT w.title_id, w.last_played, w.updated_at FROM watch_state w JOIN titles t ON t.id = w.title_id
         WHERE w.profile_id = $1 AND w.played AND w.updated_at > $2 AND t.kind IN ('movie', 'episode')
           AND NOT EXISTS (SELECT 1 FROM plex_watch_known k WHERE k.profile_id = w.profile_id AND k.title_id = w.title_id)
         ORDER BY w.updated_at LIMIT $3",
    )
    .bind(profile)
    .bind(since)
    .bind(SEND_BATCH)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    let mut sent = 0;
    let mut reached = since;
    for (title, last, updated) in &rows {
        if let Some(id) = plex_id_of(pool, px, &token, *title).await? {
            if !px.watched(&token, &id).await? {
                px.scrobble(&token, &id).await?;
                sent += 1;
                // an old watch: date its new history entry later
                if let Some(at) = last.filter(|a| *a < Utc::now() - chrono::Duration::hours(6)) {
                    sqlx::query("INSERT INTO plex_watch_dates (profile_id, plex_id, at) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING")
                        .bind(profile)
                        .bind(&id)
                        .bind(at)
                        .execute(pool)
                        .await
                        .map_err(db)?;
                }
            }
        }
        sqlx::query("INSERT INTO plex_watch_known (profile_id, title_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
            .bind(profile)
            .bind(title)
            .execute(pool)
            .await
            .map_err(db)?;
        reached = *updated;
    }
    let done = (rows.len() as i64) < SEND_BATCH;
    sqlx::query(
        "UPDATE plex_watch_links SET sent_until = GREATEST(sent_until, $2),
                send_earlier = send_earlier AND NOT $3 WHERE profile_id = $1",
    )
    .bind(profile)
    .bind(reached.max(until))
    .bind(done)
    .execute(pool)
    .await
    .map_err(db)?;
    Ok(sent)
}

/// Dates up to `n` history entries Tachyon created for older watches.
async fn fix_dates(pool: &PgPool, px: &Px, n: i64) -> Result<(), PErr> {
    let due: Vec<(i64, String, DateTime<Utc>, String, Option<String>)> = sqlx::query_as(
        "SELECT d.profile_id, d.plex_id, d.at, l.token, l.plex_uuid FROM plex_watch_dates d JOIN plex_watch_links l USING (profile_id)
         WHERE l.error IS NULL ORDER BY d.created_at LIMIT $1",
    )
    .bind(n)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    for (profile, id, at, token, uuid) in due {
        let Some(uuid) = uuid else { continue };
        let d = px
            .gql(&token, "query newestHistory($id: ID!, $first: PaginationInt!) { user(id: $id) { watchHistory(first: $first) { nodes { id metadataItem { id } } } } }", json!({ "id": uuid, "first": 100 }))
            .await?;
        let entry = d
            .pointer("/user/watchHistory/nodes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|n| n.pointer("/metadataItem/id").and_then(Value::as_str) == Some(&id))
            .and_then(|n| n["id"].as_str().map(str::to_owned));
        let gone = match entry {
            Some(e) => {
                px.gql(
                    &token,
                    "mutation updateActivityDate($id: ID!, $input: UpdateActivityInput!) { updateActivity(id: $id, input: $input) { id } }",
                    json!({ "id": e, "input": { "date": at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true) } }),
                )
                .await?;
                true
            }
            None => false,
        };
        sqlx::query(
            "WITH x AS (UPDATE plex_watch_dates SET tries = tries + 1 WHERE profile_id = $1 AND plex_id = $2 RETURNING tries)
             DELETE FROM plex_watch_dates WHERE profile_id = $1 AND plex_id = $2 AND ($3 OR (SELECT tries FROM x) >= 3)",
        )
        .bind(profile)
        .bind(&id)
        .bind(gone)
        .execute(pool)
        .await
        .map_err(db)?;
    }
    Ok(())
}

// ---- a profile's sync ---------------------------------------------------------------------------

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    old_database: Option<Applied>,
    history: Applied,
    servers: Vec<ServerReport>,
    sent: i64,
}

pub async fn sync_profile(pool: &PgPool, profile: i64) -> Result<SyncResult, String> {
    let px = Px::new(pool).await.map_err(|e| e.to_string())?;
    let r = sync_inner(pool, &px, profile).await;
    if let Err(PErr::Auth) = &r {
        let _ = sqlx::query("UPDATE plex_watch_links SET error = $2 WHERE profile_id = $1")
            .bind(profile)
            .bind(PErr::Auth.msg())
            .execute(pool)
            .await;
    }
    r.map_err(|e| e.msg())
}

async fn sync_inner(pool: &PgPool, px: &Px, profile: i64) -> Result<SyncResult, PErr> {
    let link: Option<(String, Option<String>, Option<DateTime<Utc>>, bool)> = sqlx::query_as(
        "SELECT token, plex_uuid, history_until, servers_at IS NULL OR servers_at < now() - interval '20 hours' FROM plex_watch_links WHERE profile_id = $1",
    )
    .bind(profile)
    .fetch_optional(pool)
    .await
    .map_err(db)?;
    let Some((token, uuid, since, servers_due)) = link else {
        return Err(PErr::Other("this profile is not linked to Plex".into()));
    };
    let mut out = SyncResult::default();
    let mut budget = RESOLVE_BUDGET;

    // 1. an old database's rows for this account, once
    match_accounts(pool).await.map_err(db)?;
    let accounts: Vec<i64> = sqlx::query_scalar(
        "SELECT account_id FROM plex_db_accounts WHERE profile_id = $1 AND applied_at IS NULL",
    )
    .bind(profile)
    .fetch_all(pool)
    .await
    .map_err(db)?;
    for a in accounts {
        let r = apply_db_account(pool, px, a).await?;
        out.old_database
            .get_or_insert_with(Applied::default)
            .add(&r);
    }

    // 2. plex.tv's watch history
    if let Some(uuid) = &uuid {
        let (mut plays, seasons, newest) = cloud_history(px, &token, uuid, since).await?;
        for s in seasons {
            plays.extend(season_plays(px, &token, &s).await?);
        }
        out.history = apply(pool, px, &token, profile, &plays, &mut budget).await?;
        // only move on when everything was worked out (or it'd be skipped next time)
        if out.history.pending == 0 {
            if let Some(n) = newest {
                sqlx::query("UPDATE plex_watch_links SET history_until = $2 WHERE profile_id = $1")
                    .bind(profile)
                    .bind(n)
                    .execute(pool)
                    .await
                    .map_err(db)?;
            }
        }
    }

    // 3. the account's Plex servers, about once a day
    if servers_due {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .build()
            .expect("http client");
        let resources = px.tv().resources(&token).await.map_err(|e| match e {
            account::AccountError::Status(401) => PErr::Auth,
            e => PErr::Retry(e.to_string()),
        })?;
        for r in resources {
            let mut rep = ServerReport {
                name: r.name.clone(),
                owned: r.owned,
                ..Default::default()
            };
            let server_token = r.access_token.clone().unwrap_or_else(|| token.clone());
            match connect(&http, px, &r, &server_token).await {
                None => rep.error = Some("not reachable".into()),
                Some(base) => {
                    rep.reachable = true;
                    match server_plays(&http, px, &base, &server_token).await {
                        Ok(plays) => {
                            rep.applied =
                                apply(pool, px, &token, profile, &plays, &mut budget).await?
                        }
                        Err(e) => rep.error = Some(e),
                    }
                }
            }
            out.servers.push(rep);
        }
        sqlx::query("UPDATE plex_watch_links SET servers_at = now() WHERE profile_id = $1")
            .bind(profile)
            .execute(pool)
            .await
            .map_err(db)?;
    }

    // 4. anything waiting to go to Plex
    out.sent = send_watched(pool, px, profile).await?;
    Ok(out)
}

async fn run_claimed(pool: &PgPool, profile: i64) {
    let r = sync_profile(pool, profile).await;
    let (value, failed) = match &r {
        Ok(s) => (serde_json::to_value(s).unwrap_or_default(), false),
        Err(e) => (json!({ "error": e }), true),
    };
    if let Err(e) = &r {
        tracing::warn!("plex watch sync of profile {profile} failed: {e}");
    }
    // a good sync is repeated in 30 minutes (only new history is read), a failed one in about 10
    let _ = sqlx::query(
        "UPDATE plex_watch_links SET sync_started_at = NULL, last_sync = $2,
                last_sync_at = CASE WHEN $3 THEN now() - interval '20 minutes' ELSE now() END
         WHERE profile_id = $1",
    )
    .bind(profile)
    .bind(value)
    .bind(failed)
    .execute(pool)
    .await;
}

async fn claim_sync(pool: &PgPool, profile: i64) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query("UPDATE plex_watch_links SET sync_started_at = now() WHERE profile_id = $1 AND (sync_started_at IS NULL OR sync_started_at < now() - interval '2 hours')")
        .bind(profile)
        .execute(pool)
        .await?
        .rows_affected()
        > 0)
}

fn db_running() -> &'static std::sync::atomic::AtomicBool {
    static R: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    &R
}

/// Applies database accounts the admin assigned to profiles that aren't linked to Plex.
async fn apply_assigned(pool: &PgPool, px: &Px) {
    use std::sync::atomic::Ordering;
    if db_running().swap(true, Ordering::SeqCst) {
        return;
    }
    let due: Vec<i64> = sqlx::query_scalar(
        "SELECT a.account_id FROM plex_db_accounts a WHERE a.profile_id IS NOT NULL AND a.applied_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM plex_watch_links l WHERE l.profile_id = a.profile_id)",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    for a in due {
        if let Err(e) = apply_db_account(pool, px, a).await {
            tracing::warn!("plex database account {a}: {}", e.msg());
            let _ = sqlx::query("UPDATE plex_db_accounts SET applied = $2 WHERE account_id = $1")
                .bind(a)
                .bind(json!({ "error": e.msg() }))
                .execute(pool)
                .await;
        }
    }
    db_running().store(false, Ordering::SeqCst);
}

/// Every minute: send new watches to Plex, date a few old ones, and sync profiles that are due.
pub async fn background_tick(pool: &PgPool) {
    let Ok(px) = Px::new(pool).await else { return };
    let links: Vec<i64> = sqlx::query_scalar("SELECT profile_id FROM plex_watch_links WHERE error IS NULL AND send_to_plex AND (sync_started_at IS NULL)")
        .fetch_all(pool)
        .await
        .unwrap_or_default();
    for p in links {
        if let Err(e) = send_watched(pool, &px, p).await {
            tracing::debug!("plex watch send for profile {p}: {}", e.msg());
        }
    }
    if let Err(e) = fix_dates(pool, &px, 5).await {
        tracing::debug!("plex watch dates: {}", e.msg());
    }
    let due: Vec<i64> = sqlx::query_scalar(
        "SELECT profile_id FROM plex_watch_links WHERE error IS NULL AND (last_sync_at IS NULL OR last_sync_at < now() - interval '30 minutes') LIMIT 3",
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    for p in due {
        if claim_sync(pool, p).await.unwrap_or(false) {
            let pool = pool.clone();
            tokio::spawn(async move { run_claimed(&pool, p).await });
        }
    }
    let pool2 = pool.clone();
    tokio::spawn(async move { apply_assigned(&pool2, &px).await });
}

pub fn spawn_workers(pool: PgPool) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(45)).await;
        loop {
            background_tick(&pool).await;
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
}

// ---- routes -------------------------------------------------------------------------------------

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/plex-watch/status", get(status))
        .route("/plex-watch/link/start", post(link_start))
        .route("/plex-watch/link/poll", post(link_poll))
        .route("/plex-watch/link", delete(unlink))
        .route("/plex-watch/prefs", put(put_prefs))
        .route("/plex-watch/sync", post(sync_now))
}

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/plex-history", get(admin_status))
        .route("/plex-history/import", post(admin_import))
        .route("/plex-history/accounts/:id", put(admin_assign))
}

fn gateway(e: PErr) -> ApiError {
    match e {
        PErr::Auth => ApiError::bad_request("Plex didn't accept the sign-in"),
        e => ApiError::bad_gateway(&e.msg()),
    }
}

async fn status(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let row: Option<(Option<String>, bool, bool, Option<DateTime<Utc>>, Option<Value>, Option<String>, bool, DateTime<Utc>)> = sqlx::query_as(
        "SELECT username, send_to_plex, send_earlier, last_sync_at, last_sync, error,
                (sync_started_at IS NOT NULL AND sync_started_at > now() - interval '2 hours'), linked_at
         FROM plex_watch_links WHERE profile_id = $1",
    )
    .bind(a.profile.0)
    .fetch_optional(pool)
    .await?;
    let old: Option<(String, i32, i32, Option<DateTime<Utc>>, Option<Value>)> = sqlx::query_as(
        "SELECT name, plays, in_progress, applied_at, applied FROM plex_db_accounts WHERE profile_id = $1 LIMIT 1",
    )
    .bind(a.profile.0)
    .fetch_optional(pool)
    .await?;
    let old = old.map(|(name, plays, prog, at, applied)| {
        json!({ "name": name, "watched": plays, "inProgress": prog, "appliedAt": at, "applied": applied })
    });
    let waiting: i64 =
        sqlx::query_scalar("SELECT count(*) FROM plex_watch_dates WHERE profile_id = $1")
            .bind(a.profile.0)
            .fetch_one(pool)
            .await?;
    Ok(Json(match row {
        None => json!({ "linked": false, "oldDatabase": old }),
        Some((username, send, earlier, at, last, error, syncing, linked)) => json!({
            "linked": true, "username": username, "sendToPlex": send, "sendEarlier": earlier,
            "syncing": syncing, "lastSyncAt": at, "lastSync": last, "error": error, "linkedAt": linked,
            "oldDatabase": old, "datesWaiting": waiting,
        }),
    }))
}

/// Starts linking. `?short=1` asks for a four-character code to type at plex.tv/link (TVs and
/// consoles); otherwise the answer's `url` opens Plex's own sign-in page.
async fn link_start(
    State(state): State<ApiState>,
    a: Authed,
    axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let px = Px::new(pool).await?;
    let short = q.get("short").is_some_and(|v| v == "1" || v == "true");
    let tv = px.tv();
    let pin = if short {
        tv.create_short_pin().await
    } else {
        tv.create_pin().await
    }
    .map_err(|e| ApiError::bad_gateway(&e.to_string()))?;
    sqlx::query(
        "INSERT INTO plex_watch_pins (profile_id, pin_id, code, expires_at) VALUES ($1, $2, $3, now() + interval '15 minutes')
         ON CONFLICT (profile_id) DO UPDATE SET pin_id = $2, code = $3, expires_at = now() + interval '15 minutes'",
    )
    .bind(a.profile.0)
    .bind(pin.id)
    .bind(&pin.code)
    .execute(pool)
    .await?;
    Ok(Json(json!({
        "url": account::auth_url(&px.ident.client_id, &pin.code),
        "code": pin.code,
        "linkUrl": "https://plex.tv/link",
        "expiresIn": 900,
    })))
}

/// One check of the PIN: `pending`, `linked` or `expired`.
async fn link_poll(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let pin: Option<(i64, String, bool)> = sqlx::query_as(
        "SELECT pin_id, code, expires_at < now() FROM plex_watch_pins WHERE profile_id = $1",
    )
    .bind(a.profile.0)
    .fetch_optional(pool)
    .await?;
    let Some((id, code, expired)) = pin else {
        return Err(ApiError::bad_request("start linking first"));
    };
    let clear = || async {
        sqlx::query("DELETE FROM plex_watch_pins WHERE profile_id = $1")
            .bind(a.profile.0)
            .execute(pool)
            .await
    };
    if expired {
        clear().await?;
        return Ok(Json(json!({ "status": "expired" })));
    }
    let px = Px::new(pool).await?;
    let token = match px
        .tv()
        .poll_pin(&tachyon_plexfriends::Pin { id, code })
        .await
    {
        Ok(Some(t)) => t,
        Ok(None) => return Ok(Json(json!({ "status": "pending" }))),
        Err(account::AccountError::Status(404)) => {
            clear().await?;
            return Ok(Json(json!({ "status": "expired" })));
        }
        Err(e) => return Err(ApiError::bad_gateway(&e.to_string())),
    };
    let (uid, uuid, username) = px.user(&token).await.map_err(gateway)?;
    sqlx::query(
        "INSERT INTO plex_watch_links (profile_id, token, plex_user_id, plex_uuid, username) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (profile_id) DO UPDATE SET token = $2, plex_user_id = $3, plex_uuid = $4, username = $5, error = NULL,
             last_sync_at = NULL, servers_at = NULL,
             history_until = CASE WHEN plex_watch_links.plex_uuid IS DISTINCT FROM $4 THEN NULL ELSE plex_watch_links.history_until END",
    )
    .bind(a.profile.0)
    .bind(&token)
    .bind(uid)
    .bind(&uuid)
    .bind(&username)
    .execute(pool)
    .await?;
    clear().await?;
    match_accounts(pool).await?;
    // the first sync starts now
    let pool2 = pool.clone();
    let profile = a.profile.0;
    if claim_sync(pool, profile).await? {
        tokio::spawn(async move { run_claimed(&pool2, profile).await });
    }
    Ok(Json(json!({ "status": "linked", "username": username })))
}

async fn unlink(State(state): State<ApiState>, a: Authed) -> Result<StatusCode, ApiError> {
    let pool = state.catalog.pool();
    for q in [
        "DELETE FROM plex_watch_pins WHERE profile_id = $1",
        "DELETE FROM plex_watch_dates WHERE profile_id = $1",
        "DELETE FROM plex_watch_known WHERE profile_id = $1",
        "DELETE FROM plex_watch_links WHERE profile_id = $1",
    ] {
        sqlx::query(q).bind(a.profile.0).execute(pool).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Prefs {
    send_to_plex: Option<bool>,
    send_earlier: Option<bool>,
}

async fn put_prefs(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<Prefs>,
) -> Result<Json<Value>, ApiError> {
    let r = sqlx::query(
        "UPDATE plex_watch_links SET send_to_plex = COALESCE($2, send_to_plex), send_earlier = COALESCE($3, send_earlier) WHERE profile_id = $1",
    )
    .bind(a.profile.0)
    .bind(b.send_to_plex)
    .bind(b.send_earlier)
    .execute(state.catalog.pool())
    .await?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found("this profile is not linked to Plex"));
    }
    status(State(state), a).await
}

async fn sync_now(
    State(state): State<ApiState>,
    a: Authed,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let pool = state.catalog.pool().clone();
    let linked: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM plex_watch_links WHERE profile_id = $1)")
            .bind(a.profile.0)
            .fetch_one(&pool)
            .await?;
    if !linked {
        return Err(ApiError::not_found("this profile is not linked to Plex"));
    }
    // a sync asked for by hand also rereads the servers and clears an old sign-in error
    sqlx::query(
        "UPDATE plex_watch_links SET servers_at = NULL, error = NULL WHERE profile_id = $1",
    )
    .bind(a.profile.0)
    .execute(&pool)
    .await?;
    if !claim_sync(&pool, a.profile.0).await? {
        return Err(ApiError::conflict("a sync is already running"));
    }
    let profile = a.profile.0;
    tokio::spawn(async move { run_claimed(&pool, profile).await });
    Ok((StatusCode::ACCEPTED, Json(json!({ "started": true }))))
}

async fn admin_status(
    State(state): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let rows: Vec<(i64, String, i32, i32, Option<i64>, Option<String>, Option<String>, Option<DateTime<Utc>>, Option<Value>, bool)> = sqlx::query_as(
        "SELECT a.account_id, a.name, a.plays, a.in_progress, a.profile_id, p.name, u.name, a.applied_at, a.applied,
                EXISTS (SELECT 1 FROM plex_watch_links l WHERE l.profile_id = a.profile_id)
         FROM plex_db_accounts a LEFT JOIN profiles p ON p.id = a.profile_id LEFT JOIN users u ON u.id = p.user_id
         ORDER BY a.plays DESC, a.account_id",
    )
    .fetch_all(pool)
    .await?;
    let imported: Option<Value> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'plex_history_import'")
            .fetch_optional(pool)
            .await?;
    let links: Vec<(i64, String, String, Option<String>)> = sqlx::query_as(
        "SELECT p.id, p.name, u.name, l.username FROM profiles p JOIN users u ON u.id = p.user_id
         LEFT JOIN plex_watch_links l ON l.profile_id = p.id ORDER BY u.name, p.name",
    )
    .fetch_all(pool)
    .await?;
    Ok(Json(json!({
        "import": imported,
        "accounts": rows.into_iter().map(|(id, name, plays, prog, pid, pname, uname, at, applied, linked)| json!({
            "id": id, "name": name, "watched": plays, "inProgress": prog,
            "profile": pid.map(|p| json!({ "id": p, "name": pname, "user": uname, "linkedToPlex": linked })),
            "appliedAt": at, "applied": applied,
        })).collect::<Vec<_>>(),
        "profiles": links.into_iter().map(|(id, name, user, plex)| json!({ "id": id, "name": name, "user": user, "plexUsername": plex })).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
struct ImportBody {
    path: String,
}

async fn admin_import(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<ImportBody>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let pool = state.catalog.pool().clone();
    let path = std::path::PathBuf::from(b.path.trim());
    if !path.is_absolute() {
        return Err(ApiError::bad_request("give the database's full path"));
    }
    if !path.is_file() {
        return Err(ApiError::bad_request(&format!(
            "Tachyon can't see a file at {} (it has to be inside a folder the server can read)",
            path.display()
        )));
    }
    let running =
        json!({ "path": path.display().to_string(), "running": true, "startedAt": Utc::now() });
    sqlx::query("INSERT INTO settings (key, value) VALUES ('plex_history_import', $1) ON CONFLICT (key) DO UPDATE SET value = $1")
        .bind(&running)
        .execute(&pool)
        .await?;
    tokio::spawn(async move {
        let r = import_database(&pool, &path).await;
        let v = match r {
            Ok(s) => {
                json!({ "path": path.display().to_string(), "running": false, "finishedAt": Utc::now(), "result": s })
            }
            Err(e) => {
                json!({ "path": path.display().to_string(), "running": false, "finishedAt": Utc::now(), "error": e })
            }
        };
        let _ = sqlx::query("UPDATE settings SET value = $1 WHERE key = 'plex_history_import'")
            .bind(v)
            .execute(&pool)
            .await;
        if let Ok(px) = Px::new(&pool).await {
            apply_assigned(&pool, &px).await;
        }
    });
    Ok((StatusCode::ACCEPTED, Json(running)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Assign {
    profile_id: Option<i64>,
}

async fn admin_assign(
    State(state): State<ApiState>,
    a: AdminAuthed,
    Path(id): Path<i64>,
    Json(b): Json<Assign>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let r = sqlx::query("UPDATE plex_db_accounts SET profile_id = $2, applied_at = NULL, applied = NULL WHERE account_id = $1")
        .bind(id)
        .bind(b.profile_id)
        .execute(pool)
        .await;
    match r {
        Ok(r) if r.rows_affected() == 0 => return Err(ApiError::not_found("no such Plex account")),
        Ok(_) => {}
        Err(sqlx::Error::Database(e)) if e.is_foreign_key_violation() => {
            return Err(ApiError::bad_request("no such profile"))
        }
        Err(e) => return Err(e.into()),
    }
    let pool2 = pool.clone();
    tokio::spawn(async move {
        if let Ok(px) = Px::new(&pool2).await {
            apply_assigned(&pool2, &px).await;
        }
    });
    admin_status(State(state), a).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plex_guids_and_ids() {
        assert_eq!(
            plex_guid("plex://episode/5d9c08e3e9d5a1001f3f53d1"),
            Some(("episode", "5d9c08e3e9d5a1001f3f53d1"))
        );
        assert_eq!(plex_guid("com.plexapp.agents.imdb://tt1"), None);
        let ids = legacy_ids("com.plexapp.agents.thetvdb://81189/1/2?lang=en");
        assert_eq!(ids.tvdb, Some(81189));
        let ids = legacy_ids("com.plexapp.agents.imdb://tt0111161?lang=en");
        assert_eq!(ids.imdb.as_deref(), Some("tt0111161"));
        let ids = guid_tags(
            &json!({ "Guid": [{ "id": "imdb://tt1" }, { "id": "tmdb://2" }, { "id": "tvdb://3" }] }),
        );
        assert_eq!(
            (ids.tmdb, ids.imdb.as_deref(), ids.tvdb),
            (Some(2), Some("tt1"), Some(3))
        );
    }

    #[test]
    fn server_items_become_plays() {
        let m = json!({ "type": "episode", "guid": "plex://episode/e1", "grandparentGuid": "plex://show/s1",
            "parentIndex": 2, "index": 5, "viewCount": 1, "lastViewedAt": 1700000000 });
        let p = server_play(&m).unwrap();
        assert!(p.episode && p.watched);
        assert_eq!(
            (p.show_plex.as_deref(), p.season, p.number),
            (Some("s1"), Some(2), Some(5))
        );
        let m = json!({ "type": "movie", "guid": "plex://movie/m1", "viewOffset": 60000, "Guid": [{ "id": "tmdb://550" }] });
        let p = server_play(&m).unwrap();
        assert!(!p.watched && p.position_ms == 60000 && p.ids.tmdb == Some(550));
        assert!(server_play(&json!({ "type": "movie", "guid": "plex://movie/m2" })).is_none());
        let m = json!({ "type": "episode", "guid": "com.plexapp.agents.thetvdb://81189/1/2?lang=en", "parentIndex": 1, "index": 2, "viewCount": 3 });
        let p = server_play(&m).unwrap();
        assert_eq!(p.show_ids.tvdb, Some(81189));
    }

    #[test]
    fn metadata_rows() {
        let r = row_of(
            &json!({ "type": "episode", "grandparentRatingKey": "s1", "parentIndex": 1, "index": 4 }),
        );
        assert_eq!(
            (r.kind.as_str(), r.show.as_deref(), r.season, r.episode),
            ("episode", Some("s1"), Some(1), Some(4))
        );
        let r = row_of(&json!({ "type": "show", "Guid": [{ "id": "tvdb://9" }] }));
        assert_eq!((r.kind.as_str(), r.ids.tvdb), ("show", Some(9)));
    }
}
