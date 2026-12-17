//! Watch history from other services. Somebody who has watched years of Netflix has told
//! Netflix a lot about what they like; a viewing-history download (or any CSV with a title and
//! a date) brings that here.
//!
//! The file is read at once and matched to TMDB in the background, a few titles at a time. What
//! is in the library is marked watched (films, and episodes Netflix names); everything matched is
//! kept in `outside_watches`, where it seeds recommendations (`apply`) and keeps titles a profile
//! has already seen out of the "to request" rows. Importing the same service again adds to what
//! is there (a second Netflix profile's file joins the first's; a title in both keeps the larger
//! play count and the later date), so importing one file twice changes nothing. Trakt's sync adds what it finds that the library lacks
//! too (`trakt::sync_profile`).

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
use axum::{Json, Router};
use chrono::{DateTime, NaiveDate, Utc};
use futures::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::discover::{recency, Signals};
use crate::{ApiError, ApiState, Authed};

/// The largest file taken (Netflix's "Download all" file for a busy account is a few MB).
const MAX_BYTES: usize = 16 * 1024 * 1024;
/// Titles matched from one file at most.
const MAX_TITLES: usize = 5000;
/// TMDB searches at once.
const AT_ONCE: usize = 6;

// ---- reading the file -----------------------------------------------------------------------

/// The rows of a CSV file: quoted fields may hold commas, quotes ("") and line breaks.
pub fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = vec![];
    let mut row: Vec<String> = vec![];
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    fn end_row(row: &mut Vec<String>, field: &mut String, rows: &mut Vec<Vec<String>>) {
        row.push(std::mem::take(field));
        if row.iter().any(|f| !f.trim().is_empty()) {
            rows.push(std::mem::take(row));
        } else {
            row.clear();
        }
    }
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\n' => end_row(&mut row, &mut field, &mut rows),
            '\r' => {}
            _ => field.push(c),
        }
    }
    end_row(&mut row, &mut field, &mut rows);
    rows
}

/// Which order a file writes day and month in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DateOrder {
    MonthFirst,
    DayFirst,
}

fn slash_parts(s: &str) -> Option<(u32, u32, i32)> {
    let s = s.split_whitespace().next()?;
    let p: Vec<&str> = s.split(['/', '.']).collect();
    if p.len() != 3 {
        return None;
    }
    let mut y: i32 = p[2].parse().ok()?;
    if p[2].len() <= 2 {
        y += 2000;
    }
    Some((p[0].parse().ok()?, p[1].parse().ok()?, y))
}

/// A date as Netflix writes it: 2024-03-01 (with or without a time), or 3/1/24 in either order.
pub fn date_in(s: &str, order: DateOrder) -> Option<NaiveDate> {
    let s = s.trim();
    if let Some(d) = s
        .get(..10)
        .and_then(|x| NaiveDate::parse_from_str(x, "%Y-%m-%d").ok())
    {
        return Some(d);
    }
    let (a, b, y) = slash_parts(s)?;
    match order {
        DateOrder::MonthFirst => NaiveDate::from_ymd_opt(y, a, b),
        DateOrder::DayFirst => NaiveDate::from_ymd_opt(y, b, a),
    }
}

/// The order a file's dates are in. A day over 12 settles it; otherwise the reading that keeps
/// the list in order (Netflix lists newest first) wins, and an American file is the tie-break.
pub fn date_order(dates: &[&str]) -> DateOrder {
    let parts: Vec<_> = dates.iter().filter_map(|d| slash_parts(d)).collect();
    if parts.iter().any(|p| p.0 > 12) {
        return DateOrder::DayFirst;
    }
    if parts.iter().any(|p| p.1 > 12) {
        return DateOrder::MonthFirst;
    }
    let disorder = |o| {
        let ds: Vec<NaiveDate> = dates.iter().filter_map(|d| date_in(d, o)).collect();
        let ups = ds.windows(2).filter(|w| w[1] > w[0]).count();
        let downs = ds.windows(2).filter(|w| w[1] < w[0]).count();
        ups.min(downs)
    };
    if disorder(DateOrder::DayFirst) < disorder(DateOrder::MonthFirst) {
        DateOrder::DayFirst
    } else {
        DateOrder::MonthFirst
    }
}

