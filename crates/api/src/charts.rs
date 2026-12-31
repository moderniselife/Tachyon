//! "Top 10 on Netflix" and friends: what's popular on the streaming services right now, whether
//! or not the library has it. Each entry links to the title when the library has it; otherwise it
//! carries enough (poster, overview, TMDB id) to show it, play its trailer and request it.
//!
//! - Netflix: its own official weekly Top 10 for the server's country (shows and films), from
//!   the data Netflix publishes at netflix.com/tudum/top10.
//! - The other services (Disney+, Prime Video, Apple TV+, Stan, Binge, Paramount+, Hulu, Max ...):
//!   what's most popular on each in the country right now, from TMDB's streaming data. These
//!   services publish no Top 10, so these are labelled "Popular shows/films on".
//! - Custom lists the admin adds: any public MDBList or Trakt list (the kind a friend's
//!   Kometa-made Plex collections come from).
//!
//! Built in the background every 6 hours and kept in memory.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::admin::AdminAuthed;
use crate::{ApiError, ApiState, Authed};

const KEEP: Duration = Duration::from_secs(6 * 3600);
/// How many entries a chart has.
const TOP: usize = 10;

const NETFLIX_TSV: &str = "https://www.netflix.com/tudum/top10/data/all-weeks-countries.tsv";

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/charts", get(charts))
        .route("/charts/trailer/:media/:tmdb", get(trailer))
}

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/charts", get(admin_get).put(admin_put))
        .route("/charts/refresh", post(admin_refresh))
}

// ---- what the admin chose ------------------------------------------------------------------

/// A streaming service: its key, display name, and how TMDB names it.
pub(crate) struct Service {
    pub key: &'static str,
    pub name: &'static str,
    /// Lower-case TMDB provider names that are this service.
    pub tmdb_names: &'static [&'static str],
}

pub(crate) const SERVICES: &[Service] = &[
    Service {
        key: "netflix",
        name: "Netflix",
        tmdb_names: &["netflix"],
    },
    Service {
        key: "disney",
        name: "Disney+",
        tmdb_names: &["disney plus", "disney+"],
    },
    Service {
        key: "prime",
        name: "Prime Video",
        tmdb_names: &["amazon prime video", "prime video"],
    },
    Service {
        key: "apple",
        name: "Apple TV+",
        tmdb_names: &["apple tv plus", "apple tv+", "apple tv"],
    },
    Service {
        key: "stan",
        name: "Stan",
        tmdb_names: &["stan"],
    },
    Service {
        key: "binge",
        name: "Binge",
        tmdb_names: &["binge"],
    },
    Service {
        key: "paramount",
        name: "Paramount+",
        tmdb_names: &["paramount plus", "paramount+", "paramount+ amazon channel"],
    },
    Service {
        key: "hulu",
        name: "Hulu",
        tmdb_names: &["hulu"],
    },
    Service {
        key: "max",
        name: "Max",
        tmdb_names: &["max", "hbo max"],
    },
    Service {
        key: "peacock",
        name: "Peacock",
        tmdb_names: &["peacock", "peacock premium"],
    },
    Service {
        key: "crunchyroll",
        name: "Crunchyroll",
        tmdb_names: &["crunchyroll"],
    },
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CustomList {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Opts {
    pub enabled: bool,
    /// Service keys, in the order shown. Empty: every service available in the country.
    pub services: Vec<String>,
    pub custom: Vec<CustomList>,
    /// Also on Home (under Continue watching).
    pub on_home: bool,
    /// Countries with charts of their own (ISO codes). The server's own country always comes first.
    pub regions: Vec<String>,
    /// Request what the Top 10s have and the library doesn't, approved, as the server's owner.
    pub auto_request: bool,
    /// ... from every country's Top 10s, not just the server's own country.
    pub auto_request_all_countries: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            enabled: true,
            services: vec![],
            custom: vec![],
            on_home: true,
            regions: ["AU", "NZ", "US", "CA", "GB"].map(String::from).to_vec(),
            auto_request: true,
            auto_request_all_countries: false,
        }
    }
}

/// A country's name for chart titles ("Top 10 shows on Netflix in Australia").
pub(crate) fn country_name(code: &str) -> String {
    match code {
        "AU" => "Australia",
        "NZ" => "New Zealand",
        "US" => "the US",
        "GB" => "the UK",
        "CA" => "Canada",
        "IE" => "Ireland",
        "IN" => "India",
        "DE" => "Germany",
        "FR" => "France",
        "JP" => "Japan",
        other => return other.to_string(),
    }
    .to_string()
}

/// The billboard's line for a chart title: "#2 on Netflix in Australia", "Popular on Disney+ in the US".
pub(crate) fn hero_label(c: &Chart, rank: usize) -> String {
    // "Top 10 shows on Netflix in Australia" → "on Netflix in Australia"
    let rest = c
        .name
        .find(" on ")
        .map(|i| &c.name[i + 1..])
        .unwrap_or(&c.name);
    // "#1 film on Netflix …": the services keep shows and films in separate Top 10s, so the
    // number means nothing without saying which; Netflix's own lists are weekly.
    let what = if c.name.contains(" shows ") {
        " show"
    } else if c.name.contains(" films ") {
        " film"
    } else {
        ""
    };
    match c.kind.as_str() {
        "official" => format!("#{rank}{what} {rest} this week"),
        "top10" => format!("#{rank}{what} {rest} today"),
        "popular" => format!("Popular {rest}"),
        _ => format!("#{rank} in {}", c.name),
    }
}

/// Countries the admin can add.
const PICKABLE: &[&str] = &["AU", "NZ", "US", "GB", "CA", "IE", "IN", "DE", "FR", "JP"];

/// The name a country goes by in a picker.
pub(crate) fn country_label(code: &str) -> String {
    match code {
        "US" => "United States".into(),
        "GB" => "United Kingdom".into(),
        c => country_name(c),
    }
}

/// The countries to build, the server's own first.
fn regions_of(o: &Opts, home: &str) -> Vec<String> {
    let mut out = vec![home.to_string()];
    for r in &o.regions {
        let r = r.trim().to_uppercase();
        if r.len() == 2 && !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

async fn opts(pool: &PgPool) -> Opts {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'charts'")
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    v.and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

pub(crate) async fn on_home(pool: &PgPool) -> bool {
    let o = opts(pool).await;
    o.enabled && o.on_home
}

async fn region(pool: &PgPool) -> String {
    let v: Option<Value> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'metadata_country'")
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
    v.and_then(|v| v.as_str().map(str::to_uppercase))
        .filter(|c| c.len() == 2)
        .unwrap_or_else(|| "AU".into())
}

// ---- the charts ------------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ChartItem {
    pub rank: usize,
    /// `movie` or `tv`.
    pub media_type: String,
    pub tmdb_id: i64,
    pub title: String,
    pub year: Option<i32>,
    pub overview: Option<String>,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    /// The Tachyon title, when the library has it.
    pub title_id: Option<String>,
    /// Netflix's season name, for shows ("Wednesday: Season 2").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub season: Option<String>,
    /// Not in the library but requested: `mine` (this account asked) or `others`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requested: Option<String>,
    /// On this profile's list, waiting for it to arrive.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wanted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chart {
    pub id: String,
    pub name: String,
    pub service: Option<String>,
    /// `official` (the service's own Top 10), `top10` (a daily Top 10 from MDBList), `popular`
    /// (TMDB popularity) or `custom`.
    pub kind: String,
    /// The week an official chart covers.
    pub week: Option<String>,
    pub items: Vec<ChartItem>,
    /// Titles like the #1 (TMDB's recommendations for it); only those in the library are sent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub related: Vec<ChartItem>,
    /// More of what's popular on the service (not sent): a profile with an age limit has the
    /// entries that don't fit replaced from here, so its Top 10 is still ten long.
    #[serde(skip)]
    pub spare: Vec<ChartItem>,
}

#[derive(Default)]
struct Built {
    at: Option<Instant>,
    /// The server's own country.
    region: String,
    /// Its charts (the ones on Home).
    charts: Vec<Chart>,
    /// Every country's charts, in the order built (the server's own first).
    by_region: Vec<(String, Vec<Chart>)>,
    errors: Vec<String>,
    built_at: Option<DateTime<Utc>>,
    building: bool,
}

fn built() -> &'static Mutex<Built> {
    static B: OnceLock<Mutex<Built>> = OnceLock::new();
    B.get_or_init(Default::default)
}

/// (title, kind, year) → TMDB match, for Netflix's names.
type Matches = Mutex<HashMap<String, Option<(i64, Value)>>>;

fn matches() -> &'static Matches {
    static M: OnceLock<Matches> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// One row of Netflix's country file.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct NetflixRow {
    pub week: String,
    pub tv: bool,
    pub rank: usize,
    pub title: String,
    pub season: Option<String>,
}