/// What a viewing-history title is.
#[derive(Debug, Clone, PartialEq)]
pub enum Guess {
    /// "Wednesday: Season 1: Wednesday's Child Is Full of Woe".
    Show {
        name: String,
        season: Option<i32>,
        episode: Option<String>,
    },
    /// "The Irishman".
    Film(String),
    /// "Glass Onion: A Knives Out Mystery", or a show with no seasons ("Our Planet: Jungles").
    Either {
        full: String,
        show: String,
        episode: String,
    },
}

const SEASON_WORDS: [&str; 9] = [
    "season",
    "series",
    "limited series",
    "miniseries",
    "temporada",
    "staffel",
    "saison",
    "stagione",
    "seizoen",
];
const PART_WORDS: [&str; 8] = [
    "part",
    "volume",
    "vol.",
    "chapter",
    "book",
    "collection",
    "episode",
    "act",
];

pub fn guess(title: &str) -> Guess {
    let title = title.trim();
    let parts: Vec<&str> = title
        .split(": ")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    for (i, p) in parts.iter().enumerate().skip(1) {
        let lower = p.to_lowercase();
        let starts = |w: &&str| lower == *w || lower.starts_with(&format!("{w} "));
        let season = SEASON_WORDS.iter().any(starts);
        // "Dune: Part Two" is a film; "Money Heist: Part 1: Episode 3" isn't
        if season || (PART_WORDS.iter().any(starts) && i + 1 < parts.len()) {
            return Guess::Show {
                name: parts[..i].join(": "),
                season: lower
                    .split_whitespace()
                    .last()
                    .and_then(|n| n.parse().ok())
                    .filter(|_| season && !lower.starts_with("limited")),
                episode: (i + 1 < parts.len()).then(|| parts[i + 1..].join(": ")),
            };
        }
    }
    if parts.len() >= 2 {
        Guess::Either {
            full: title.to_string(),
            show: parts[0].to_string(),
            episode: parts[1..].join(": "),
        }
    } else {
        Guess::Film(title.to_string())
    }
}

/// One row of the file that counts.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub title: String,
    pub date: Option<NaiveDate>,
}

#[derive(Debug, PartialEq)]
pub enum FileError {
    NoTitles,
    Empty,
    /// "Download all" holds every profile on the account: which one is this?
    ChooseProfile(Vec<String>),
}

/// The rows to import: "Title,Date" (one profile's viewing activity), Netflix's "Download all"
/// file (every profile, with trailers and previews among them), or any CSV with a title column.
pub fn read_file(text: &str, profile: Option<&str>) -> Result<Vec<Entry>, FileError> {
    let rows = csv_rows(text);
    let Some((header, rows)) = rows.split_first() else {
        return Err(FileError::Empty);
    };
    let find = |names: &[&str]| {
        header
            .iter()
            .position(|h| names.contains(&h.trim().to_lowercase().as_str()))
    };
    let title = find(&["title", "name", "show", "film", "movie"]).ok_or(FileError::NoTitles)?;
    let date = find(&[
        "date",
        "start time",
        "watched at",
        "watched_at",
        "last watched",
    ]);
    let who = find(&["profile name", "profile"]);
    let extra = find(&["supplemental video type"]);
    let cell = |r: &Vec<String>, i: Option<usize>| -> String {
        i.and_then(|i| r.get(i))
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let mut rows: Vec<&Vec<String>> = rows
        .iter()
        // trailers, previews and hooks aren't watching
        .filter(|r| cell(r, extra).is_empty())
        .filter(|r| !cell(r, Some(title)).is_empty())
        .collect();
    if who.is_some() {
        let mut names: Vec<String> = rows.iter().map(|r| cell(r, who)).collect();
        names.sort();
        names.dedup();
        names.retain(|n| !n.is_empty());
        match profile.map(str::trim).filter(|p| !p.is_empty()) {
            Some(p) => rows.retain(|r| cell(r, who).eq_ignore_ascii_case(p)),
            None if names.len() > 1 => return Err(FileError::ChooseProfile(names)),
            None => {}
        }
    }
    let dates: Vec<String> = rows.iter().map(|r| cell(r, date)).collect();
    let order = date_order(&dates.iter().map(String::as_str).collect::<Vec<_>>());
    let out: Vec<Entry> = rows
        .iter()
        .zip(&dates)
        .map(|(r, d)| Entry {
            title: cell(r, Some(title)),
            date: date_in(d, order),
        })
        .collect();
    if out.is_empty() {
        return Err(FileError::Empty);
    }
    Ok(out)
}

/// What to look up on TMDB, and what was watched of it.
#[derive(Debug, Clone, PartialEq)]
pub enum Lookup {
    Show(String),
    Film(String),
    Either { full: String, show: String },
}

impl Lookup {
    /// The name as the file gave it.
    pub fn name(&self) -> &str {
        match self {
            Lookup::Show(n) | Lookup::Film(n) => n,
            Lookup::Either { full, .. } => full,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Group {
    pub plays: i32,
    pub last: Option<NaiveDate>,
    /// Episodes named: (season, episode title).
    pub episodes: Vec<(Option<i32>, String)>,
}

/// The file's rows by what to look up. A name before a colon that comes up with different
/// endings is a show ("Our Planet: Jungles", "Our Planet: Coastal Seas").
pub fn group(entries: &[Entry]) -> Vec<(Lookup, Group)> {
    let guesses: Vec<Guess> = entries.iter().map(|e| guess(&e.title)).collect();
    let mut endings: HashMap<String, HashSet<String>> = HashMap::new();
    for g in &guesses {
        if let Guess::Either { show, episode, .. } = g {
            endings
                .entry(show.to_lowercase())
                .or_default()
                .insert(episode.to_lowercase());
        }
    }
    let mut order: Vec<Lookup> = vec![];
    let mut groups: HashMap<String, Group> = HashMap::new();
    for (e, g) in entries.iter().zip(guesses) {
        let (lookup, episode) = match g {
            Guess::Show {
                name,
                season,
                episode,
            } => (Lookup::Show(name), episode.map(|ep| (season, ep))),
            Guess::Film(t) => (Lookup::Film(t), None),
            Guess::Either {
                full,
                show,
                episode,
            } => {
                if endings.get(&show.to_lowercase()).map_or(0, HashSet::len) > 1 {
                    (Lookup::Show(show), Some((None, episode)))
                } else {
                    (Lookup::Either { full, show }, Some((None, episode)))
                }
            }
        };
        let key = format!("{lookup:?}").to_lowercase();
        let entry = groups.entry(key).or_insert_with(|| {
            order.push(lookup.clone());
            Group::default()
        });
        entry.plays += 1;
        entry.last = entry.last.max(e.date);
        if let Some(ep) = episode {
            entry.episodes.push(ep);
        }
    }
    order
        .into_iter()
        .take(MAX_TITLES)
        .map(|l| {
            let g = groups
                .remove(&format!("{l:?}").to_lowercase())
                .unwrap_or_default();
            (l, g)
        })
        .collect()
}

// ---- matching -------------------------------------------------------------------------------

pub fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The best TMDB match for `q`: a title that reads the same, or (unless `strict`) the first.
async fn search(state: &ApiState, tv: bool, q: &str, strict: bool) -> Option<(i64, String)> {
    let tmdb = state.enricher.as_deref()?.tmdb();
    let path = if tv { "/search/tv" } else { "/search/movie" };
    let v = tmdb
        .get_json(path, &[("query", q), ("include_adult", "false")])
        .await
        .ok()?;
    let results = v.get("results")?.as_array()?;
    let (k, ok) = if tv {
        ("name", "original_name")
    } else {
        ("title", "original_title")
    };
    let text = |r: &Value, k: &str| r.get(k).and_then(Value::as_str).map(str::to_string);
    let want = norm(q);
    let hit = results
        .iter()
        .take(10)
        .find(|r| {
            text(r, k).is_some_and(|n| norm(&n) == want)
                || text(r, ok).is_some_and(|n| norm(&n) == want)
        })
        .or_else(|| results.first().filter(|_| !strict))?;
    Some((hit.get("id")?.as_i64()?, text(hit, k)?))
}

/// (show, TMDB id, title) for a lookup.
async fn find(state: &ApiState, l: &Lookup) -> Option<(bool, i64, String)> {
    let tag = |tv: bool| move |(id, t): (i64, String)| (tv, id, t);
    match l {
        Lookup::Show(n) => search(state, true, n, false).await.map(tag(true)),
        Lookup::Film(n) => match search(state, false, n, false).await {
            Some(f) => Some(tag(false)(f)),
            None => search(state, true, n, true).await.map(tag(true)),
        },
        Lookup::Either { full, show } => {
            if let Some(f) = search(state, false, full, true).await {
                return Some(tag(false)(f));
            }
            if let Some(s) = search(state, true, show, true).await {
                return Some(tag(true)(s));
            }
            search(state, false, full, false).await.map(tag(false))
        }
    }
}

// ---- the import -----------------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
struct Job {
    running: bool,
    source: String,
    done: usize,
    total: usize,
    last: Option<Value>,
    error: Option<String>,
}

/// Titles from a file that matched nothing, kept with the import's summary so whoever looks
/// into "why didn't all of it come through" can see which (at most this many).
const MISSED_KEPT: usize = 100;

fn jobs() -> &'static Mutex<HashMap<i64, Job>> {
    static JOBS: OnceLock<Mutex<HashMap<i64, Job>>> = OnceLock::new();
    JOBS.get_or_init(Default::default)
}

fn at(d: Option<NaiveDate>) -> Option<DateTime<Utc>> {
    d.and_then(|d| d.and_hms_opt(20, 0, 0)).map(|t| t.and_utc())
}

struct Found {
    show: bool,
    tmdb: i64,
    title: String,
    group: Group,
}

async fn run(
    state: ApiState,
    profile: i64,
    source: String,
    replace: bool,
    groups: Vec<(Lookup, Group)>,
) {
    let rows: i64 = groups.iter().map(|g| g.1.plays as i64).sum();
    let total = groups.len();
    let mut found: HashMap<(bool, i64), Found> = HashMap::new();
    let mut stream = futures::stream::iter(groups)
        .map(|(l, g)| {
            let state = state.clone();
            async move { (find(&state, &l).await, g, l) }
        })
        .buffer_unordered(AT_ONCE);
    let (mut done, mut hits) = (0, 0);
    let mut missed: Vec<String> = vec![];
    while let Some((hit, g, l)) = stream.next().await {
        done += 1;
        if let Some(j) = jobs().lock().unwrap().get_mut(&profile) {
            j.done = done;
        }
        let Some((show, tmdb, title)) = hit else {
            if missed.len() < MISSED_KEPT {
                missed.push(l.name().to_string());
            }
            continue;
        };
        hits += 1;
        let f = found.entry((show, tmdb)).or_insert(Found {
            show,
            tmdb,
            title,
            group: Group::default(),
        });
        f.group.plays += g.plays;
        f.group.last = f.group.last.max(g.last);
        f.group.episodes.extend(g.episodes);
    }
    let result = save(state.catalog.pool(), profile, &source, replace, &found).await;
    let mut jobs = jobs().lock().unwrap();
    let j = jobs.entry(profile).or_default();
    j.running = false;
    match result {
        Ok((in_library, marked)) => {
            j.last = Some(json!({
                "source": source, "rows": rows, "titles": total, "matched": found.len(),
                "notFound": total - hits, "notFoundSample": missed, "inLibrary": in_library,
                "markedWatched": marked, "at": Utc::now(),
            }));
            j.error = None;
        }
        Err(e) => {
            tracing::warn!("watch history import: {e}");
            j.error = Some("Could not save the import. Try again in a minute.".into());
        }
    }
}

/// Adds what was found to what this service's earlier imports left (a title already there keeps
/// the larger play count and the later date), or with `replace` first forgets what that service
/// had imported for the profile (in the same transaction), and marks what the library has
/// as watched. Returns (titles in the library, films and episodes newly marked watched).
async fn save(
    pool: &PgPool,
    profile: i64,
    source: &str,
    replace: bool,
    found: &HashMap<(bool, i64), Found>,
) -> Result<(usize, i64), sqlx::Error> {
    let list: Vec<&Found> = found.values().collect();
    let mut tx = pool.begin().await?;
    if replace {
        sqlx::query("DELETE FROM outside_watches WHERE profile_id = $1 AND source = $2")
            .bind(profile)
            .bind(source)
            .execute(&mut *tx)
            .await?;
    }
    for chunk in list.chunks(1000) {
        let kinds: Vec<&str> = chunk
            .iter()
            .map(|f| if f.show { "tv" } else { "movie" })
            .collect();
        let ids: Vec<i64> = chunk.iter().map(|f| f.tmdb).collect();
        let names: Vec<&str> = chunk.iter().map(|f| f.title.as_str()).collect();
        let plays: Vec<i32> = chunk.iter().map(|f| f.group.plays.max(1)).collect();
        let last: Vec<Option<DateTime<Utc>>> = chunk.iter().map(|f| at(f.group.last)).collect();
        sqlx::query(
            "INSERT INTO outside_watches (profile_id, source, media_type, tmdb_id, title, plays, last_watched)
             SELECT $1, $2, x.k, x.t, x.n, x.p, x.l
               FROM unnest($3::text[], $4::bigint[], $5::text[], $6::int[], $7::timestamptz[]) AS x(k, t, n, p, l)
             ON CONFLICT (profile_id, source, media_type, tmdb_id) DO UPDATE SET
                 plays = GREATEST(outside_watches.plays, EXCLUDED.plays),
                 last_watched = GREATEST(outside_watches.last_watched, EXCLUDED.last_watched)",
        )
        .bind(profile)
        .bind(source)
        .bind(&kinds)
        .bind(&ids)
        .bind(&names)
        .bind(&plays)
        .bind(&last)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;

    // the library's copies: films are watched; shows by the episodes the file names
    let ids = |show: bool| -> Vec<i64> {
        list.iter()
            .filter(|f| f.show == show)
            .map(|f| f.tmdb)
            .collect()
    };
    let films: Vec<(i64, i64)> =
        sqlx::query_as("SELECT id, tmdb_id FROM titles WHERE kind = 'movie' AND tmdb_id = ANY($1)")
            .bind(ids(false))
            .fetch_all(pool)
            .await?;
    let shows: Vec<(i64, i64)> =
        sqlx::query_as("SELECT id, tmdb_id FROM titles WHERE kind = 'show' AND tmdb_id = ANY($1)")
            .bind(ids(true))
            .fetch_all(pool)
            .await?;
    let mut play: Vec<(i64, Option<DateTime<Utc>>)> = films
        .iter()
        .filter_map(|(id, t)| found.get(&(false, *t)).map(|f| (*id, at(f.group.last))))
        .collect();
    let show_ids: Vec<i64> = shows.iter().map(|s| s.0).collect();
    let eps: Vec<(i64, Option<i32>, String, i64)> = sqlx::query_as(
        "SELECT s.parent_id, s.season_number, e.name, e.id FROM titles e
           JOIN titles s ON s.id = e.parent_id AND s.kind = 'season'
          WHERE e.kind = 'episode' AND s.parent_id = ANY($1)",
    )
    .bind(&show_ids)
    .fetch_all(pool)
    .await?;
    let mut by_name: HashMap<(i64, Option<i32>, String), i64> = HashMap::new();
    for (show, season, name, id) in eps {
        let n = norm(&name);
        if n.len() < 3 {
            continue;
        }
        by_name.insert((show, season, n.clone()), id);
        by_name.entry((show, None, n)).or_insert(id);
    }
    for (show, tmdb) in &shows {
        let Some(f) = found.get(&(true, *tmdb)) else {
            continue;
        };
        for (season, ep) in &f.group.episodes {
            let key = (*show, *season, norm(ep));
            if let Some(id) = by_name
                .get(&key)
                .or_else(|| by_name.get(&(*show, None, key.2.clone())))
            {
                play.push((*id, at(f.group.last)));
            }
        }
    }
    let marked = crate::trakt::import_played(pool, profile, &play).await?;
    Ok((films.len() + shows.len(), marked))
}

/// What a profile watched elsewhere, into its signals: titles the library has become seeds (and
/// aren't suggested again); the rest seed the "to request" rows and are never suggested there.
pub(crate) async fn apply(pool: &PgPool, profile: i64, s: &mut Signals) -> Result<(), sqlx::Error> {
    type Row = (String, i64, String, i64, Option<DateTime<Utc>>, Option<i64>);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT o.media_type, o.tmdb_id, max(o.title), sum(o.plays)::bigint, max(o.last_watched),
                (SELECT t.id FROM titles t
                  WHERE t.tmdb_id = o.tmdb_id AND t.kind = CASE o.media_type WHEN 'tv' THEN 'show' ELSE 'movie' END
                  ORDER BY t.id LIMIT 1)
           FROM outside_watches o WHERE o.profile_id = $1
          GROUP BY o.media_type, o.tmdb_id",
    )
    .bind(profile)
    .fetch_all(pool)
    .await?;
    if rows.is_empty() {
        return Ok(());
    }
    let now = Utc::now();
    let mut extra: HashMap<i64, f32> = HashMap::new();
    for (kind, tmdb, title, plays, last, local) in rows {
        let show = kind == "tv";
        s.outside_seen.insert((show, tmdb));
        let w =
            outside_weight(show, plays) * recency(last.map_or(10_000, |l| (now - l).num_days()));
        match local {
            // watched here as well: already counted
            Some(id) if s.exclude.contains(&id) => {}
            Some(id) => {
                *extra.entry(id).or_default() += w;
                s.exclude.insert(id);
            }
            None => s.outside.push((show, tmdb, title, w)),
        }
    }
    for (id, w) in extra {
        match s.seeds.iter_mut().find(|x| x.0 == id) {
            Some(x) => x.1 += w,
            None => s.seeds.push((id, w)),
        }
    }
    s.seeds
        .sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    s.outside
        .sort_by(|a, b| b.3.total_cmp(&a.3).then(a.1.cmp(&b.1)));
    Ok(())
}

/// How much a title watched elsewhere counts: a film once, a show more the more of it was watched.
pub fn outside_weight(show: bool, plays: i64) -> f32 {
    if show {
        (0.5 + 0.15 * plays as f32).min(2.0)
    } else {
        1.0
    }
}

// ---- routes ---------------------------------------------------------------------------------

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route(
            "/history/imports",
            get(status)
                .post(start)
                .layer(DefaultBodyLimit::max(MAX_BYTES)),
        )
        .route("/history/imports/:source", delete(forget))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Upload {
    /// "netflix" (the default) or "csv" (any other file with a title column).
    source: Option<String>,
    text: String,
    /// For Netflix's "Download all" file, which holds every profile: whose rows to take.
    profile_name: Option<String>,
    /// "add" (the default) keeps what earlier imports of this service left and adds to it;
    /// "replace" forgets that service's earlier imported titles first.
    mode: Option<String>,
}

/// Reads the file and starts matching it (202); `GET /history/imports` shows how it's going.
async fn start(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<Upload>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    if state.enricher.is_none() {
        return Err(ApiError::unavailable(
            "Titles can't be matched because TMDB isn't set up on this server. An admin can add a TMDB key in Admin.",
        ));
    }
    let source = match b.source.as_deref().unwrap_or("netflix") {
        "netflix" => "netflix",
        "csv" | "other" => "csv",
        _ => return Err(ApiError::bad_request("source is netflix or csv")),
    };
    let replace = match b.mode.as_deref().unwrap_or("add") {
        "add" => false,
        "replace" => true,
        _ => return Err(ApiError::bad_request("mode is add or replace")),
    };
    let entries = read_file(&b.text, b.profile_name.as_deref()).map_err(|e| match e {
        FileError::NoTitles => ApiError::bad_request(
            "That file has no Title column. On Netflix, download it from Account, Profile, Viewing activity.",
        ),
        FileError::Empty => ApiError::bad_request("There's nothing to import in that file."),
        FileError::ChooseProfile(names) => ApiError {
            code: "choose_profile",
            data: Some(json!({ "profiles": names })),
            ..ApiError::bad_request("This file has every profile on the Netflix account. Pick which one is yours.")
        },
    })?;
    let groups = group(&entries);
    let profile = a.profile.0;
    {
        let mut jobs = jobs().lock().unwrap();
        let j = jobs.entry(profile).or_default();
        if j.running {
            return Err(ApiError::conflict(
                "An import is already running for this profile.",
            ));
        }
        *j = Job {
            running: true,
            source: source.into(),
            total: groups.len(),
            last: j.last.take(),
            ..Job::default()
        };
    }
    let titles = groups.len();
    let source = source.to_string();
    tokio::spawn(run(state, profile, source, replace, groups));
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({ "started": true, "rows": entries.len(), "titles": titles })),
    ))
}