pub(crate) fn parse_netflix_line(line: &str, country: &str) -> Option<NetflixRow> {
    let f: Vec<&str> = line.split('\t').collect();
    if f.len() < 7 || f[1] != country {
        return None;
    }
    Some(NetflixRow {
        week: f[2].to_string(),
        tv: f[3].starts_with("TV"),
        rank: f[4].trim().parse().ok()?,
        title: f[5].trim().to_string(),
        season: Some(f[6].trim())
            .filter(|s| !s.is_empty() && *s != "N/A")
            .map(str::to_string),
    })
}

/// The newest week's rows for each of `countries` from Netflix's file (read only as far as needed:
/// the file runs country by country, newest week first).
async fn netflix_rows(
    http: &reqwest::Client,
    countries: &[String],
) -> Result<HashMap<String, Vec<NetflixRow>>, String> {
    let resp = http
        .get(NETFLIX_TSV)
        .header("User-Agent", "Mozilla/5.0 (Tachyon media server)")
        .timeout(Duration::from_secs(180))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Netflix Top 10: {e}"))?;
    let mut stream = resp.bytes_stream();
    let mut buf = Vec::new();
    let mut out: HashMap<String, Vec<NetflixRow>> = HashMap::new();
    // countries whose newest week is complete
    let mut done: Vec<String> = vec![];
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("Netflix Top 10: {e}"))?;
        buf.extend_from_slice(&chunk);
        while let Some(i) = buf.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = buf.drain(..=i).collect();
            let line = String::from_utf8_lossy(&line);
            let code = line.split('\t').nth(1).unwrap_or("");
            let Some(want) = countries.iter().find(|c| c.as_str() == code) else {
                // past a country's block: it is complete
                for c in out.keys() {
                    if !done.contains(c) {
                        done.push(c.clone());
                    }
                }
                if countries.iter().all(|c| done.contains(c)) {
                    return Ok(out);
                }
                continue;
            };
            if done.contains(want) {
                continue;
            }
            if let Some(r) = parse_netflix_line(line.trim_end(), want) {
                let rows = out.entry(want.clone()).or_default();
                if rows.first().is_some_and(|f| f.week != r.week) {
                    done.push(want.clone());
                } else {
                    rows.push(r);
                }
            }
        }
    }
    Ok(out)
}

fn norm(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Netflix gives names only: find the TMDB entry (the most popular one with that name).
async fn tmdb_match(
    tmdb: &tachyon_metadata::tmdb::TmdbClient,
    title: &str,
    tv: bool,
) -> Option<(i64, Value)> {
    let key = format!("{}:{}", if tv { "tv" } else { "movie" }, norm(title));
    if let Some(m) = matches().lock().unwrap().get(&key) {
        return m.clone();
    }
    let path = if tv { "/search/tv" } else { "/search/movie" };
    let found = match tmdb.get_json(path, &[("query", title)]).await {
        Ok(v) => {
            let results = v
                .get("results")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let want = norm(title);
            let named = |r: &Value| {
                ["title", "name", "original_title", "original_name"]
                    .iter()
                    .filter_map(|k| r.get(*k).and_then(Value::as_str))
                    .any(|n| norm(n) == want)
            };
            let best = results
                .iter()
                .filter(|r| named(r))
                .max_by(|a, b| {
                    let p = |r: &Value| r.get("popularity").and_then(Value::as_f64).unwrap_or(0.0);
                    p(a).total_cmp(&p(b))
                })
                .or_else(|| results.first())
                .cloned();
            best.and_then(|r| Some((r.get("id")?.as_i64()?, r)))
        }
        // not cached: try again next time
        Err(_) => return None,
    };
    matches().lock().unwrap().insert(key, found.clone());
    found
}

fn item_from(
    tmdb: &tachyon_metadata::tmdb::TmdbClient,
    rank: usize,
    tv: bool,
    r: &Value,
) -> Option<ChartItem> {
    let s = |k: &str| {
        r.get(k)
            .and_then(Value::as_str)
            .map(str::to_string)
            .filter(|x| !x.is_empty())
    };
    let date = s("release_date").or_else(|| s("first_air_date"));
    Some(ChartItem {
        rank,
        media_type: if tv { "tv" } else { "movie" }.into(),
        tmdb_id: r.get("id")?.as_i64()?,
        title: s("title").or_else(|| s("name"))?,
        year: date.and_then(|d| d.get(..4)?.parse().ok()),
        overview: s("overview"),
        poster: s("poster_path").map(|p| tmdb.image_url("w342", &p)),
        backdrop: s("backdrop_path").map(|p| tmdb.image_url("w780", &p)),
        title_id: None,
        season: None,
        requested: None,
        wanted: false,
    })
}

/// A chart's entries as the people see them: each title once (the first, best-placed one wins:
/// Netflix lists a show once per season, TMDB lists some anime twice), at most `limit` of them,
/// numbered 1, 2, 3... in the order given. A title that couldn't be found or shown has been
/// dropped before this, and Netflix's own number for it with it: we number the places that are
/// shown, in Netflix's order, so a chart never reads "5, 7, 9". (The other choice, keeping
/// Netflix's own numbers, leaves holes whenever a title can't be shown.)
pub(crate) fn ranked_unique(
    items: impl IntoIterator<Item = ChartItem>,
    limit: usize,
) -> Vec<ChartItem> {
    let mut ids = std::collections::HashSet::new();
    let mut names = std::collections::HashSet::new();
    let mut out: Vec<ChartItem> = vec![];
    for mut it in items {
        if out.len() >= limit {
            break;
        }
        let tv = it.media_type == "tv";
        let name = (tv, norm(&it.title));
        if ids.contains(&(tv, it.tmdb_id)) || names.contains(&name) {
            continue;
        }
        ids.insert((tv, it.tmdb_id));
        names.insert(name);
        it.rank = out.len() + 1;
        out.push(it);
    }
    out
}

/// TMDB provider ids of each service in `region`.
async fn providers(
    tmdb: &tachyon_metadata::tmdb::TmdbClient,
    region: &str,
) -> HashMap<&'static str, Vec<i64>> {
    let mut out: HashMap<&'static str, Vec<i64>> = HashMap::new();
    for kind in ["movie", "tv"] {
        let Ok(v) = tmdb
            .get_json(
                &format!("/watch/providers/{kind}"),
                &[("watch_region", region)],
            )
            .await
        else {
            continue;
        };
        for p in v
            .get("results")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let (Some(id), Some(name)) = (
                p.get("provider_id").and_then(Value::as_i64),
                p.get("provider_name").and_then(Value::as_str),
            ) else {
                continue;
            };
            let name = name.to_lowercase();
            if let Some(s) = SERVICES
                .iter()
                .find(|s| s.tmdb_names.contains(&name.as_str()))
            {
                let ids = out.entry(s.key).or_default();
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
    }
    out
}

/// How much a release date counts towards "popular now": new things fully, old ones less.
pub(crate) fn freshness(date: &str, now: DateTime<Utc>) -> f64 {
    let Some(d) = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok() else {
        return 0.5;
    };
    match (now.date_naive() - d).num_days() {
        ..=365 => 1.0,
        366..=1095 => 0.6,
        1096..=3650 => 0.2,
        // decades-old procedurals top TMDB's popularity on every service from reruns alone
        _ => 0.04,
    }
}

/// Most popular on a service in the country: its top 10 shows and its top 10 films, each
/// ranked on its own (like Netflix's two charts).
async fn popular(
    tmdb: &tachyon_metadata::tmdb::TmdbClient,
    region: &str,
    ids: &[i64],
    limit: usize,
) -> (Vec<ChartItem>, Vec<ChartItem>) {
    let ids: String = ids.iter().map(i64::to_string).collect::<Vec<_>>().join("|");
    let mut out = (vec![], vec![]);
    for (kind, tv) in [("tv", true), ("movie", false)] {
        let mut all: Vec<(f64, ChartItem)> = vec![];
        for page in ["1", "2"] {
            let q = [
                ("watch_region", region),
                ("with_watch_providers", ids.as_str()),
                ("with_watch_monetization_types", "flatrate"),
                ("sort_by", "popularity.desc"),
                ("include_adult", "false"),
                ("page", page),
            ];
            let Ok(v) = tmdb.get_json(&format!("/discover/{kind}"), &q).await else {
                continue;
            };
            for r in v
                .get("results")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let pop = r.get("popularity").and_then(Value::as_f64).unwrap_or(0.0);
                if let Some(it) = item_from(tmdb, 0, tv, r) {
                    // what people watch there now is mostly new: a 20-year-old procedural with
                    // endless reruns counts for less
                    let date = r
                        .get("release_date")
                        .or_else(|| r.get("first_air_date"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    all.push((pop * freshness(date, Utc::now()), it));
                }
            }
        }
        all.sort_by(|a, b| b.0.total_cmp(&a.0));
        let ranked = ranked_unique(all.into_iter().map(|(_, it)| it), limit);
        if tv {
            out.0 = ranked;
        } else {
            out.1 = ranked;
        }
    }
    out
}

/// Daily Top 10s on MDBList, by country and service: (region, service, shows list, films list).
/// Only lists that really are a ranked Top 10 (about ten titles, refreshed daily) belong here;
/// "Popular on" and whole-catalogue lists don't. Where a country has none, the chart falls back
/// to TMDB popularity.
const TOP10_FEEDS: &[(&str, &str, &str, &str)] = &[
    (
        "US",
        "prime",
        "snoak/top-10-amazon-prime-shows-in-the-us",
        "snoak/top-10-amazon-prime-movies-in-the-us",
    ),
    (
        "US",
        "apple",
        "snoak/top-10-apple-tv-shows-in-the-us",
        "snoak/top-10-apple-tv-movies-in-the-us",
    ),
    (
        "US",
        "disney",
        "snoak/top-10-disney-shows-in-the-us",
        "snoak/top-10-disney-movies-in-the-us",
    ),
    (
        "US",
        "paramount",
        "snoak/top-10-paramount-shows-in-the-us",
        "snoak/top-10-paramount-movies-in-the-us",
    ),
    (
        "US",
        "max",
        "snoak/top-10-hbo-max-shows-in-the-us",
        "snoak/top-10-hbo-max-movies-in-the-us",
    ),
    (
        "CA",
        "prime",
        "snoak/top-10-amazon-prime-shows-in-canada",
        "snoak/top-10-amazon-prime-movies-in-canada",
    ),
    (
        "CA",
        "apple",
        "snoak/top-10-apple-tv-shows-in-canada",
        "snoak/top-10-apple-tv-movies-in-canada",
    ),
    (
        "CA",
        "disney",
        "snoak/top-10-disney-shows-in-canada",
        "snoak/top-10-disney-movies-in-canada",
    ),
    (
        "CA",
        "paramount",
        "snoak/top-10-paramount-shows-in-canada",
        "snoak/top-10-paramount-movies-in-canada",
    ),
];

/// The MDBList Top 10 feeds for a service in a country, if there are any.
pub(crate) fn top10_feed(region: &str, service: &str) -> Option<(&'static str, &'static str)> {
    TOP10_FEEDS
        .iter()
        .find(|(r, s, _, _)| *r == region && *s == service)
        .map(|(_, _, shows, films)| (*shows, *films))
}

/// A Top 10 list from MDBList, as chart items in its order (at most ten).
async fn top10(
    http: &reqwest::Client,
    tmdb: &tachyon_metadata::tmdb::TmdbClient,
    slug: &str,
    tv: bool,
) -> Result<Vec<ChartItem>, String> {
    let entries = custom_list(http, None, &format!("https://mdblist.com/lists/{slug}")).await?;
    let mut items = vec![];
    // a title TMDB can't give is skipped and the next one of the same list takes its place; if
    // the list then has fewer than ten, the chart is shorter (numbered 1..N): a Top 10 is never
    // padded from another list such as TMDB popularity, that would invent a ranking
    for (wanted_tv, id) in entries.into_iter().filter(|(t, _)| *t == tv) {
        if items.len() >= TOP {
            break;
        }
        let path = format!("/{}/{id}", if wanted_tv { "tv" } else { "movie" });
        if let Ok(v) = tmdb.get_json(&path, &[]).await {
            if let Some(it) = item_from(tmdb, 0, wanted_tv, &v) {
                items.push(it);
            }
        }
    }
    Ok(ranked_unique(items, TOP))
}

/// A public MDBList or Trakt list as (media, tmdb id) pairs, in its order.
async fn custom_list(
    http: &reqwest::Client,
    trakt_client: Option<&str>,
    url: &str,
) -> Result<Vec<(bool, i64)>, String> {
    let url = url.trim().trim_end_matches('/');
    if url.contains("mdblist.com/lists/") {
        let body = http
            .get(format!("{url}/json"))
            .header("User-Agent", "Tachyon media server")
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| format!("{url}: {e}"))?
            .bytes()
            .await
            .map_err(|e| e.to_string())?;
        let v: Value =
            serde_json::from_slice(&body).map_err(|_| format!("{url}: not an MDBList list"))?;
        let items = v
            .as_array()
            .ok_or_else(|| format!("{url}: not an MDBList list"))?;
        return Ok(items
            .iter()
            .filter_map(|i| {
                let tv = matches!(
                    i.get("mediatype").and_then(Value::as_str),
                    Some("show" | "tv")
                );
                Some((tv, i.get("id").and_then(Value::as_i64)?))
            })
            .collect());
    }
    if let Some(rest) = url.split("trakt.tv/users/").nth(1) {
        let parts: Vec<&str> = rest.split('/').collect();
        let (Some(user), Some(slug)) = (parts.first(), parts.get(2)) else {
            return Err(format!(
                "{url}: use a list address like trakt.tv/users/NAME/lists/LIST"
            ));
        };
        let key = trakt_client.ok_or("Trakt lists need Trakt set up in Admin › Trakt")?;
        let body = http
            .get(format!(
                "https://api.trakt.tv/users/{user}/lists/{slug}/items"
            ))
            .header("trakt-api-version", "2")
            .header("trakt-api-key", key)
            .header("Content-Type", "application/json")
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| format!("{url}: {e}"))?
            .bytes()
            .await
            .map_err(|e| e.to_string())?;
        let v: Value =
            serde_json::from_slice(&body).map_err(|_| format!("{url}: not a Trakt list"))?;
        return Ok(v
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| {
                let (tv, obj) = match i.get("type").and_then(Value::as_str) {
                    Some("show") => (true, i.get("show")?),
                    Some("movie") => (false, i.get("movie")?),
                    _ => return None,
                };
                Some((tv, obj.get("ids")?.get("tmdb")?.as_i64()?))
            })
            .collect());
    }
    Err(format!(
        "{url}: only MDBList and Trakt list addresses can be used"
    ))
}