async fn status(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    Ok(Json(imports_of(state.catalog.pool(), a.profile.0).await?))
}

/// A profile's watch-history imports: what each service added, the import running now (if
/// any) and the last one's summary, with a sample of the titles that matched nothing. The
/// profile's own `GET /history/imports`, and what the diagnostics account sees for a linked
/// tester (`GET /discord/accounts/:id`).
pub(crate) async fn imports_of(pool: &PgPool, profile: i64) -> Result<Value, sqlx::Error> {
    let job = jobs()
        .lock()
        .unwrap()
        .get(&profile)
        .cloned()
        .unwrap_or_default();
    let sources: Vec<(String, i64, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT source, count(*), max(last_watched) FROM outside_watches
          WHERE profile_id = $1 GROUP BY source ORDER BY source",
    )
    .bind(profile)
    .fetch_all(pool)
    .await?;
    let mut v = json!({
        "running": job.running,
        "sources": sources.into_iter().map(|(source, titles, last)| json!({
            "source": source, "titles": titles, "lastWatched": last,
        })).collect::<Vec<_>>(),
    });
    if job.running {
        v["source"] = json!(job.source);
        v["done"] = json!(job.done);
        v["total"] = json!(job.total);
    }
    if let Some(last) = job.last {
        v["last"] = last;
    }
    if let Some(e) = job.error {
        v["error"] = json!(e);
    }
    Ok(v)
}

/// Forgets what one service's imports added (titles marked watched stay watched).
async fn forget(
    State(state): State<ApiState>,
    a: Authed,
    Path(source): Path<String>,
) -> Result<StatusCode, ApiError> {
    sqlx::query("DELETE FROM outside_watches WHERE profile_id = $1 AND source = $2")
        .bind(a.profile.0)
        .bind(&source)
        .execute(state.catalog.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// For the integration tests (`tests/history_import.rs`): saves titles as an import would, as
/// (is a show, TMDB id, title, plays, last watched). Returns what `save` returns.
#[doc(hidden)]
pub async fn save_for_test(
    pool: &PgPool,
    profile: i64,
    source: &str,
    replace: bool,
    titles: &[(bool, i64, &str, i32, Option<NaiveDate>)],
) -> Result<(usize, i64), sqlx::Error> {
    let found: HashMap<(bool, i64), Found> = titles
        .iter()
        .map(|(show, tmdb, title, plays, last)| {
            (
                (*show, *tmdb),
                Found {
                    show: *show,
                    tmdb: *tmdb,
                    title: (*title).to_string(),
                    group: Group {
                        plays: *plays,
                        last: *last,
                        episodes: Vec::new(),
                    },
                },
            )
        })
        .collect();
    save(pool, profile, source, replace, &found).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_fields_keep_commas_quotes_and_the_bom() {
        let rows = csv_rows("\u{feff}Title,Date\r\n\"Love, Death & Robots: Volume 1: Sonnie's Edge\",\"3/1/24\"\n\"Say \"\"Hi\"\"\",1/2/23\n\n");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1][0], "Love, Death & Robots: Volume 1: Sonnie's Edge");
        assert_eq!(rows[2][0], "Say \"Hi\"");
        assert_eq!(rows[2][1], "1/2/23");
    }

    #[test]
    fn titles_are_told_apart() {
        assert_eq!(
            guess("Wednesday: Season 1: Wednesday's Child Is Full of Woe"),
            Guess::Show {
                name: "Wednesday".into(),
                season: Some(1),
                episode: Some("Wednesday's Child Is Full of Woe".into())
            }
        );
        assert_eq!(
            guess("Beef: Limited Series: The Birds Don't Sing"),
            Guess::Show {
                name: "Beef".into(),
                season: None,
                episode: Some("The Birds Don't Sing".into())
            }
        );
        assert_eq!(
            guess("Money Heist: Part 1: Episode 3"),
            Guess::Show {
                name: "Money Heist".into(),
                season: None,
                episode: Some("Episode 3".into())
            }
        );
        assert_eq!(
            guess("Dune: Part Two"),
            Guess::Either {
                full: "Dune: Part Two".into(),
                show: "Dune".into(),
                episode: "Part Two".into()
            }
        );
        assert_eq!(guess("The Irishman"), Guess::Film("The Irishman".into()));
    }

    #[test]
    fn a_prefix_with_several_endings_is_a_show() {
        let e = |t: &str| Entry {
            title: t.into(),
            date: None,
        };
        let g = group(&[
            e("Our Planet: Jungles"),
            e("Our Planet: Coastal Seas"),
            e("Glass Onion: A Knives Out Mystery"),
            e("Glass Onion: A Knives Out Mystery"),
        ]);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].0, Lookup::Show("Our Planet".into()));
        assert_eq!(g[0].1.plays, 2);
        assert_eq!(g[0].1.episodes.len(), 2);
        assert!(matches!(g[1].0, Lookup::Either { .. }));
        assert_eq!(g[1].1.plays, 2);
    }

    #[test]
    fn dates_are_read_in_the_files_order() {
        // an Australian file, newest first: only day-first keeps it in order
        let au = ["3/2/24", "1/2/24", "28/1/24"];
        assert_eq!(date_order(&au), DateOrder::DayFirst);
        // an American one where no day is over 12: month-first keeps it in order
        let us = ["3/2/24", "3/1/24", "2/28/24"];
        assert_eq!(date_order(&us), DateOrder::MonthFirst);
        let ambiguous = ["12/1/24", "11/1/24", "10/1/24"];
        assert_eq!(date_order(&ambiguous), DateOrder::MonthFirst);
        assert_eq!(
            date_in("2024-03-01 20:15:00", DateOrder::DayFirst),
            NaiveDate::from_ymd_opt(2024, 3, 1)
        );
        assert_eq!(
            date_in("3/1/24", DateOrder::DayFirst),
            NaiveDate::from_ymd_opt(2024, 1, 3)
        );
    }

    #[test]
    fn download_all_asks_whose_rows_and_skips_trailers() {
        let file = "Profile Name,Start Time,Duration,Attributes,Title,Supplemental Video Type\n\
                    Joe,2024-03-01 20:00:00,00:40:00,,The Irishman,\n\
                    Joe,2024-03-01 19:58:00,00:01:00,,Trailer: Thing,TRAILER\n\
                    Kid,2024-02-01 08:00:00,00:20:00,,Bluey: Season 1: Magic Xylophone,\n";
        assert_eq!(
            read_file(file, None),
            Err(FileError::ChooseProfile(vec!["Joe".into(), "Kid".into()]))
        );
        let joe = read_file(file, Some("joe")).unwrap();
        assert_eq!(
            joe,
            vec![Entry {
                title: "The Irishman".into(),
                date: NaiveDate::from_ymd_opt(2024, 3, 1)
            }]
        );
        assert_eq!(read_file("Foo,Bar\n1,2\n", None), Err(FileError::NoTitles));
    }

    #[test]
    fn shows_count_more_the_more_was_watched() {
        assert!(outside_weight(true, 20) > outside_weight(true, 2));
        assert!(outside_weight(true, 100) <= 2.0);
        assert_eq!(outside_weight(false, 3), 1.0);
    }
}