async fn trakt_client_id(pool: &PgPool) -> Option<String> {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'trakt'")
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    v.and_then(|v| {
        v.get("clientId")
            .or_else(|| v.get("client_id"))
            .and_then(Value::as_str)
            .map(str::to_string)
    })
    .filter(|s| !s.is_empty())
}

/// Builds every chart for every country (in the background; the last good ones stay until then).
pub(crate) async fn rebuild(state: &ApiState) {
    {
        let mut b = built().lock().unwrap();
        if b.building {
            return;
        }
        b.building = true;
    }
    let pool = state.catalog.pool();
    let o = opts(pool).await;
    let home = region(pool).await;
    let regions = regions_of(&o, &home);
    let mut by_region: Vec<(String, Vec<Chart>)> = vec![];
    let mut errors = vec![];
    let http = reqwest::Client::new();
    match state.enricher.as_deref().map(|e| e.tmdb()) {
        None => errors.push("TMDB isn't set up: the charts need it.".to_string()),
        Some(tmdb) => {
            let netflix = match netflix_rows(&http, &regions).await {
                Ok(n) => n,
                Err(e) => {
                    errors.push(e);
                    HashMap::new()
                }
            };
            let trakt = trakt_client_id(pool).await;
            for region in &regions {
                let place = country_name(region);
                let mut charts = vec![];
                let available = providers(tmdb, region).await;
                let wanted: Vec<&Service> = if o.services.is_empty() {
                    SERVICES
                        .iter()
                        .filter(|s| available.contains_key(s.key))
                        .collect()
                } else {
                    o.services
                        .iter()
                        .filter_map(|k| SERVICES.iter().find(|s| s.key == k))
                        .collect()
                };
                for s in wanted {
                    if s.key == "netflix" {
                        match netflix.get(region) {
                            Some(rows) if !rows.is_empty() => {
                                let week = rows[0].week.clone();
                                for (tv, label) in [(true, "shows"), (false, "films")] {
                                    let mut mine: Vec<&NetflixRow> = rows.iter().filter(|r| r.tv == tv).collect();
                                    mine.sort_by_key(|r| r.rank);
                                    let mut found = vec![];
                                    for r in mine {
                                        // Netflix files stand-up specials and the like under
                                        // "TV" while TMDB has them as films (and the other way
                                        // round): look under the other kind too
                                        let mut hit = None;
                                        for kind in [tv, !tv] {
                                            if let Some((_, h)) = tmdb_match(tmdb, &r.title, kind).await {
                                                if let Some(mut it) = item_from(tmdb, r.rank, kind, &h) {
                                                    it.season = r.season.clone().filter(|s| s != &r.title);
                                                    hit = Some(it);
                                                    break;
                                                }
                                            }
                                        }
                                        found.extend(hit);
                                    }
                                    let items = ranked_unique(found, TOP);
                                    charts.push(Chart {
                                        id: format!("netflix-{label}"),
                                        name: format!("Top 10 {label} on Netflix in {place}"),
                                        service: Some("netflix".into()),
                                        kind: "official".into(),
                                        week: Some(week.clone()),
                                        items,
                                        related: vec![],
                                        spare: vec![],
                                    });
                                }
                                continue;
                            }
                            _ => errors.push(format!("Netflix publishes no Top 10 for {region}: showing what's popular there instead.")),
                        }
                    }
                    let Some(ids) = available.get(s.key) else {
                        if !o.services.is_empty() {
                            errors.push(format!(
                                "{} isn't available in {region} (by TMDB's streaming data).",
                                s.name
                            ));
                        }
                        continue;
                    };
                    // a real Top 10 where MDBList has one; TMDB popularity otherwise (and for
                    // whichever half the feed couldn't give)
                    let mut real: (Vec<ChartItem>, Vec<ChartItem>) = (vec![], vec![]);
                    if let Some((shows_slug, films_slug)) = top10_feed(region, s.key) {
                        for (tv, slug) in [(true, shows_slug), (false, films_slug)] {
                            match top10(&http, tmdb, slug, tv).await {
                                Ok(items) if items.len() >= 5 => {
                                    if tv {
                                        real.0 = items
                                    } else {
                                        real.1 = items
                                    }
                                }
                                Ok(_) => errors.push(format!("MDBList's {slug} is nearly empty: showing what's popular instead.")),
                                Err(e) => errors.push(format!("MDBList: {e}")),
                            }
                        }
                    }
                    let fallback = if real.0.is_empty() || real.1.is_empty() {
                        popular(tmdb, region, ids, 10).await
                    } else {
                        (vec![], vec![])
                    };
                    let halves = [
                        (
                            "shows",
                            !real.0.is_empty(),
                            if real.0.is_empty() {
                                fallback.0
                            } else {
                                real.0
                            },
                        ),
                        (
                            "films",
                            !real.1.is_empty(),
                            if real.1.is_empty() {
                                fallback.1
                            } else {
                                real.1
                            },
                        ),
                    ];
                    for (label, is_top10, items) in halves {
                        if is_top10 && !items.is_empty() {
                            charts.push(Chart {
                                id: format!("{}-{label}", s.key),
                                name: format!("Top 10 {label} on {} in {place}", s.name),
                                service: Some(s.key.into()),
                                kind: "top10".into(),
                                week: None,
                                items,
                                related: vec![],
                                spare: vec![],
                            });
                            continue;
                        }
                        if !items.is_empty() {
                            charts.push(Chart {
                                id: format!("{}-{label}", s.key),
                                name: format!("Popular {label} on {} in {place}", s.name),
                                service: Some(s.key.into()),
                                kind: "popular".into(),
                                week: None,
                                items,
                                related: vec![],
                                spare: vec![],
                            });
                        }
                    }
                }
                // your own lists are the same everywhere: built once, shown with the server's country
                if region == &home {
                    for (n, c) in o.custom.iter().enumerate() {
                        match custom_list(&http, trakt.as_deref(), &c.url).await {
                            Ok(entries) => {
                                let mut items = vec![];
                                for (tv, id) in entries.into_iter().take(30) {
                                    let path = format!("/{}/{id}", if tv { "tv" } else { "movie" });
                                    if let Ok(v) = tmdb.get_json(&path, &[]).await {
                                        if let Some(it) = item_from(tmdb, 0, tv, &v) {
                                            items.push(it);
                                        }
                                    }
                                }
                                let items = ranked_unique(items, 30);
                                charts.push(Chart {
                                    id: format!("custom-{n}"),
                                    name: c.name.clone(),
                                    service: None,
                                    kind: "custom".into(),
                                    week: None,
                                    items,
                                    related: vec![],
                                    spare: vec![],
                                });
                            }
                            Err(e) => errors.push(e),
                        }
                    }
                }
                let mut pools: HashMap<String, (Vec<ChartItem>, Vec<ChartItem>)> = HashMap::new();
                for c in &mut charts {
                    c.related = related(tmdb, c.items.first()).await;
                    let Some(key) = c.service.clone().filter(|_| c.kind != "custom") else {
                        continue;
                    };
                    let Some(ids) = available.get(key.as_str()) else {
                        continue;
                    };
                    if !pools.contains_key(&key) {
                        pools.insert(key.clone(), popular(tmdb, region, ids, 40).await);
                    }
                    let pool = &pools[&key];
                    let from = if c.id.ends_with("-shows") {
                        &pool.0
                    } else {
                        &pool.1
                    };
                    c.spare = from
                        .iter()
                        .filter(|i| !c.items.iter().any(|x| x.tmdb_id == i.tmdb_id))
                        .cloned()
                        .collect();
                }
                by_region.push((region.clone(), charts));
            }
        }
    }
    tracing::info!(
        regions = ?by_region.iter().map(|(r, c)| format!("{r}: {}", c.iter().map(|c| format!("{} ({}: {})", c.name, c.items.len(), c.items.iter().take(2).map(|i| i.title.as_str()).collect::<Vec<_>>().join(", "))).collect::<Vec<_>>().join("; "))).collect::<Vec<_>>(),
        errors = ?errors,
        "charts built"
    );
    if o.auto_request {
        request_missing(state, &by_region, &home, o.auto_request_all_countries).await;
    }
    let saved = {
        let mut b = built().lock().unwrap();
        b.building = false;
        b.at = Some(Instant::now());
        b.region = home.clone();
        b.errors = errors;
        b.built_at = Some(Utc::now());
        let any = by_region.iter().any(|(_, c)| !c.is_empty());
        if any || b.by_region.is_empty() {
            b.charts = by_region
                .iter()
                .find(|(r, _)| r == &home)
                .map(|(_, c)| c.clone())
                .unwrap_or_default();
            b.by_region = by_region;
        }
        any.then(|| Saved::of(&b))
    };
    if let Some(saved) = saved {
        saved.store(pool).await;
    }
}

/// The last charts built, kept in `settings` so a restart (every update) shows them at once
/// instead of an empty New & Hot while the next build runs (a few minutes).
#[derive(Serialize, Deserialize)]
struct Saved {
    region: String,
    by_region: Vec<(String, Vec<Chart>)>,
    /// Each chart's spare entries, in the same order (`Chart` doesn't serialise them).
    spares: Vec<Vec<Vec<ChartItem>>>,
    built_at: Option<DateTime<Utc>>,
}

impl Saved {
    fn of(b: &Built) -> Saved {
        Saved {
            region: b.region.clone(),
            by_region: b.by_region.clone(),
            spares: b
                .by_region
                .iter()
                .map(|(_, cs)| cs.iter().map(|c| c.spare.clone()).collect())
                .collect(),
            built_at: b.built_at,
        }
    }

    async fn store(&self, pool: &PgPool) {
        let Ok(v) = serde_json::to_value(self) else {
            return;
        };
        if let Err(e) = sqlx::query("INSERT INTO settings (key, value, updated_at) VALUES ('charts_saved', $1, now()) ON CONFLICT (key) DO UPDATE SET value = $1, updated_at = now()")
            .bind(v)
            .execute(pool)
            .await
        {
            tracing::warn!("saving the charts failed: {e}");
        }
    }

    async fn load(pool: &PgPool) -> Option<Saved> {
        let v: Value = sqlx::query_scalar("SELECT value FROM settings WHERE key = 'charts_saved'")
            .fetch_optional(pool)
            .await
            .ok()
            .flatten()?;
        serde_json::from_value(v).ok()
    }

    /// Fills an empty `Built` (after a restart) with these charts. `at` stays unset, so the next
    /// build still runs; what's shown meanwhile is the last one.
    fn restore(self, b: &mut Built) {
        if !b.by_region.is_empty() {
            return;
        }
        let mut by_region = self.by_region;
        for ((_, charts), spares) in by_region.iter_mut().zip(self.spares) {
            for (c, spare) in charts.iter_mut().zip(spares) {
                c.spare = spare;
            }
        }
        b.charts = by_region
            .iter()
            .find(|(r, _)| r == &self.region)
            .map(|(_, c)| c.clone())
            .unwrap_or_default();
        b.region = self.region;
        b.built_at = self.built_at;
        b.by_region = by_region;
    }
}

/// At most this many Top 10 titles are requested by one build (the rest wait for the next).
const AUTO_REQUESTS_PER_BUILD: usize = 30;

/// The Top 10 entries worth requesting: from the services' own Top 10s (not "Popular" lists or
/// custom ones), in the server's country or every country, each title once, best rank first.
fn top10_entries<'a>(
    by_region: &'a [(String, Vec<Chart>)],
    home: &str,
    all_countries: bool,
) -> Vec<&'a ChartItem> {
    let mut out: Vec<&ChartItem> = by_region
        .iter()
        .filter(|(r, _)| all_countries || r == home)
        .flat_map(|(_, charts)| charts)
        .filter(|c| matches!(c.kind.as_str(), "official" | "top10"))
        .flat_map(|c| &c.items)
        .collect();
    out.sort_by_key(|i| i.rank);
    let mut seen = std::collections::HashSet::new();
    out.retain(|i| seen.insert((i.media_type == "tv", i.tmdb_id)));
    out
}

/// The season of a show to request: its latest numbered one that has started airing.
fn latest_season(d: &tachyon_metadata::tmdb::Details, today: &str) -> Option<i32> {
    d.seasons
        .iter()
        .filter(|s| s.season_number > 0)
        .filter(|s| s.air_date.as_deref().is_some_and(|a| a <= today))
        .map(|s| s.season_number)
        .max()
}

/// Requests what the Top 10s have and the library doesn't (Admin › Charts, on by default), so the
/// library keeps up with what everyone is watching: approved straight away, in the server
/// owner's name, a show's latest season only. A title anyone already asked for (even one an
/// admin turned down) is left alone. Only with Tachyon's own requests (not Seerr).
async fn request_missing(
    state: &ApiState,
    by_region: &[(String, Vec<Chart>)],
    home: &str,
    all_countries: bool,
) {
    let pool = state.catalog.pool();
    if !crate::requests::native_mode(pool).await.unwrap_or(false) {
        return;
    }
    let Some(tmdb) = state.enricher.as_deref().map(|e| e.tmdb()) else {
        return;
    };
    let Ok(Some(owner)) = sqlx::query_scalar::<_, i64>(
        "SELECT id FROM users WHERE permissions->>'admin' = 'true' ORDER BY id LIMIT 1",
    )
    .fetch_optional(pool)
    .await
    else {
        return;
    };
    let entries = top10_entries(by_region, home, all_countries);
    let movies: Vec<i64> = entries
        .iter()
        .filter(|i| i.media_type != "tv")
        .map(|i| i.tmdb_id)
        .collect();
    let shows: Vec<i64> = entries
        .iter()
        .filter(|i| i.media_type == "tv")
        .map(|i| i.tmdb_id)
        .collect();
    let known: Vec<(bool, i64)> = sqlx::query_as(
        "SELECT kind = 'show', tmdb_id FROM titles
          WHERE (kind = 'movie' AND tmdb_id = ANY($1)) OR (kind = 'show' AND tmdb_id = ANY($2))
         UNION
         SELECT media_type = 'tv', tmdb_id FROM media_requests
          WHERE (media_type = 'movie' AND tmdb_id = ANY($1)) OR (media_type = 'tv' AND tmdb_id = ANY($2))",
    )
    .bind(&movies)
    .bind(&shows)
    .fetch_all(pool)
    .await
    .unwrap_or_default();
    let known: std::collections::HashSet<(bool, i64)> = known.into_iter().collect();
    let today = Utc::now().format("%Y-%m-%d").to_string();
    let mut asked = vec![];
    for it in entries
        .into_iter()
        .filter(|i| !known.contains(&(i.media_type == "tv", i.tmdb_id)))
        .take(AUTO_REQUESTS_PER_BUILD)
    {
        let tv = it.media_type == "tv";
        let seasons = if tv {
            let Ok(d) = tmdb.tv(it.tmdb_id).await else {
                continue;
            };
            match latest_season(&d, &today) {
                Some(n) => Some(json!([n])),
                None => continue,
            }
        } else {
            None
        };
        let done = sqlx::query(
            "INSERT INTO media_requests (user_id, profile_id, media_type, tmdb_id, title, year, poster_path, seasons, backend, status)
             VALUES ($1, NULL, $2, $3, $4, $5, $6, $7, 'native', 'approved')
             ON CONFLICT DO NOTHING",
        )
        .bind(owner)
        .bind(if tv { "tv" } else { "movie" })
        .bind(it.tmdb_id)
        .bind(&it.title)
        .bind(it.year)
        // stored as TMDB's path ("/abc.jpg"), like requests made in the apps
        .bind(
            it.poster
                .as_deref()
                .filter(|p| p.contains("/t/p/"))
                .and_then(|p| p.rsplit('/').next())
                .map(|f| format!("/{f}")),
        )
        .bind(seasons)
        .execute(pool)
        .await;
        if matches!(done, Ok(r) if r.rows_affected() > 0) {
            asked.push(it.title.clone());
        }
    }
    if !asked.is_empty() {
        tracing::info!(count = asked.len(), titles = ?asked, "requested Top 10 titles the library doesn't have");
    }
}

/// TMDB's recommendations for a chart's #1: the library's matches become "like it, and here".
async fn related(
    tmdb: &tachyon_metadata::tmdb::TmdbClient,
    top: Option<&ChartItem>,
) -> Vec<ChartItem> {
    let Some(top) = top else { return vec![] };
    let tv = top.media_type == "tv";
    let Ok(v) = tmdb
        .get_json(
            &format!("/{}/{}/recommendations", top.media_type, top.tmdb_id),
            &[],
        )
        .await
    else {
        return vec![];
    };
    v.get("results")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(40)
        .filter_map(|r| item_from(tmdb, 0, tv, r))
        .collect()
}

/// Builds the charts at start and every 6 hours.
pub fn spawn_worker(state: ApiState) {
    tokio::spawn(async move {
        if let Some(saved) = Saved::load(state.catalog.pool()).await {
            saved.restore(&mut built().lock().unwrap());
        }
        tokio::time::sleep(Duration::from_secs(30)).await;
        loop {
            if opts(state.catalog.pool()).await.enabled {
                rebuild(&state).await;
            }
            tokio::time::sleep(KEEP).await;
        }
    });
}

/// The charts with each entry linked to the library where it has it.
async fn with_library(
    state: &ApiState,
    a: &Authed,
    charts: Vec<Chart>,
) -> Result<Vec<Chart>, ApiError> {
    let pool = state.catalog.pool();
    let mut movies: Vec<i64> = vec![];
    let mut shows: Vec<i64> = vec![];
    for c in &charts {
        for i in c.items.iter().chain(&c.related).chain(&c.spare) {
            if i.media_type == "tv" {
                shows.push(i.tmdb_id)
            } else {
                movies.push(i.tmdb_id)
            }
        }
    }
    let rows: Vec<(i64, String, i64)> = sqlx::query_as(
        "SELECT DISTINCT ON (tmdb_id, kind) tmdb_id, kind, id FROM titles
          WHERE (kind = 'movie' AND tmdb_id = ANY($1)) OR (kind = 'show' AND tmdb_id = ANY($2))
          ORDER BY tmdb_id, kind, id",
    )
    .bind(&movies)
    .bind(&shows)
    .fetch_all(pool)
    .await?;
    // Only what this caller can open: a title hidden by language, parental limits or the
    // libraries their account may see is "not here" for them (Request / Trailer), not a Play
    // button that leads to "no such title".
    let ids: Vec<i64> = rows.iter().map(|(_, _, id)| *id).collect();
    let seen: std::collections::HashSet<i64> =
        state.qa(a).await?.visible(ids).await?.into_iter().collect();
    let have: HashMap<(bool, i64), i64> = rows
        .into_iter()
        .filter(|(_, _, id)| seen.contains(id))
        .map(|(t, k, id)| ((k == "show", t), id))
        .collect();
    // open requests for what isn't here, and whether this account made one
    let asked: Vec<(String, i64, bool)> = sqlx::query_as(
        "SELECT media_type, tmdb_id, bool_or(user_id = $3 AND profile_id IS NOT NULL AND ($4::bigint IS NULL OR profile_id = $4)) FROM media_requests
          WHERE status <> 'declined' AND ((media_type = 'movie' AND tmdb_id = ANY($1)) OR (media_type = 'tv' AND tmdb_id = ANY($2)))
          GROUP BY media_type, tmdb_id",
    )
    .bind(&movies)
    .bind(&shows)
    .bind(a.user)
    .bind(crate::reqperm::profile_scope(pool, a).await?)
    .fetch_all(pool)
    .await?;
    let asked: HashMap<(bool, i64), bool> = asked
        .into_iter()
        .map(|(m, t, mine)| ((m == "tv", t), mine))
        .collect();
    let wanted = crate::wanted::wanted_of(pool, a.profile.0).await?;
    Ok(charts
        .into_iter()
        .map(|mut c| {
            for i in c
                .items
                .iter_mut()
                .chain(c.related.iter_mut())
                .chain(c.spare.iter_mut())
            {
                let key = (i.media_type == "tv", i.tmdb_id);
                i.title_id = have.get(&key).map(i64::to_string);
                if i.title_id.is_none() {
                    i.requested = asked
                        .get(&key)
                        .map(|mine| if *mine { "mine" } else { "others" }.to_string());
                    i.wanted = wanted.contains(&key);
                }
            }
            // "like it, and already here": only what the library has
            c.related.retain(|i| i.title_id.is_some());
            c.related.truncate(12);
            c
        })
        .collect())
}

/// The age limit of the caller's profile and account, if they have one.
async fn limit_age(state: &ApiState, a: &Authed) -> Result<Option<i32>, ApiError> {
    let pool = state.catalog.pool();
    let perms = crate::admin_queries::permissions_of(pool, a.user)
        .await?
        .unwrap_or_default();
    crate::parental::limit_for(pool, &perms, a.profile.0).await
}

// ---- charts for profiles with an age limit ----------------------------------------------------

/// TMDB's age ratings of a title by country, kept a week: a limited profile's Top 10 only has
/// what fits its limit, and not-in-library entries need TMDB's rating to tell.
type Certs = std::collections::BTreeMap<String, String>;
type CertEntry = ((bool, i64), Instant, Certs);
static CERTS: Mutex<Vec<CertEntry>> = Mutex::new(Vec::new());
const CERTS_KEEP: Duration = Duration::from_secs(7 * 24 * 3600);
const CERTS_MAX: usize = 4000;

/// `country -> rating` from TMDB's `release_dates` (films) or `content_ratings` (shows) answer.
fn certs_from(v: &Value, tv: bool) -> Certs {
    let mut out = Certs::new();
    for r in v
        .get("results")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(cc) = r.get("iso_3166_1").and_then(Value::as_str) else {
            continue;
        };
        let rating = if tv {
            r.get("rating").and_then(Value::as_str)
        } else {
            r.get("release_dates")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|d| d.get("certification").and_then(Value::as_str))
                .find(|c| !c.is_empty())
        };
        if let Some(c) = rating.filter(|c| !c.trim().is_empty()) {
            out.entry(cc.to_ascii_uppercase())
                .or_insert_with(|| c.trim().to_string());
        }
    }
    out
}

/// The age an entry is meant for: the strictest rating any of `order`'s countries gives it
/// (the caller's, the server's, then the US), or None when none of them rates it.
fn age_in(certs: &Certs, order: &[String]) -> Option<i32> {
    order
        .iter()
        .filter_map(|c| certs.get(c))
        .filter_map(|r| crate::parental::rating_age(r))
        .max()
}

async fn certs_of(tmdb: &tachyon_metadata::TmdbClient, tv: bool, id: i64) -> Option<Certs> {
    if let Some((_, at, c)) = CERTS.lock().unwrap().iter().find(|(k, ..)| *k == (tv, id)) {
        if at.elapsed() < CERTS_KEEP {
            return Some(c.clone());
        }
    }
    let path = if tv {
        format!("/tv/{id}/content_ratings")
    } else {
        format!("/movie/{id}/release_dates")
    };
    let v = tmdb.get_json(&path, &[]).await.ok()?;
    let c = certs_from(&v, tv);
    let mut cache = CERTS.lock().unwrap();
    cache.retain(|(k, at, _)| *k != (tv, id) && at.elapsed() < CERTS_KEEP);
    if cache.len() >= CERTS_MAX {
        cache.remove(0);
    }
    cache.push(((tv, id), Instant::now(), c.clone()));
    Some(c)
}

/// The charts cut down to what a profile limited to `max_age` may see, still ten long where the
/// service has enough: entries the library has and the caller may open (`title_id`), and the
/// others only when TMDB rates them within the limit in the caller's country, the server's and
/// the US (no rating, or one over the limit anywhere: left out). What's missing is filled from
/// the service's next most popular. Ranks count from 1 and empty charts go.
async fn for_age_limit(
    state: &ApiState,
    charts: Vec<Chart>,
    max_age: i32,
    region: Option<&str>,
) -> Vec<Chart> {
    let Some(tmdb) = state.enricher.as_deref().map(|e| e.tmdb()) else {
        return vec![];
    };
    let home = self::region(state.catalog.pool()).await;
    let mut order: Vec<String> = vec![];
    for c in region.into_iter().chain([home.as_str(), "US"]) {
        let c = c.trim().to_uppercase();
        if !c.is_empty() && !order.contains(&c) {
            order.push(c);
        }
    }
    let fits = |ages: &HashMap<(bool, i64), Option<i32>>, i: &ChartItem| {
        i.title_id.is_some()
            || ages
                .get(&(i.media_type == "tv", i.tmdb_id))
                .copied()
                .flatten()
                .is_some_and(|a| a <= max_age)
    };
    let mut ages: HashMap<(bool, i64), Option<i32>> = HashMap::new();
    let mut out = vec![];
    for mut c in charts {
        let mut kept: Vec<ChartItem> = vec![];
        let mut rest = std::mem::take(&mut c.spare).into_iter();
        let mut todo: Vec<ChartItem> = std::mem::take(&mut c.items);
        // the chart's own entries first, then the spare ones in batches until ten fit
        loop {
            let need: Vec<(bool, i64)> = todo
                .iter()
                .filter(|i| i.title_id.is_none())
                .map(|i| (i.media_type == "tv", i.tmdb_id))
                .filter(|k| !ages.contains_key(k))
                .collect();
            let found: Vec<((bool, i64), Option<i32>)> = futures::stream::iter(need)
                .map(|(tv, id)| {
                    let order = &order;
                    async move {
                        (
                            (tv, id),
                            certs_of(tmdb, tv, id).await.and_then(|c| age_in(&c, order)),
                        )
                    }
                })
                .buffer_unordered(8)
                .collect()
                .await;
            ages.extend(found);
            kept.extend(todo.into_iter().filter(|i| fits(&ages, i)));
            if kept.len() >= TOP {
                break;
            }
            todo = rest.by_ref().take(16).collect();
            if todo.is_empty() {
                break;
            }
        }
        kept.truncate(TOP);
        for (n, i) in kept.iter_mut().enumerate() {
            i.rank = n + 1;
        }
        c.items = kept;
        if !c.items.is_empty() {
            out.push(c);
        }
    }
    out
}

/// The country the caller is connecting from, when the request came through Cloudflare (its
/// `CF-IPCountry` header). On the LAN there's none, and the server's own country is right.
pub(crate) fn connection_country(headers: &axum::http::HeaderMap) -> Option<String> {
    let c = headers
        .get("cf-ipcountry")?
        .to_str()
        .ok()?
        .trim()
        .to_ascii_uppercase();
    // XX: unknown, T1: Tor
    (c.len() == 2 && c != "XX" && c != "T1" && c.chars().all(|ch| ch.is_ascii_alphabetic()))
        .then_some(c)
}

/// The charts for this caller (empty when off; for a limited profile, only what fits its limit): those of the country they're
/// connecting from when it was built, else the server's. Starts a build when none is fresh.
pub(crate) async fn current(
    state: &ApiState,
    a: &Authed,
    headers: &axum::http::HeaderMap,
) -> Result<Vec<Chart>, ApiError> {
    current_in(state, a, connection_country(headers).as_deref()).await
}

async fn current_in(
    state: &ApiState,
    a: &Authed,
    region: Option<&str>,
) -> Result<Vec<Chart>, ApiError> {
    let pool = state.catalog.pool();
    if !opts(pool).await.enabled {
        return Ok(vec![]);
    }
    let max_age = limit_age(state, a).await?;
    let (charts, stale) = {
        let b = built().lock().unwrap();
        let picked = region
            .and_then(|r| b.by_region.iter().find(|(c, _)| c.eq_ignore_ascii_case(r)))
            .map(|(_, c)| c.clone());
        (
            picked.unwrap_or_else(|| b.charts.clone()),
            b.at.is_none_or(|t| t.elapsed() > KEEP),
        )
    };
    if stale {
        let st = state.clone();
        tokio::spawn(async move { rebuild(&st).await });
    }
    let mut charts = charts;
    if max_age.is_none() {
        charts.iter_mut().for_each(|c| c.spare.clear());
    }
    let charts = with_library(state, a, charts).await?;
    Ok(match max_age {
        Some(age) => for_age_limit(state, charts, age, region).await,
        None => charts,
    })
}

/// The charts for the country asked for (else the caller's, else the server's), and which
/// country that turned out to be.
pub(crate) async fn for_region(
    state: &ApiState,
    a: &Authed,
    headers: &axum::http::HeaderMap,
    asked: Option<String>,
) -> Result<(Vec<Chart>, String), ApiError> {
    let asked = asked
        .filter(|r| !r.trim().is_empty())
        .or_else(|| connection_country(headers));
    let charts = current_in(state, a, asked.as_deref()).await?;
    let b = built().lock().unwrap();
    let region = asked
        .map(|r| r.to_uppercase())
        .filter(|r| b.by_region.iter().any(|(c, _)| c == r))
        .unwrap_or_else(|| b.region.clone());
    Ok((charts, region))
}

#[derive(Deserialize)]
struct ChartsQ {
    region: Option<String>,
}

async fn charts(
    State(state): State<ApiState>,
    a: Authed,
    headers: axum::http::HeaderMap,
    Query(q): Query<ChartsQ>,
) -> Result<Json<Value>, ApiError> {
    // the country asked for, else the one they're connecting from, else the server's
    let asked = q
        .region
        .filter(|r| !r.trim().is_empty())
        .or_else(|| connection_country(&headers));
    let charts = current_in(&state, &a, asked.as_deref()).await?;
    let b = built().lock().unwrap();
    let region = asked
        .map(|r| r.to_uppercase())
        .filter(|r| b.by_region.iter().any(|(c, _)| c == r))
        .unwrap_or_else(|| b.region.clone());
    let regions: Vec<Value> = b
        .by_region
        .iter()
        .map(|(c, _)| json!({ "code": c, "name": country_label(c) }))
        .collect();
    Ok(Json(json!({
        "charts": charts,
        "region": region,
        "regions": regions,
        "updatedAt": b.built_at,
        "building": b.building,
    })))
}

/// A trailer for something the library may not have: the YouTube key of TMDB's best trailer.
async fn trailer(
    State(state): State<ApiState>,
    _a: Authed,
    Path((media, id)): Path<(String, i64)>,
) -> Result<Json<Value>, ApiError> {
    if media != "movie" && media != "tv" {
        return Err(ApiError::bad_request("media is movie or tv"));
    }
    let tmdb = state
        .enricher
        .as_deref()
        .map(|e| e.tmdb())
        .ok_or_else(|| ApiError::unavailable("TMDB isn't set up"))?;
    let v = tmdb
        .get_json(&format!("/{media}/{id}/videos"), &[])
        .await
        .map_err(|e| ApiError::bad_gateway(&format!("TMDB: {e}")))?;
    let vids = v
        .get("results")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let score = |x: &Value| {
        let s = |k: &str| x.get(k).and_then(Value::as_str).unwrap_or("");
        (s("site") == "YouTube") as i32 * 100
            + (s("type") == "Trailer") as i32 * 10
            + x.get("official").and_then(Value::as_bool).unwrap_or(false) as i32
    };
    let best = vids
        .iter()
        .filter(|x| x.get("site").and_then(Value::as_str) == Some("YouTube"))
        .max_by_key(|x| score(x));
    match best.and_then(|b| b.get("key").and_then(Value::as_str)) {
        Some(k) => Ok(Json(json!({ "key": k, "site": "YouTube" }))),
        None => Err(ApiError::not_found("no trailer for this one")),
    }
}

async fn admin_json(state: &ApiState) -> Value {
    let pool = state.catalog.pool();
    let o = opts(pool).await;
    let b = built().lock().unwrap();
    json!({
        "options": o,
        "region": b.region,
        "services": SERVICES.iter().map(|s| json!({"key": s.key, "name": s.name})).collect::<Vec<_>>(),
        "charts": b.by_region.iter().flat_map(|(r, cs)| cs.iter().map(move |c| json!({"id": format!("{r}-{}", c.id), "region": r, "name": c.name, "kind": c.kind, "count": c.items.len(), "week": c.week}))).collect::<Vec<_>>(),
        "countries": PICKABLE.iter().map(|c| json!({"code": c, "name": country_label(c)})).collect::<Vec<_>>(),
        "errors": b.errors,
        "updatedAt": b.built_at,
        "building": b.building,
    })
}

async fn admin_get(State(state): State<ApiState>, _a: AdminAuthed) -> Json<Value> {
    Json(admin_json(&state).await)
}

async fn admin_put(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let mut cur = serde_json::to_value(opts(pool).await).unwrap_or_default();
    if let (Some(o), Some(n)) = (cur.as_object_mut(), b.as_object()) {
        for (k, v) in n {
            if o.contains_key(k) {
                o.insert(k.clone(), v.clone());
            }
        }
    }
    let o: Opts = serde_json::from_value(cur)
        .map_err(|e| ApiError::bad_request(&format!("bad chart options: {e}")))?;
    if let Some(bad) = o
        .services
        .iter()
        .find(|k| !SERVICES.iter().any(|s| s.key == k.as_str()))
    {
        return Err(ApiError::bad_request(&format!("no such service: {bad}")));
    }
    if let Some(bad) = o.regions.iter().find(|r| !PICKABLE.contains(&r.as_str())) {
        return Err(ApiError::bad_request(&format!(
            "no charts for country {bad}"
        )));
    }
    if let Some(bad) = o.custom.iter().find(|c| {
        c.name.trim().is_empty()
            || !(c.url.contains("mdblist.com/lists/") || c.url.contains("trakt.tv/users/"))
    }) {
        return Err(ApiError::bad_request(&format!(
            "{}: give a name and an MDBList or Trakt list address",
            bad.url
        )));
    }
    sqlx::query("INSERT INTO settings (key, value, updated_at) VALUES ('charts', $1, now()) ON CONFLICT (key) DO UPDATE SET value = $1, updated_at = now()")
        .bind(serde_json::to_value(&o).unwrap_or_default())
        .execute(pool)
        .await?;
    let st = state.clone();
    tokio::spawn(async move { rebuild(&st).await });
    Ok(Json(admin_json(&state).await))
}

async fn admin_refresh(State(state): State<ApiState>, _a: AdminAuthed) -> Json<Value> {
    rebuild(&state).await;
    Json(admin_json(&state).await)
}

#[cfg(test)]
mod tests {
    #[test]
    fn saved_charts_come_back_with_their_spares() {
        let item = |rank: usize| ChartItem {
            rank,
            media_type: "tv".into(),
            tmdb_id: rank as i64,
            title: format!("T{rank}"),
            ..Default::default()
        };
        let chart = Chart {
            id: "netflix-shows".into(),
            name: "Top 10 shows".into(),
            service: Some("netflix".into()),
            kind: "official".into(),
            week: None,
            items: vec![item(1), item(2)],
            related: vec![],
            spare: vec![item(11)],
        };
        let mut b = Built {
            region: "AU".into(),
            by_region: vec![("AU".into(), vec![chart])],
            ..Default::default()
        };
        let json = serde_json::to_value(super::Saved::of(&b)).unwrap();
        let back: super::Saved = serde_json::from_value(json).unwrap();
        b = Built::default();
        back.restore(&mut b);
        assert_eq!(b.region, "AU");
        assert_eq!(
            b.charts.len(),
            1,
            "the server's own country's charts are Home's"
        );
        assert_eq!(b.charts[0].items.len(), 2);
        assert_eq!(
            b.by_region[0].1[0].spare.len(),
            1,
            "spares are kept for age-limited profiles"
        );
        assert!(b.at.is_none(), "the next build still runs");
    }

    /// Netflix's US shows chart as the live file gave it: two stand-up specials filed under TV
    /// (TMDB has them as films) and Goliath twice (Season 1 and Season 2).
    #[test]
    fn netflix_chart_has_no_gaps_or_repeats() {
        let file = "United States\tUS\t2026-12-27\tTV\t1\tRaising The Cannons\tRaising The Cannons: Season 1\t2\n\
United States\tUS\t2026-12-27\tTV\t2\tEmily in Paris\tEmily in Paris: Season 6\t1\n\
United States\tUS\t2026-12-27\tTV\t3\tThe Murder of JonB\u{e9}net Ramsey\tLimited Series\t3\n\
United States\tUS\t2026-12-27\tTV\t4\tGoliath\tGoliath: Season 1\t1\n\
United States\tUS\t2026-12-27\tTV\t5\tRaw\tRaw: December 21, 2026\t1\n\
United States\tUS\t2026-12-27\tTV\t6\tGabriel Iglesias: Lone Star Fluffy\tN/A\t1\n\
United States\tUS\t2026-12-27\tTV\t7\tDanny Go!\tDanny Go!: Season 3\t5\n\
United States\tUS\t2026-12-27\tTV\t8\tOz Pearlman: Magic of the Mind\tN/A\t1\n\
United States\tUS\t2026-12-27\tTV\t9\tThe Hunting Wives\tThe Hunting Wives: Season 2\t5\n\
United States\tUS\t2026-12-27\tTV\t10\tGoliath\tGoliath: Season 2\t1\n";
        let rows: Vec<NetflixRow> = file
            .lines()
            .filter_map(|l| parse_netflix_line(l, "US"))
            .collect();
        assert_eq!(rows.len(), 10);
        // what TMDB gave back: the specials only as films, the rest as shows; Goliath is one show
        let found = |unknown: &[&str]| -> Vec<ChartItem> {
            rows.iter()
                .filter(|r| !unknown.contains(&r.title.as_str()))
                .map(|r| ChartItem {
                    rank: r.rank,
                    media_type: if r.season.is_none() { "movie" } else { "tv" }.into(),
                    tmdb_id: if r.title == "Goliath" {
                        99
                    } else {
                        r.rank as i64
                    },
                    title: r.title.clone(),
                    season: r.season.clone(),
                    ..Default::default()
                })
                .collect()
        };
        // all found: Goliath's second season is the same show, so nine places, 1 to 9
        let chart = ranked_unique(found(&[]), TOP);
        assert_eq!(
            chart.iter().map(|i| i.rank).collect::<Vec<_>>(),
            (1..=9).collect::<Vec<_>>()
        );
        assert_eq!(chart.iter().filter(|i| i.title == "Goliath").count(), 1);
        assert_eq!(chart[3].season.as_deref(), Some("Goliath: Season 1"));
        assert_eq!(chart[5].title, "Gabriel Iglesias: Lone Star Fluffy");
        // a short chart stays short: nothing is added from another list
        let short = ranked_unique(found(&[]), TOP);
        assert_eq!(short.len(), 9);
        assert_eq!(short.last().unwrap().rank, 9);
        // one not found at all (as before the fix, with 6 and 8 gone): still no hole
        let chart = ranked_unique(found(&["Danny Go!", "Raw"]), TOP);
        assert_eq!(
            chart.iter().map(|i| i.rank).collect::<Vec<_>>(),
            (1..=7).collect::<Vec<_>>()
        );
        assert_eq!(chart[4].title, "Gabriel Iglesias: Lone Star Fluffy");
    }

    #[test]
    fn ranked_unique_makes_ten_from_a_longer_list() {
        let mk = |id: i64, title: &str| ChartItem {
            rank: 0,
            media_type: "tv".into(),
            tmdb_id: id,
            title: title.into(),
            ..Default::default()
        };
        let mut list = vec![mk(1, "A"), mk(2, "B"), mk(2, "B again"), mk(3, "C")];
        list.push(mk(4, "swallowed star"));
        list.push(mk(5, "Swallowed Star"));
        list.extend((6..=20).map(|i| mk(i, &format!("T{i}"))));
        let out = ranked_unique(list, 10);
        assert_eq!(out.len(), 10);
        assert_eq!(
            out.iter().map(|i| i.rank).collect::<Vec<_>>(),
            (1..=10).collect::<Vec<_>>()
        );
        let mut ids: Vec<i64> = out.iter().map(|i| i.tmdb_id).collect();
        ids.dedup();
        assert_eq!(ids.len(), 10);
        assert!(
            !out.iter().any(|i| i.tmdb_id == 5),
            "the repeated name goes"
        );
    }

    #[test]
    fn top10_entries_take_each_title_once_from_the_right_charts() {
        let item = |rank: usize, tv: bool, id: i64| ChartItem {
            rank,
            media_type: if tv { "tv" } else { "movie" }.into(),
            tmdb_id: id,
            title: format!("t{id}"),
            ..Default::default()
        };
        let chart = |kind: &str, items: Vec<ChartItem>| Chart {
            id: kind.into(),
            name: kind.into(),
            service: None,
            kind: kind.into(),
            week: None,
            items,
            related: vec![],
            spare: vec![],
        };
        let by_region = vec![
            (
                "AU".to_string(),
                vec![
                    chart("official", vec![item(1, true, 10), item(2, false, 20)]),
                    chart("popular", vec![item(1, false, 30)]),
                    chart("top10", vec![item(1, true, 10), item(3, true, 40)]),
                ],
            ),
            (
                "US".to_string(),
                vec![chart("top10", vec![item(1, false, 50)])],
            ),
        ];
        let ids = |v: Vec<&ChartItem>| v.iter().map(|i| i.tmdb_id).collect::<Vec<_>>();
        assert_eq!(
            ids(top10_entries(&by_region, "AU", false)),
            vec![10, 20, 40]
        );
        let all = ids(top10_entries(&by_region, "AU", true));
        assert_eq!(all.len(), 4);
        assert!(all.contains(&50) && !all.contains(&30));
    }

    #[test]
    fn the_latest_season_that_has_started_is_requested() {
        let season = |n: i32, air: Option<&str>| tachyon_metadata::tmdb::SeasonSummary {
            season_number: n,
            air_date: air.map(String::from),
            ..Default::default()
        };
        let d = tachyon_metadata::tmdb::Details {
            seasons: vec![
                season(0, Some("2020-01-01")),
                season(1, Some("2022-11-23")),
                season(2, Some("2025-08-06")),
                season(3, Some("2027-05-01")),
                season(4, None),
            ],
            ..Default::default()
        };
        assert_eq!(latest_season(&d, "2026-12-15"), Some(2));
        let none = tachyon_metadata::tmdb::Details {
            seasons: vec![season(1, Some("2027-01-01"))],
            ..Default::default()
        };
        assert_eq!(latest_season(&none, "2026-12-15"), None);
    }

    #[test]
    fn certifications_are_read_from_tmdb_answers() {
        let film = json!({"results": [
            {"iso_3166_1": "US", "release_dates": [{"certification": ""}, {"certification": "PG"}]},
            {"iso_3166_1": "AU", "release_dates": [{"certification": "M"}]},
        ]});
        let c = certs_from(&film, false);
        assert_eq!(c.get("US").map(String::as_str), Some("PG"));
        assert_eq!(c.get("AU").map(String::as_str), Some("M"));
        let show = json!({"results": [{"iso_3166_1": "US", "rating": "TV-Y7"}, {"iso_3166_1": "GB", "rating": ""}]});
        let c = certs_from(&show, true);
        assert_eq!(c.len(), 1);
        assert_eq!(c.get("US").map(String::as_str), Some("TV-Y7"));
    }

    #[test]
    fn the_age_comes_from_the_first_country_that_rates_it() {
        let mut c = Certs::new();
        c.insert("US".into(), "TV-Y7".into());
        c.insert("AU".into(), "M".into());
        let order = |p: &str| tachyon_metadata::tmdb::country_order(Some(p));
        assert_eq!(age_in(&c, &order("AU")), Some(15));
        assert_eq!(age_in(&c, &order("GB")), Some(15)); // GB none, then AU
        assert_eq!(age_in(&Certs::new(), &order("AU")), None);
        // the strictest country wins, so a G in one place and an R in another is an R
        let mut c = Certs::new();
        c.insert("US".into(), "G".into());
        c.insert("AU".into(), "MA15+".into());
        assert_eq!(age_in(&c, &order("US")), Some(15));
        // a country that doesn't rate it doesn't make it unrated
        let mut c = Certs::new();
        c.insert("US".into(), "G".into());
        assert_eq!(age_in(&c, &order("AU")), Some(0));
    }

    use super::*;

    #[test]
    fn top10_feeds_are_only_where_known() {
        assert!(top10_feed("US", "disney").is_some());
        assert!(top10_feed("CA", "prime").is_some());
        assert!(top10_feed("CA", "max").is_none());
        assert!(top10_feed("AU", "disney").is_none());
        // Netflix keeps its own official Top 10
        assert!(TOP10_FEEDS.iter().all(|(_, s, _, _)| *s != "netflix"));
    }

    #[test]
    fn hero_labels() {
        let c = |name: &str, kind: &str| Chart {
            id: "x".into(),
            name: name.into(),
            service: None,
            kind: kind.into(),
            week: None,
            items: vec![],
            related: vec![],
            spare: vec![],
        };
        assert_eq!(
            hero_label(&c("Top 10 shows on Netflix in Australia", "official"), 2),
            "#2 show on Netflix in Australia this week"
        );
        assert_eq!(
            hero_label(&c("Top 10 films on Netflix in Australia", "top10"), 1),
            "#1 film on Netflix in Australia today"
        );
        assert_eq!(
            hero_label(&c("Popular films on Disney+ in the US", "popular"), 4),
            "Popular on Disney+ in the US"
        );
        assert_eq!(
            hero_label(&c("Staff picks", "custom"), 1),
            "#1 in Staff picks"
        );
    }

    #[test]
    fn country_from_the_connection() {
        let mut h = axum::http::HeaderMap::new();
        assert_eq!(connection_country(&h), None);
        h.insert("cf-ipcountry", "us".parse().unwrap());
        assert_eq!(connection_country(&h).as_deref(), Some("US"));
        for bad in ["XX", "T1", "", "USA", "1A"] {
            h.insert("cf-ipcountry", bad.parse().unwrap());
            assert_eq!(connection_country(&h), None, "{bad}");
        }
    }

    #[test]
    fn netflix_lines() {
        let l = "Australia\tAU\t2026-12-06\tTV (English)\t3\tWednesday: Season 2\tWednesday: Season 2\t4";
        let r = parse_netflix_line(l, "AU").unwrap();
        assert!(r.tv && r.rank == 3 && r.week == "2026-12-06");
        assert_eq!(r.title, "Wednesday: Season 2");
        let f =
            parse_netflix_line("Australia\tAU\t2026-12-06\tFilms\t1\tRio\tN/A\t1", "AU").unwrap();
        assert!(!f.tv && f.season.is_none());
        assert!(
            parse_netflix_line("Argentina\tAR\t2026-12-06\tFilms\t1\tRio\tN/A\t1", "AU").is_none()
        );
        assert!(parse_netflix_line("country_name\tcountry_iso2\tweek", "AU").is_none());
    }

    #[test]
    fn newer_counts_more() {
        let now = DateTime::parse_from_rfc3339("2026-12-14T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(freshness("2026-06-01", now), 1.0);
        assert_eq!(freshness("2024-06-01", now), 0.6);
        assert_eq!(freshness("2020-03-01", now), 0.2);
        assert_eq!(freshness("1999-09-20", now), 0.04);
        assert_eq!(freshness("", now), 0.5);
    }

    #[test]
    fn names_compare_loosely() {
        assert_eq!(norm("Wednesday: Season 2"), "wednesdayseason2");
        assert_eq!(
            norm("The Hunchback, Soul of Paris"),
            norm("the hunchback soul of paris")
        );
    }
}
