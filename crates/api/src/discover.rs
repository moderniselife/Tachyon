//! Taste and Discover: what each profile told us it loves (the first-run onboarding, asked once per
//! profile on whichever device opens first), the signals it gives off while watching, and the
//! Discover page that Search shows before anything is typed.
//!
//! How Discover ranks a title it hasn't watched yet:
//! - Seeds: titles the profile hearted (in onboarding or on the title page) or rated, and titles it
//!   engaged with (finishing a show
//!   counts most, a few episodes some, stopping in the opening minutes counts against). A title
//!   in a seed's TMDB "similar" or "recommendations" list scores the seed's weight, and the best
//!   seed becomes the card's reason ("Because you liked Severance").
//! - Genres: loved genres and the genres of seeds raise a title; "not for me" genres sink it.
//! - Quality and freshness: TMDB rating, and recently added.
//! - A little noise, stable for a day, so the page isn't the same list every visit. "Something
//!   else" walks down the list.
//!
//! With nothing to go on (no picks, nothing watched) it is a shuffle of the library's well-rated
//! titles, and it learns from there.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Datelike, Timelike, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgPool;
use tachyon_catalog::ProfileId;

use crate::dto::TitleCard;
use crate::queries::{PLAYABLE, Q};
use crate::{parse_id, ApiError, ApiState, Authed};

/// The genre buckets people pick from, and the TMDB/TVDB genre names each covers.
pub const GENRES: &[(&str, &str, &[&str])] = &[
    ("comedy", "Comedy", &["Comedy"]),
    ("drama", "Drama", &["Drama"]),
    ("crime", "Crime", &["Crime"]),
    ("scifi", "Sci-fi", &["Science Fiction", "Sci-Fi & Fantasy"]),
    (
        "action",
        "Action",
        &[
            "Action",
            "Action & Adventure",
            "Adventure",
            "Action/Adventure",
            "Martial Arts",
        ],
    ),
    ("thriller", "Thriller", &["Thriller", "Suspense"]),
    ("animation", "Animation", &["Animation", "Anime"]),
    ("mystery", "Mystery", &["Mystery"]),
    ("horror", "Horror", &["Horror"]),
    ("fantasy", "Fantasy", &["Fantasy", "Sci-Fi & Fantasy"]),
    ("romance", "Romance", &["Romance"]),
    ("family", "Family", &["Family", "Kids", "Children"]),
    (
        "history",
        "History",
        &["History", "War", "War & Politics", "Biography"],
    ),
    ("documentary", "Documentary", &["Documentary"]),
    (
        "reality",
        "Reality",
        &["Reality", "Game Show", "Home and Garden", "Food", "Travel"],
    ),
    ("music", "Musicals", &["Music", "Musical"]),
];

/// Buckets a kids profile (a limit under 15) isn't offered, even when a few titles fit.
const KIDS_HIDE: &[&str] = &["horror", "thriller", "crime", "romance", "history"];
/// What a kids profile sees first.
const KIDS_FIRST: &[&str] = &[
    "animation",
    "family",
    "comedy",
    "action",
    "fantasy",
    "music",
    "scifi",
    "mystery",
    "documentary",
    "reality",
];

/// Friendlier names for a kids profile.
fn kids_name(id: &str) -> Option<&'static str> {
    Some(match id {
        "animation" => "Cartoons",
        "family" => "Family movies",
        "action" => "Adventure",
        "fantasy" => "Magic & fantasy",
        "music" => "Music & sing-along",
        "scifi" => "Space & robots",
        "documentary" => "Documentaries",
        "reality" => "Games & challenges",
        _ => return None,
    })
}

pub(crate) fn genre_index(id: &str) -> Option<usize> {
    GENRES.iter().position(|g| g.0 == id)
}

/// Bucket bits for a title's genre names.
pub fn genre_bits(names: &[String]) -> u32 {
    let mut bits = 0u32;
    for (i, (_, _, covers)) in GENRES.iter().enumerate() {
        if names
            .iter()
            .any(|n| covers.iter().any(|c| c.eq_ignore_ascii_case(n)))
        {
            bits |= 1 << i;
        }
    }
    bits
}

// ---------- the library, as Discover sees it ----------

/// A movie or show that could be suggested.
#[derive(Debug, Clone)]
pub struct Item {
    pub id: i64,
    pub show: bool,
    pub tmdb: Option<i64>,
    pub library: Option<i64>,
    pub age: Option<i32>,
    pub genres: u32,
    pub rating: Option<f32>,
    /// Movies only.
    pub runtime_min: Option<i32>,
    pub backdrop: bool,
    pub added_days: f32,
    /// TMDB ids of similar and recommended titles (same kind).
    pub related: Vec<i64>,
    /// Profiles on this server that have watched any of it.
    pub watchers: u32,
    /// How many other titles in the library list it as similar or recommended: a popularity proxy.
    pub refs: u32,
    /// Released (first aired, for a show).
    pub year: Option<i32>,
    /// Seasons it belongs to (`seasons::CHRISTMAS` ...), 0 for most titles.
    pub seasons: u8,
}

#[derive(Debug, Default)]
pub struct Universe {
    pub items: Vec<Item>,
    by_id: HashMap<i64, usize>,
    by_tmdb: HashMap<(bool, i64), usize>,
    /// "People here who watched this also watched": each title's closest titles by who watched
    /// both, with how close (0..1). From this server's own viewing (`with_cowatch`).
    cowatch: HashMap<usize, Vec<(usize, f32)>>,
}

impl Universe {
    /// The same library without "also watched" (to measure what it adds).
    pub fn without_cowatch(&self) -> Universe {
        Universe {
            items: self.items.clone(),
            by_id: self.by_id.clone(),
            by_tmdb: self.by_tmdb.clone(),
            cowatch: HashMap::new(),
        }
    }
}

/// Neighbours kept per title, and the fewest shared viewers that count.
const COWATCH_KEEP: usize = 20;
const COWATCH_MIN: u32 = 2;
/// A profile's most recent titles that count for co-watching (keeps the work bounded).
const COWATCH_PER_PROFILE: usize = 300;

impl Universe {
    pub fn new(mut items: Vec<Item>) -> Self {
        let mut by_tmdb = HashMap::new();
        for (i, it) in items.iter().enumerate() {
            if let Some(t) = it.tmdb {
                by_tmdb.insert((it.show, t), i);
            }
        }
        let mut refs = vec![0u32; items.len()];
        for it in &items {
            for t in &it.related {
                if let Some(&j) = by_tmdb.get(&(it.show, *t)) {
                    refs[j] += 1;
                }
            }
        }
        for (it, r) in items.iter_mut().zip(refs) {
            it.refs = r;
        }
        let by_id = items.iter().enumerate().map(|(i, it)| (it.id, i)).collect();
        Universe {
            items,
            by_id,
            by_tmdb,
            cowatch: HashMap::new(),
        }
    }

    /// Learn "people who watched this also watched" from what each profile here watched (title
    /// ids, most recent first). Closeness is cosine over shared viewers, shrunk when few profiles
    /// share it (two viewers in common is a hint, ten is a pattern): c / sqrt(n_a n_b) * c / (c + 3).
    pub fn with_cowatch(mut self, profiles: &[Vec<i64>]) -> Self {
        let mut n: HashMap<usize, u32> = HashMap::new();
        let mut c: HashMap<(usize, usize), u32> = HashMap::new();
        for titles in profiles {
            let mut idx: Vec<usize> = titles
                .iter()
                .take(COWATCH_PER_PROFILE)
                .filter_map(|id| self.by_id.get(id).copied())
                .collect();
            idx.sort_unstable();
            idx.dedup();
            for (k, &a) in idx.iter().enumerate() {
                *n.entry(a).or_default() += 1;
                for &b in &idx[k + 1..] {
                    *c.entry((a, b)).or_default() += 1;
                }
            }
        }
        let mut near: HashMap<usize, Vec<(usize, f32)>> = HashMap::new();
        for ((a, b), shared) in c {
            if shared < COWATCH_MIN {
                continue;
            }
            let (na, nb) = (n[&a] as f32, n[&b] as f32);
            let s = shared as f32;
            let sim = s / (na * nb).sqrt() * s / (s + 3.0);
            near.entry(a).or_default().push((b, sim));
            near.entry(b).or_default().push((a, sim));
        }
        for v in near.values_mut() {
            v.sort_by(|x, y| y.1.total_cmp(&x.1).then(x.0.cmp(&y.0)));
            v.truncate(COWATCH_KEEP);
        }
        self.cowatch = near;
        self
    }

    /// Titles people here watched along with `id`, closest first.
    pub fn also_watched(&self, id: i64) -> &[(usize, f32)] {
        self.by_id
            .get(&id)
            .and_then(|i| self.cowatch.get(i))
            .map_or(&[], Vec::as_slice)
    }

    /// Whether the library has this film (`show` false) or show by TMDB id.
    pub fn has_tmdb(&self, show: bool, tmdb: i64) -> bool {
        self.by_tmdb.contains_key(&(show, tmdb))
    }

    pub fn get(&self, id: i64) -> Option<&Item> {
        self.by_id.get(&id).map(|&i| &self.items[i])
    }

    pub(crate) fn related_of<'a>(&'a self, it: &'a Item) -> impl Iterator<Item = usize> + 'a {
        let show = it.show;
        it.related
            .iter()
            .filter_map(move |t| self.by_tmdb.get(&(show, *t)).copied())
    }
}

type Cache = Mutex<HashMap<String, (Instant, Arc<Universe>)>>;
fn cache() -> &'static Cache {
    static C: OnceLock<Cache> = OnceLock::new();
    C.get_or_init(Default::default)
}
/// Databases whose library is being rebuilt right now (one rebuild at a time each).
fn rebuilding() -> &'static Mutex<HashSet<String>> {
    static R: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    R.get_or_init(Default::default)
}
const UNIVERSE_TTL: Duration = Duration::from_secs(600);
/// How long an old library may still be served while a new one is built behind it.
const UNIVERSE_KEEP: Duration = Duration::from_secs(6 * 3600);

/// Every playable movie and show with a poster, rebuilt every ten minutes (per database, so tests
/// with their own databases don't share one). Building it reads the whole library (1.5 s on a
/// large one), so once there is one, an old one is served while a new one is built in the
/// background: only the very first request waits.
pub async fn universe(pool: &PgPool) -> Result<Arc<Universe>, ApiError> {
    let key = pool
        .connect_options()
        .get_database()
        .unwrap_or("")
        .to_string();
    let kept = cache().lock().unwrap().get(&key).cloned();
    if let Some((at, u)) = kept {
        if at.elapsed() < UNIVERSE_TTL {
            return Ok(u);
        }
        if at.elapsed() < UNIVERSE_KEEP {
            if rebuilding().lock().unwrap().insert(key.clone()) {
                let pool = pool.clone();
                tokio::spawn(async move {
                    match build_universe(&pool).await {
                        Ok(u) => {
                            cache()
                                .lock()
                                .unwrap()
                                .insert(key.clone(), (Instant::now(), Arc::new(u)));
                        }
                        Err(e) => {
                            tracing::warn!("recommendations: rebuilding the library: {}", e.message)
                        }
                    }
                    rebuilding().lock().unwrap().remove(&key);
                });
            }
            return Ok(u);
        }
    }
    let u = Arc::new(build_universe(pool).await?);
    cache()
        .lock()
        .unwrap()
        .insert(key, (Instant::now(), u.clone()));
    Ok(u)
}

/// Builds the library once at start-up, so the first Home after a restart doesn't wait for it.
pub fn warm(pool: PgPool) {
    tokio::spawn(async move {
        if let Err(e) = universe(&pool).await {
            tracing::warn!("recommendations: warming the library: {}", e.message);
        }
    });
}

/// Drop the cached library (after a test adds titles, say).
pub fn forget_universe() {
    cache().lock().unwrap().clear();
}

pub type UniverseRow = (
    i64,
    String,
    Option<i64>,
    Option<i64>,
    Option<i32>,
    Value,
    Option<f64>,
    Option<i64>,
    bool,
    DateTime<Utc>,
    Value,
    Option<i32>,
    Option<String>,
    Option<String>,
    // TMDB keywords and the title's name, for seasonal titles.
    Value,
    String,
);

/// The year that says how fresh a title is: a show's latest episode (South Park is still new),
/// else its release year.
pub fn fresh_year(
    show: bool,
    year: Option<i32>,
    last_air: Option<&str>,
    release: Option<&str>,
) -> Option<i32> {
    let y = |d: Option<&str>| d.and_then(|d| d.get(..4)?.parse::<i32>().ok());
    if show {
        y(last_air).or(year).or(y(release))
    } else {
        year.or(y(release))
    }
}

/// One title as the ranking sees it, from its row.
pub fn item_from_row(r: UniverseRow, watchers: u32, now: DateTime<Utc>) -> Item {
    let (
        id,
        kind,
        tmdb,
        library,
        age,
        genres,
        rating,
        runtime,
        backdrop,
        added,
        related,
        year,
        last_air,
        release,
        keywords,
        name,
    ) = r;
    let names: Vec<String> = serde_json::from_value(genres).unwrap_or_default();
    let show = kind == "show";
    let keywords: Vec<String> = serde_json::from_value(keywords).unwrap_or_default();
    let seasons = crate::seasons::seasons_of(&keywords, &names, &name);
    Item {
        id,
        show,
        tmdb,
        library,
        age,
        genres: genre_bits(&names),
        rating: rating.map(|r| r as f32).filter(|r| *r > 0.0),
        runtime_min: runtime
            .filter(|_| !show)
            .map(|ms| (ms / 60_000) as i32)
            .filter(|m| *m > 0),
        backdrop,
        added_days: ((now - added).num_hours() as f32 / 24.0).max(0.0),
        related: related
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default(),
        watchers,
        refs: 0,
        year: fresh_year(show, year, last_air.as_deref(), release.as_deref()),
        seasons,
    }
}

async fn build_universe(pool: &PgPool) -> Result<Universe, ApiError> {
    let rows: Vec<UniverseRow> = sqlx::query_as(&format!(
        "SELECT t.id, t.kind, t.tmdb_id, t.library_id, tachyon_rating_age(t.metadata->>'contentRating'),
                coalesce(t.metadata->'genres', '[]'::jsonb),
                CASE WHEN t.metadata->>'rating' ~ '^[0-9]+(\\.[0-9]+)?$' THEN (t.metadata->>'rating')::float8 END,
                CASE WHEN t.metadata->>'runtimeMs' ~ '^[0-9]+$' THEN (t.metadata->>'runtimeMs')::bigint END,
                coalesce(t.metadata->>'backdrop', '') <> '',
                t.added_at,
                coalesce(t.metadata->'similar', '[]'::jsonb) || coalesce(t.metadata->'recommendations', '[]'::jsonb),
                t.year, t.metadata->>'lastAirDate', t.metadata->>'releaseDate',
                CASE WHEN jsonb_typeof(t.metadata->'keywords') = 'array' THEN t.metadata->'keywords' ELSE '[]'::jsonb END,
                t.name
         FROM titles t
         WHERE t.kind IN ('movie', 'show') AND {PLAYABLE} AND coalesce(t.metadata->>'poster', '') <> ''"
    ))
    .fetch_all(pool)
    .await?;
    let watchers: HashMap<i64, i64> = sqlx::query_as::<_, (i64, i64)>(
        "SELECT coalesce(sh.id, t.id), count(DISTINCT w.profile_id)
         FROM watch_state w JOIN titles t ON t.id = w.title_id
         LEFT JOIN titles se ON t.kind = 'episode' AND se.id = t.parent_id
         LEFT JOIN titles sh ON sh.id = se.parent_id
         WHERE (w.played OR w.position_ms > 0) AND t.kind IN ('movie', 'episode')
         GROUP BY 1",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect();
    // what each profile watched (show or movie), most recent first, for "also watched"
    let history: Vec<(i64, Vec<i64>)> = sqlx::query_as(
        "SELECT profile_id, array_agg(root ORDER BY last DESC) FROM (
             SELECT w.profile_id, coalesce(sh.id, t.id) AS root, max(w.last_played) AS last
             FROM watch_state w JOIN titles t ON t.id = w.title_id
             LEFT JOIN titles se ON t.kind = 'episode' AND se.id = t.parent_id
             LEFT JOIN titles sh ON sh.id = se.parent_id
             WHERE (w.played OR w.position_ms > 0) AND t.kind IN ('movie', 'episode')
             GROUP BY 1, 2) x
         GROUP BY 1",
    )
    .fetch_all(pool)
    .await?;
    let history: Vec<Vec<i64>> = history.into_iter().map(|(_, v)| v).collect();
    let now = Utc::now();
    let items = rows
        .into_iter()
        .map(|r| {
            let w = watchers.get(&r.0).copied().unwrap_or(0) as u32;
            item_from_row(r, w, now)
        })
        .collect();
    Ok(Universe::new(items).with_cowatch(&history))
}

// ---------- what a profile has told us ----------

/// One profile's taste and history, as the ranking sees it.
#[derive(Debug, Clone, Default)]
pub struct Signals {
    pub love_genres: u32,
    pub avoid_genres: u32,
    /// Title id → weight: positive seeds pull similar titles up, negative ones push them down.
    pub seeds: Vec<(i64, f32)>,
    /// Watched, dismissed or rated low: never suggested (a heart or a high rating isn't one).
    pub exclude: HashSet<i64>,
    /// Seeds they hearted or rated well (the rest are what they watched): "loved" vs "watched".
    pub loved: HashSet<i64>,
    /// Grown-ups only (Settings): children's titles neither count nor get suggested.
    pub no_kids: bool,
    /// What the apps showed this profile and what it did with it (`impressions`).
    pub exposure: HashMap<i64, Exposure>,
    /// Per genre: how much more (or less) this profile watches it at this time of day than
    /// usual (`daypart_lift`). Empty: no time of day known, or too little to go on.
    pub daypart: Vec<f32>,
    /// Watched on other services and not in the library (`history_import`): (show, TMDB id,
    /// title, weight), strongest first. They seed the "to request" rows.
    pub outside: Vec<(bool, i64, String, f32)>,
    /// Everything watched on other services, by (show, TMDB id): never suggested to request.
    pub outside_seen: HashSet<(bool, i64)>,
    /// Today's date for seasonal titles (`seasons`); `None` is the real date.
    pub today: Option<chrono::NaiveDate>,
}

impl Signals {
    /// Today's date for seasonal titles.
    pub fn today(&self) -> chrono::NaiveDate {
        self.today
            .unwrap_or_else(|| crate::seasons::season_today(Utc::now()))
    }
}

/// Morning (5-12), afternoon (12-17), evening (17-22) and late night (22-5).
pub fn daypart(hour: u32) -> usize {
    match hour % 24 {
        5..=11 => 0,
        12..=16 => 1,
        17..=21 => 2,
        _ => 3,
    }
}

/// Plays in a time of day before it says anything.
const DAYPART_MIN: usize = 12;

/// What this profile watches at this time of day, by genre, against what it watches overall:
/// cartoons in the morning, horror late at night. `plays` is (show or movie, local hour) for
/// each thing played; the answer is a lift per genre (share now minus share overall, times 2),
/// or nothing when this time of day has fewer than `DAYPART_MIN` plays.
pub fn daypart_lift(u: &Universe, plays: &[(i64, u32)], now_hour: u32) -> Vec<f32> {
    let now = daypart(now_hour);
    let (mut all, mut here) = ([0f32; 32], [0f32; 32]);
    let (mut n_all, mut n_here) = (0usize, 0usize);
    for &(id, hour) in plays {
        let Some(it) = u.get(id) else { continue };
        let at_now = daypart(hour) == now;
        n_all += 1;
        if at_now {
            n_here += 1;
        }
        for g in 0..GENRES.len() {
            if it.genres & (1 << g) != 0 {
                all[g] += 1.0;
                if at_now {
                    here[g] += 1.0;
                }
            }
        }
    }
    if n_here < DAYPART_MIN || n_all == 0 {
        return vec![];
    }
    (0..GENRES.len())
        .map(|g| 2.0 * (here[g] / n_here as f32 - all[g] / n_all as f32))
        .collect()
}

/// `daypart_lift` for a profile, from its plays of the last year in the app's time zone.
pub async fn with_daypart(
    pool: &PgPool,
    u: &Universe,
    sig: &mut Signals,
    profile: ProfileId,
    tz_offset: Option<i32>,
) -> Result<(), ApiError> {
    let Some(tz) = tz_offset else { return Ok(()) };
    let plays: Vec<(i64, i32)> = sqlx::query_as(
        "SELECT coalesce(sh.id, t.id), extract(hour FROM w.last_played + make_interval(mins => $2))::int
         FROM watch_state w JOIN titles t ON t.id = w.title_id
         LEFT JOIN titles se ON t.kind = 'episode' AND se.id = t.parent_id
         LEFT JOIN titles sh ON sh.id = se.parent_id
         WHERE w.profile_id = $1 AND t.kind IN ('movie', 'episode') AND (w.played OR w.position_ms > 0)
           AND w.last_played > now() - interval '365 days'",
    )
    .bind(profile.0)
    .bind(tz)
    .fetch_all(pool)
    .await?;
    let plays: Vec<(i64, u32)> = plays
        .into_iter()
        .map(|(id, h)| (id, h.rem_euclid(24) as u32))
        .collect();
    let now_hour = (Utc::now() + chrono::Duration::minutes(i64::from(tz))).hour();
    sig.daypart = daypart_lift(u, &plays, now_hour);
    Ok(())
}

/// One title's showings to a profile: how much it has been shown (weighted by place in the row,
/// fading over weeks), whether it was ever opened, and how long it held focus or the mouse.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Exposure {
    pub seen: f32,
    pub opened: bool,
    pub focus_ms: i64,
}

impl Exposure {
    /// How the showings move a title's score. Shown over and over and never opened: down, more
    /// with every showing but slowly (log), at most 2.5, and fading back over a few weeks (the
    /// `seen` figure fades). Hovered or focused for a while without opening: a little up: they
    /// looked. Opened: nothing here (opening is its own signal).
    pub fn adjust(&self) -> f32 {
        if self.opened {
            return 0.0;
        }
        let fatigue = if self.seen >= 1.5 {
            -(0.9 * self.seen.ln()).min(2.5)
        } else {
            0.0
        };
        let interest = match self.focus_ms {
            2500.. => 0.35,
            1200.. => 0.15,
            _ => 0.0,
        };
        fatigue + interest
    }
}

impl Signals {
    pub fn is_empty(&self) -> bool {
        self.love_genres == 0 && self.seeds.iter().all(|s| s.1 <= 0.0)
    }
}

/// How much a watch counts by how long ago it was (days): fully this season, a fifth after two years.
pub fn recency(days: i64) -> f32 {
    match days {
        ..=60 => 1.0,
        61..=180 => 0.7,
        181..=365 => 0.45,
        366..=730 => 0.25,
        _ => 0.15,
    }
}

/// How much watching a title says about liking it. `played` episodes (or the movie finished),
/// `touched` episodes started, the furthest a lone start got, and whether it has gone quiet.
pub fn engagement(show: bool, played: i64, touched: i64, max_position_ms: i64, quiet: bool) -> f32 {
    // how much time it got: a show watched for 190 episodes says far more than one film
    if show {
        match played {
            p if p >= 1 => (0.8 + 0.7 * (1.0 + p as f32).ln()).min(5.0),
            _ if touched > 0 && quiet && max_position_ms < 10 * 60_000 => -0.6,
            _ => 0.3,
        }
    } else if played > 0 {
        1.5
    } else if max_position_ms >= 30 * 60_000 {
        0.8
    } else if quiet && max_position_ms < 10 * 60_000 {
        -0.8
    } else {
        0.3
    }
}

/// What a profile told us and did, as stored: its taste settings, hearts and ratings, what it
/// watched, and what it opened or dismissed in the last 90 days (the input to `signals_from`).
pub struct SignalInputs {
    pub taste: Option<(Vec<String>, Vec<String>)>,
    pub marks: Vec<Mark>,
    pub watched: Vec<Watched>,
    pub events: Vec<(i64, String, i64)>,
}

pub async fn signal_inputs(pool: &PgPool, profile: ProfileId) -> Result<SignalInputs, ApiError> {
    let taste = sqlx::query_as::<_, (Vec<String>, Vec<String>)>(
        "SELECT genres_love, genres_avoid FROM taste_profiles WHERE profile_id = $1",
    )
    .bind(profile.0)
    .fetch_optional(pool)
    .await?;
    // The heart and 1-10 ratings: a show or movie marked directly is a seed (suggested again unless rated low or watched);
    // marked episodes and seasons count, more gently, for their show.
    let marks = sqlx::query_as::<_, Mark>(
        "WITH marks AS (
             SELECT title_id, true AS fav, NULL::smallint AS rating FROM user_favorites WHERE profile_id = $1
             UNION ALL SELECT title_id, false, rating FROM user_ratings WHERE profile_id = $1)
         SELECT CASE t.kind WHEN 'episode' THEN se.parent_id WHEN 'season' THEN t.parent_id ELSE t.id END,
                t.kind IN ('movie', 'show'), m.fav, m.rating
         FROM marks m JOIN titles t ON t.id = m.title_id
         LEFT JOIN titles se ON t.kind = 'episode' AND se.id = t.parent_id",
    )
    .bind(profile.0)
    .fetch_all(pool)
    .await?;
    let watched: Vec<Watched> = sqlx::query_as(
        "SELECT coalesce(sh.id, t.id) AS root, bool_or(t.kind = 'episode'),
                count(*) FILTER (WHERE w.played), count(*) FILTER (WHERE w.position_ms > 0 OR w.played),
                coalesce(max(w.position_ms), 0), max(w.last_played)
         FROM watch_state w JOIN titles t ON t.id = w.title_id
         LEFT JOIN titles se ON t.kind = 'episode' AND se.id = t.parent_id
         LEFT JOIN titles sh ON sh.id = se.parent_id
         WHERE w.profile_id = $1 AND t.kind IN ('movie', 'episode')
         GROUP BY 1",
    )
    .bind(profile.0)
    .fetch_all(pool)
    .await?;
    let events = sqlx::query_as::<_, (i64, String, i64)>(
        "SELECT title_id, kind, count(*) FROM title_events WHERE profile_id = $1 AND at > now() - interval '90 days' GROUP BY 1, 2",
    )
    .bind(profile.0)
    .fetch_all(pool)
    .await?;
    Ok(SignalInputs {
        taste,
        marks,
        watched,
        events,
    })
}

pub async fn signals(pool: &PgPool, profile: ProfileId) -> Result<Signals, ApiError> {
    let i = signal_inputs(pool, profile).await?;
    let mut s = signals_from(i.taste, &i.marks, &i.watched, &i.events, Utc::now());
    // what the apps showed and what happened, faded to now
    let shown = sqlx::query_as::<_, (i64, f32, bool, i64)>(
        "SELECT title_id, (exposure * exp(-extract(epoch FROM now() - last_shown) / $2))::real, opened > 0, focus_ms
           FROM title_impressions WHERE profile_id = $1 AND last_shown > now() - interval '120 days'",
    )
    .bind(profile.0)
    .bind(crate::impressions::FADE_SECS)
    .fetch_all(pool)
    .await?;
    s.exposure = shown
        .into_iter()
        .map(|(id, seen, opened, focus_ms)| {
            (
                id,
                Exposure {
                    seen,
                    opened,
                    focus_ms,
                },
            )
        })
        .collect();
    s.no_kids = sqlx::query_scalar::<_, bool>("SELECT no_kids FROM profiles WHERE id = $1")
        .bind(profile.0)
        .fetch_optional(pool)
        .await?
        .unwrap_or(false);
    crate::history_import::apply(pool, profile.0, &mut s).await?;
    Ok(s)
}

/// A heart or rating: (show or movie it counts for, marked directly, hearted, rating).
pub type Mark = (i64, bool, bool, Option<i16>);
/// Watching: (show or movie, is a show, episodes played, started, furthest, last watched).
pub type Watched = (i64, bool, i64, i64, i64, Option<DateTime<Utc>>);

/// A profile's signals from what it told us and did (pure, so real data can be replayed).
pub fn signals_from(
    taste: Option<(Vec<String>, Vec<String>)>,
    marks: &[Mark],
    watched: &[Watched],
    events: &[(i64, String, i64)],
    now: DateTime<Utc>,
) -> Signals {
    let mut s = Signals::default();
    if let Some((love, avoid)) = taste {
        for g in love.iter().filter_map(|g| genre_index(g)) {
            s.love_genres |= 1 << g;
        }
        for g in avoid.iter().filter_map(|g| genre_index(g)) {
            s.avoid_genres |= 1 << g;
        }
    }
    let mut weights: HashMap<i64, f32> = HashMap::new();
    for &(root, direct, fav, rating) in marks {
        // 10 → +3, 8 → +1.7, 5 → about nothing, 2 → -2.3.
        let w = if fav {
            3.0
        } else {
            rating.map(|r| (r as f32 - 5.5) / 1.5).unwrap_or(0.0)
        };
        let liked = fav || rating.is_some_and(|r| r >= 8);
        if direct && liked {
            s.loved.insert(root);
        }
        if direct {
            *weights.entry(root).or_default() += w;
            // A title you hearted or rated well stays where you can find it again (watching it
            // still takes it off); one you rated low is never suggested.
            if !liked {
                s.exclude.insert(root);
            }
        } else {
            *weights.entry(root).or_default() += w / 6.0;
        }
    }
    for &(root, show, played, touched, max_pos, last) in watched {
        let quiet = last.is_none_or(|l| now - l > chrono::Duration::days(3));
        // what they watch now says more than a film someone played on their account years ago
        let age = last.map_or(10_000, |l| (now - l).num_days());
        *weights.entry(root).or_default() +=
            engagement(show, played, touched, max_pos, quiet) * recency(age);
        s.exclude.insert(root);
    }
    for (id, kind, n) in events {
        match kind.as_str() {
            "dismiss" => {
                *weights.entry(*id).or_default() -= 2.0;
                s.exclude.insert(*id);
            }
            // Opening a title page is a small sign of interest; it doesn't make a title "seen".
            "view" | "open" => *weights.entry(*id).or_default() += (0.15 * *n as f32).min(0.5),
            _ => {}
        }
    }
    s.seeds = weights
        .into_iter()
        .filter(|(_, w)| w.abs() >= 0.1)
        .collect();
    s.seeds
        .sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    s
}

// ---------- ranking ----------

/// A suggestion, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Scored {
    pub id: i64,
    pub score: f32,
    /// The seed that pulled it up most, if any.
    pub because: Option<i64>,
}

/// Noise in [0, 1) from a title and the day's seed: the same all day, different tomorrow.
pub(crate) fn noise(id: i64, seed: u64) -> f32 {
    let mut x = (id as u64) ^ seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    x ^= x >> 33;
    (x >> 40) as f32 / (1u64 << 24) as f32
}

/// Made for children: rated for young children and animated or family, or unrated and family.
/// (TV-G alone isn't enough: plenty of documentaries and cooking shows are TV-G.)
pub fn for_children(it: &Item) -> bool {
    let bit = |id: &str| genre_index(id).map_or(0, |g| 1u32 << g);
    match it.age {
        // TV-Y, TV-Y7, TV-G, G cartoons and family titles (Danger Mouse, Mickey Mouse Clubhouse)
        Some(a) if a <= 7 => it.genres & (bit("family") | bit("animation")) != 0,
        // a PG cartoon (Futurama, King of the Hill) or "family" sitcom (Frasier) is for grown-ups;
        // a PG animated family film (Despicable Me) isn't
        Some(8) => !it.show && it.genres & bit("family") != 0 && it.genres & bit("animation") != 0,
        None => it.genres & bit("family") != 0 && it.genres & bit("animation") != 0,
        _ => false,
    }
}

/// Who a profile watches as: the weight of its children's seeds and of its grown-up ones.
pub fn audience(u: &Universe, sig: &Signals) -> (f32, f32) {
    let (mut young, mut grown) = (0f32, 0f32);
    if sig.no_kids {
        return (0.0, 1.0);
    }
    for &(id, w) in sig.seeds.iter().filter(|s| s.1 > 0.0) {
        match u.get(id) {
            Some(it) if for_children(it) => young += w,
            Some(it) if it.age.is_some_and(|a| a >= 13) => grown += w,
            _ => {}
        }
    }
    (young, grown)
}

/// Children's titles are for this profile's billboard, Top picks and genre rows only when its
/// taste is mostly children's (or it loves family titles). A family sharing one profile gets them
/// in a row of their own instead ("For the kids").
pub fn kid_majority(u: &Universe, sig: &Signals) -> bool {
    let (young, grown) = audience(u, sig);
    let family_bit = genre_index("family").map_or(0, |g| 1u32 << g);
    // ticking "family" at sign-up (for the kids, often) tips it only when it's close
    young > 2.0 * grown || (sig.love_genres & family_bit != 0 && young > grown)
}

/// How old what a profile watches usually is (years, weighted by how much each counts), so
/// someone who watches old sitcoms still gets them.
pub fn usual_age(u: &Universe, sig: &Signals, this_year: i32) -> f32 {
    let (mut sum, mut w_all) = (0f32, 0f32);
    for &(id, w) in sig.seeds.iter().filter(|s| s.1 > 0.0) {
        if sig.no_kids && u.get(id).is_some_and(for_children) {
            continue;
        }
        if let Some(y) = u.get(id).and_then(|it| it.year) {
            sum += w * (this_year - y).clamp(0, 60) as f32;
            w_all += w;
        }
    }
    if w_all > 0.0 {
        sum / w_all
    } else {
        8.0
    }
}

/// How much a title's age counts (YouTube found people prefer fresh videos; it's the same here):
/// new things get a lift; something much older than what the profile usually watches needs a
/// strong reason to show up (a few still do, from how similar they are).
pub fn release_age(year: Option<i32>, this_year: i32, usual: f32) -> f32 {
    let Some(age) = year.map(|y| (this_year - y).max(0) as f32) else {
        return 0.0;
    };
    let fresh = if age <= 3.0 {
        0.5
    } else if age <= 8.0 {
        0.2
    } else {
        0.0
    };
    let excess = age - (usual + 10.0);
    fresh
        - if excess > 0.0 {
            (excess / 6.0).min(4.0)
        } else {
            0.0
        }
}

/// How much Top picks lean toward the mix of what they watch, over raw score.
pub const CALIBRATION: f32 = 0.8;

/// Genre proportions of what the profile watches (each seed shares its weight over its genres).
fn genre_mix(u: &Universe, sig: &Signals) -> Vec<f32> {
    let mut p = vec![0f32; GENRES.len()];
    // the grown-ups' mix, unless the profile is mostly children's
    let with_kids = kid_majority(u, sig);
    for &(id, w) in sig.seeds.iter().filter(|s| s.1 > 0.0) {
        let Some(it) = u.get(id) else { continue };
        if !with_kids && for_children(it) {
            continue;
        }
        let bits: Vec<usize> = (0..GENRES.len())
            .filter(|g| it.genres & (1 << g) != 0)
            .collect();
        for &g in &bits {
            p[g] += w / bits.len() as f32;
        }
    }
    let total: f32 = p.iter().sum();
    if total > 0.0 {
        p.iter_mut().for_each(|x| *x /= total);
    }
    p
}

/// Calibrated recommendations (Steck, Netflix, RecSys 2018): someone who watches 70% comedy and
/// 30% drama gets about that mix, not twenty cartoons because their biggest interest crowds the
/// rest out. Greedy: each pick maximises (1-λ)·score − λ·KL(watched mix ‖ list mix).
pub fn calibrate(
    u: &Universe,
    sig: &Signals,
    ranked: &[Scored],
    n: usize,
    lambda: f32,
) -> Vec<i64> {
    let p = genre_mix(u, sig);
    let pool: Vec<&Scored> = ranked.iter().take(n * 6).collect();
    if pool.is_empty() || p.iter().all(|x| *x == 0.0) {
        return ranked.iter().take(n).map(|s| s.id).collect();
    }
    let (lo, hi) = pool.iter().fold((f32::MAX, f32::MIN), |(a, b), s| {
        (a.min(s.score), b.max(s.score))
    });
    let norm = |s: f32| if hi > lo { (s - lo) / (hi - lo) } else { 1.0 };
    let genres_of = |id: i64| -> Vec<usize> {
        u.get(id)
            .map(|it| {
                (0..GENRES.len())
                    .filter(|g| it.genres & (1 << g) != 0)
                    .collect()
            })
            .unwrap_or_default()
    };
    let kl = |q: &[f32], count: f32| -> f32 {
        // q̃ = (1-α)·q + α·p keeps it finite
        p.iter()
            .zip(q)
            .filter(|(pg, _)| **pg > 0.0)
            .map(|(pg, qg)| {
                let qq = 0.99 * (qg / count.max(1.0)) + 0.01 * pg;
                pg * (pg / qq).ln()
            })
            .sum()
    };
    let mut chosen: Vec<i64> = vec![];
    let mut q = vec![0f32; GENRES.len()];
    let mut score_sum = 0f32;
    let mut left: Vec<&Scored> = pool;
    while chosen.len() < n && !left.is_empty() {
        let mut best: Option<(usize, f32, Vec<usize>)> = None;
        for (i, s) in left.iter().enumerate() {
            let gs = genres_of(s.id);
            let mut q2 = q.clone();
            for &g in &gs {
                q2[g] += 1.0 / gs.len() as f32;
            }
            let v = (1.0 - lambda) * (score_sum + norm(s.score))
                - lambda * kl(&q2, chosen.len() as f32 + 1.0);
            if best.as_ref().is_none_or(|b| v > b.1) {
                best = Some((i, v, gs));
            }
        }
        let (i, _, gs) = best.unwrap();
        let s = left.remove(i);
        score_sum += norm(s.score);
        for &g in &gs {
            q[g] += 1.0 / gs.len() as f32;
        }
        chosen.push(s.id);
    }
    chosen
}

/// Every allowed, unwatched title, best first.
pub fn rank(
    u: &Universe,
    sig: &Signals,
    allowed: &dyn Fn(&Item) -> bool,
    seed: u64,
) -> Vec<Scored> {
    // Who the profile watches as: a profile whose seeds are grown-up (South Park, ted) isn't
    // shown children's shows just because TMDB lists a cartoon as "similar", unless it loves
    // family titles or watches children's things too (a parent watching with a child).
    let (young, grown) = audience(u, sig);
    let family_bit = genre_index("family").map_or(0, |g| 1u32 << g);
    let loves_family = sig.love_genres & family_bit != 0;
    // mostly grown-up (or grown-ups only): children's titles aren't suggested at all
    let grown_up = sig.no_kids || (grown > 0.0 && grown >= 3.0 * young && !loves_family);
    // not mostly children's (a family sharing a profile): children's titles come only from
    // children's seeds ("Because you watched Peppa Pig"), never from South Park, and grown-up
    // animation doesn't make every cartoon look like a match
    let mostly_grown = !kid_majority(u, sig);
    let this_year = Utc::now().year();
    let usual = usual_age(u, sig, this_year);
    let today = sig.today();
    // How much each seed pulls up each related title, and the strongest pull.
    let mut pull: HashMap<usize, (f32, Option<(f32, i64)>)> = HashMap::new();
    let mut affinity = [0f32; 32];
    for (i, _) in GENRES.iter().enumerate() {
        if sig.love_genres & (1 << i) != 0 {
            affinity[i] += 2.0;
        }
        if sig.avoid_genres & (1 << i) != 0 {
            affinity[i] -= 3.0;
        }
    }
    // children's titles are matched on what the children watch (Peppa Pig), not on the
    // grown-ups' animation (South Park)
    let mut kid_affinity = affinity;
    for &(id, w) in &sig.seeds {
        let Some(seed_item) = u.get(id) else { continue };
        let kid_seed = for_children(seed_item);
        if sig.no_kids && kid_seed {
            continue;
        }
        // an old Christmas watch doesn't keep pulling Christmas things up in January
        if crate::seasons::out_of_season(seed_item.seasons, today) {
            continue;
        }
        for i in 0..GENRES.len() {
            if seed_item.genres & (1 << i) != 0 {
                if !mostly_grown || !kid_seed {
                    affinity[i] += 0.4 * w;
                }
                if !mostly_grown || kid_seed {
                    kid_affinity[i] += 0.4 * w;
                }
            }
        }
        // TMDB's "similar" and "recommended", then what people here watched alongside it
        // (a close co-watch pulls about as hard as a TMDB recommendation)
        let tmdb_related = u.related_of(seed_item).map(|j| (j, 1.0));
        let here = u
            .also_watched(id)
            .iter()
            .map(|&(j, s)| (j, (2.0 * s).min(1.2)));
        for (j, k) in tmdb_related.chain(here) {
            if mostly_grown && !kid_seed && for_children(&u.items[j]) {
                continue;
            }
            let wk = w * k;
            let e = pull.entry(j).or_insert((0.0, None));
            e.0 += wk;
            if wk > 0.0 && e.1.is_none_or(|(bw, _)| wk > bw) {
                e.1 = Some((wk, id));
            }
        }
    }
    let personal = !sig.is_empty();
    let jitter = if personal { 1.0 } else { 4.0 };
    let mut out: Vec<Scored> = u
        .items
        .iter()
        .enumerate()
        // children's titles aren't suggested to grown-up taste at all (Search still finds them)
        .filter(|(_, it)| {
            !sig.exclude.contains(&it.id) && allowed(it) && !(grown_up && for_children(it))
        })
        .map(|(i, it)| {
            let (sim, because) = pull.get(&i).copied().unwrap_or((0.0, None));
            let bits: Vec<usize> = (0..GENRES.len())
                .filter(|g| it.genres & (1 << g) != 0)
                .collect();
            let kid = for_children(it);
            let aff = if mostly_grown && kid {
                &kid_affinity
            } else {
                &affinity
            };
            let genre = if bits.is_empty() {
                0.0
            } else {
                bits.iter().map(|&g| aff[g]).sum::<f32>() / (bits.len() as f32).sqrt()
            };
            let off_audience = if mostly_grown && kid { 4.0 } else { 0.0 };
            // what they tend to watch at this time of day
            let now = if sig.daypart.is_empty() || bits.is_empty() {
                0.0
            } else {
                bits.iter().map(|&g| sig.daypart[g]).sum::<f32>() / (bits.len() as f32).sqrt()
            };
            let avoid = if it.genres & sig.avoid_genres != 0 {
                4.0
            } else {
                0.0
            };
            let quality = match it.rating {
                Some(r) => ((r - 6.5) * 0.5).clamp(-1.5, 1.5),
                None => -0.3,
            };
            let fresh = if it.added_days < 30.0 { 0.3 } else { 0.0 };
            let known =
                ((it.refs as f32).ln_1p() * 0.15).min(0.6) + (it.watchers as f32 * 0.2).min(0.6);
            // what the apps showed and what happened: passed over again and again sinks, a long
            // look rises a little, and something never shown gets a small chance to be seen
            let shown = match sig.exposure.get(&it.id) {
                Some(e) => e.adjust(),
                None if personal => 0.1,
                None => 0.0,
            };
            let season = if crate::seasons::on_now(it.seasons, today) {
                crate::seasons::BOOST
            } else {
                0.0
            };
            let score = 2.2 * sim.min(6.0) + genre - avoid - off_audience
                + release_age(it.year, this_year, usual)
                + quality
                + fresh
                + known
                + shown
                + season
                + now
                + jitter * noise(it.id, seed);
            Scored {
                id: it.id,
                score,
                because: because.map(|b| b.1),
            }
        })
        .collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.id.cmp(&b.id)));
    out
}

// ---------- the page ----------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverItem {
    #[serde(flatten)]
    pub card: TitleCard,
    /// Why it's here, for the line under the card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverPick {
    #[serde(flatten)]
    pub card: TitleCard,
    pub reason: String,
    pub overview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverRow {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    /// "poster" or "landscape".
    pub style: String,
    pub items: Vec<DiscoverItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Discover {
    /// Tonight's pick: the best suggestion with a backdrop (`?pick=n` for the nth, "Something else").
    pub pick: Option<DiscoverPick>,
    /// Genre chips, loved ones first.
    pub genres: Vec<GenreOption>,
    pub rows: Vec<DiscoverRow>,
    /// False while there is nothing to go on yet and the page is a shuffle.
    pub personalised: bool,
    /// Films and shows the library doesn't have, to request, each row placed after a library
    /// row (`discover_wanted`). Search only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub request_rows: Vec<crate::discover_wanted::RequestRow>,
}

/// Row plan: ids, the reason each carries, and the row's words.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanRow {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub landscape: bool,
    pub items: Vec<(i64, Option<String>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub pick: Option<(i64, String)>,
    pub rows: Vec<PlanRow>,
    pub personalised: bool,
}

const ROW: usize = 20;

/// "Because you loved X" for what they hearted or rated well, "Because you watched X" otherwise.
pub fn because_text(sig: &Signals, seed: i64, name: &str) -> String {
    if sig.loved.contains(&seed) {
        format!("Because you loved {name}")
    } else {
        format!("Because you watched {name}")
    }
}

/// Lay out the page from a ranking. `names` gives seed titles' names for the reasons.
pub fn plan(
    u: &Universe,
    sig: &Signals,
    ranked: &[Scored],
    names: &HashMap<i64, String>,
    pick: usize,
    genre: Option<usize>,
) -> Plan {
    let personal = !sig.is_empty();
    let reason_of = |s: &Scored| -> Option<String> {
        s.because
            .and_then(|b| names.get(&b).map(|n| because_text(sig, b, n)))
    };
    let item = |id: i64| u.get(id);
    let mut used: HashSet<i64> = HashSet::new();
    let mut rows = Vec::new();

    // A genre chip narrows the whole page to that genre.
    let ranked: Vec<&Scored> = match genre {
        Some(g) => ranked
            .iter()
            .filter(|s| item(s.id).is_some_and(|it| it.genres & (1 << g) != 0))
            .collect(),
        None => ranked.iter().collect(),
    };

    // the pick is something new: a title they hearted is in the rows, not the billboard
    let with_backdrop: Vec<&&Scored> = ranked
        .iter()
        .filter(|s| item(s.id).is_some_and(|it| it.backdrop) && !sig.loved.contains(&s.id))
        .collect();
    let pick = (!with_backdrop.is_empty())
        .then(|| with_backdrop[pick % with_backdrop.len()])
        .map(|s| {
            used.insert(s.id);
            let reason = reason_of(s).unwrap_or_else(|| {
                let g = item(s.id).and_then(|it| {
                    (0..GENRES.len()).find(|g| it.genres & sig.love_genres & (1 << g) != 0)
                });
                match g {
                    Some(g) => format!("Because you love {}", GENRES[g].1.to_lowercase()),
                    None if personal => "Picked for you".to_string(),
                    None => "Picked at random from your library".to_string(),
                }
            });
            (s.id, reason)
        });

    let take = |filter: &dyn Fn(&Scored, &Item) -> bool,
                used: &mut HashSet<i64>,
                reasons: bool|
     -> Vec<(i64, Option<String>)> {
        let mut out = Vec::new();
        for s in &ranked {
            if out.len() >= ROW {
                break;
            }
            let Some(it) = item(s.id) else { continue };
            if used.contains(&s.id) || !filter(s, it) {
                continue;
            }
            out.push((s.id, if reasons { reason_of(s) } else { None }));
        }
        for (id, _) in &out {
            used.insert(*id);
        }
        out
    };

    if genre.is_none() {
        // Because you liked X: the two strongest liked seeds with enough related titles.
        let mut seeds_done = 0;
        for &(seed, w) in &sig.seeds {
            if seeds_done == 2 || w < 1.0 {
                break;
            }
            let Some(name) = names.get(&seed) else {
                continue;
            };
            let items = take(&|s, _| s.because == Some(seed), &mut used, false);
            if items.len() >= 4 {
                rows.push(PlanRow {
                    id: format!("because:{seed}"),
                    title: because_text(sig, seed, name),
                    subtitle: None,
                    landscape: false,
                    items,
                });
                seeds_done += 1;
            } else {
                for (id, _) in items {
                    used.remove(&id);
                }
            }
        }
        // The best-loved genre, then a genre to try.
        let top_genre = (0..GENRES.len())
            .filter(|g| sig.love_genres & (1 << g) != 0)
            .min_by_key(|g| {
                ranked
                    .iter()
                    .take(200)
                    .filter(|s| item(s.id).is_some_and(|it| it.genres & (1 << g) == 0))
                    .count()
            });
        if let Some(g) = top_genre {
            let items = take(&|_, it| it.genres & (1 << g) != 0, &mut used, true);
            if items.len() >= 4 {
                rows.push(PlanRow {
                    id: format!("genre:{}", GENRES[g].0),
                    title: format!("{} you haven’t started", GENRES[g].1),
                    subtitle: Some(format!("You love {}", GENRES[g].1.to_lowercase())),
                    landscape: false,
                    items,
                });
            }
        }
    }
    let rated = take(
        &|_, it| it.backdrop && it.watchers == 0 && it.rating.is_some_and(|r| r >= 7.5),
        &mut used,
        true,
    );
    if rated.len() >= 4 {
        rows.push(PlanRow {
            id: "hidden".into(),
            title: "Hidden in your library".into(),
            subtitle: Some("Well reviewed, never played here".into()),
            landscape: true,
            items: rated,
        });
    }
    let short = take(
        &|_, it| !it.show && it.runtime_min.is_some_and(|m| m <= 120),
        &mut used,
        true,
    );
    if short.len() >= 4 {
        rows.push(PlanRow {
            id: "short".into(),
            title: "Under two hours tonight".into(),
            subtitle: Some("Movies that fit an evening".into()),
            landscape: false,
            items: short,
        });
    }
    if !personal && genre.is_none() {
        // A genre to try, chosen by the day's shuffle.
        if let Some(s) = ranked
            .iter()
            .find(|s| !used.contains(&s.id) && item(s.id).is_some_and(|it| it.genres != 0))
        {
            let bits = item(s.id).map(|it| it.genres).unwrap_or(0);
            let g = (0..GENRES.len())
                .find(|g| bits & (1 << g) != 0)
                .unwrap_or(0);
            let items = take(&|_, it| it.genres & (1 << g) != 0, &mut used, false);
            if items.len() >= 4 {
                rows.push(PlanRow {
                    id: format!("genre:{}", GENRES[g].0),
                    title: format!("Try some {}", GENRES[g].1.to_lowercase()),
                    subtitle: None,
                    landscape: false,
                    items,
                });
            }
        }
    }
    let more = take(&|_, _| true, &mut used, true);
    if !more.is_empty() {
        let title = match (genre, personal) {
            (Some(g), _) => GENRES[g].1.to_string(),
            (None, true) => "More for you".to_string(),
            (None, false) => "Something different".to_string(),
        };
        rows.push(PlanRow {
            id: "more".into(),
            title,
            subtitle: None,
            landscape: false,
            items: more,
        });
    }
    Plan {
        pick,
        rows,
        personalised: personal,
    }
}

// ---------- taste DTOs ----------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GenreOption {
    pub id: String,
    pub name: String,
    /// A backdrop from a well-liked title in it.
    pub art: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GenrePicks {
    #[serde(default)]
    pub love: Vec<String>,
    #[serde(default)]
    pub avoid: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Taste {
    /// Show the onboarding: this profile has neither finished nor skipped it.
    pub needs_onboarding: bool,
    pub onboarded: bool,
    pub skipped: bool,
    pub genres: GenrePicks,
    pub titles: Vec<TitleCard>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TasteUpdate {
    pub genres: Option<GenrePicks>,
    /// Loved titles: the whole set (replaces the previous one).
    pub titles: Option<Vec<String>>,
    /// Finished the onboarding.
    #[serde(default)]
    pub done: bool,
    /// "Skip for now".
    #[serde(default)]
    pub skip: bool,
}

#[derive(Debug, Deserialize)]
pub struct EventBody {
    #[serde(rename = "titleId")]
    pub title_id: String,
    pub kind: String,
    pub source: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct DiscoverQuery {
    /// "Something else": the nth pick.
    pub pick: Option<usize>,
    /// A genre chip (`comedy`).
    pub genre: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CandidatesQuery {
    /// show or movie.
    pub kind: Option<String>,
    pub q: Option<String>,
}

// ---------- handlers ----------

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/taste", get(get_taste).put(put_taste))
        .route("/taste/genres", get(genres))
        .route("/taste/titles", get(candidates))
        .route("/discover", get(discover))
        .route("/taste/events", post(event))
        .route("/titles/:id/not-interested", post(not_interested))
}

pub(crate) fn allowed_fn<'a>(q: &'a Q<'a>) -> impl Fn(&Item) -> bool + 'a {
    move |it: &Item| {
        q.allowed
            .as_ref()
            .is_none_or(|a| it.library.is_some_and(|l| a.contains(&l)))
            && q.max_age.is_none_or(|m| it.age.unwrap_or(99) <= m)
            && q.hidden.as_ref().is_none_or(|h| !h.ids.contains(&it.id))
    }
}

async fn taste_of(q: &Q<'_>, profile: ProfileId) -> Result<Taste, ApiError> {
    type TasteRow = (
        Option<DateTime<Utc>>,
        Option<DateTime<Utc>>,
        Vec<String>,
        Vec<String>,
    );
    let row: Option<TasteRow> =
        sqlx::query_as("SELECT onboarded_at, skipped_at, genres_love, genres_avoid FROM taste_profiles WHERE profile_id = $1")
            .bind(profile.0)
            .fetch_optional(q.pool)
            .await?;
    let ids: Vec<i64> = sqlx::query_scalar(
        "SELECT f.title_id FROM user_favorites f JOIN titles t ON t.id = f.title_id
         WHERE f.profile_id = $1 AND t.kind IN ('movie', 'show') ORDER BY f.created_at, f.title_id",
    )
    .bind(profile.0)
    .fetch_all(q.pool)
    .await?;
    let ids = q.visible(ids).await?;
    let titles = q.title_cards(&ids, profile).await?;
    let (onboarded, skipped, love, avoid) = match row {
        Some((o, s, l, a)) => (o.is_some(), s.is_some(), l, a),
        None => (false, false, vec![], vec![]),
    };
    Ok(Taste {
        needs_onboarding: !onboarded && !skipped,
        onboarded,
        skipped,
        genres: GenrePicks { love, avoid },
        titles,
    })
}

async fn get_taste(State(state): State<ApiState>, a: Authed) -> Result<Json<Taste>, ApiError> {
    let q = state.qa(&a).await?;
    Ok(Json(taste_of(&q, a.profile).await?))
}

async fn put_taste(
    State(state): State<ApiState>,
    a: Authed,
    Json(body): Json<TasteUpdate>,
) -> Result<Json<Taste>, ApiError> {
    let q = state.qa(&a).await?;
    let clean = |v: &[String]| -> Vec<String> {
        let mut out: Vec<String> = v
            .iter()
            .filter(|g| genre_index(g).is_some())
            .cloned()
            .collect();
        out.dedup();
        out
    };
    let mut tx = q.pool.begin().await?;
    sqlx::query("INSERT INTO taste_profiles (profile_id) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(a.profile.0)
        .execute(&mut *tx)
        .await?;
    if let Some(g) = &body.genres {
        let love = clean(&g.love);
        let avoid: Vec<String> = clean(&g.avoid)
            .into_iter()
            .filter(|x| !love.contains(x))
            .collect();
        sqlx::query("UPDATE taste_profiles SET genres_love = $2, genres_avoid = $3, updated_at = now() WHERE profile_id = $1")
            .bind(a.profile.0)
            .bind(&love)
            .bind(&avoid)
            .execute(&mut *tx)
            .await?;
    }
    if let Some(titles) = &body.titles {
        let ids: Vec<i64> = titles.iter().filter_map(|t| t.parse().ok()).collect();
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM titles WHERE id = ANY($1) AND kind IN ('movie', 'show')",
        )
        .bind(&ids)
        .fetch_all(&mut *tx)
        .await?;
        // The loved titles are the profile's hearted shows and movies.
        sqlx::query(
            "DELETE FROM user_favorites f USING titles t WHERE t.id = f.title_id AND t.kind IN ('movie', 'show')
               AND f.profile_id = $1 AND NOT (f.title_id = ANY($2))",
        )
        .bind(a.profile.0)
        .bind(&ids)
        .execute(&mut *tx)
        .await?;
        sqlx::query("INSERT INTO user_favorites (profile_id, title_id) SELECT $1, unnest($2::bigint[]) ON CONFLICT DO NOTHING")
            .bind(a.profile.0)
            .bind(&ids)
            .execute(&mut *tx)
            .await?;
    }
    if body.done {
        sqlx::query("UPDATE taste_profiles SET onboarded_at = coalesce(onboarded_at, now()), updated_at = now() WHERE profile_id = $1").bind(a.profile.0).execute(&mut *tx).await?;
    }
    if body.skip {
        sqlx::query("UPDATE taste_profiles SET skipped_at = coalesce(skipped_at, now()), updated_at = now() WHERE profile_id = $1").bind(a.profile.0).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(Json(taste_of(&q, a.profile).await?))
}

async fn genres(
    State(state): State<ApiState>,
    a: Authed,
) -> Result<Json<Vec<GenreOption>>, ApiError> {
    let q = state.qa(&a).await?;
    Ok(Json(genre_options(&q, &Signals::default()).await?))
}

/// The genre buckets that have titles, each with a backdrop from its best-known title.
async fn genre_options(q: &Q<'_>, sig: &Signals) -> Result<Vec<GenreOption>, ApiError> {
    let u = universe(q.pool).await?;
    let ok = allowed_fn(q);
    let mut best: Vec<Option<(f32, i64)>> = vec![None; GENRES.len()];
    let mut taken: HashSet<i64> = HashSet::new();
    let mut count = vec![0usize; GENRES.len()];
    for it in u.items.iter().filter(|it| ok(it)) {
        for (g, c) in count.iter_mut().enumerate() {
            if it.genres & (1 << g) != 0 {
                *c += 1;
            }
        }
    }
    // Each genre's art: its best-known title with a backdrop, not already another genre's.
    for (g, slot) in best.iter_mut().enumerate() {
        let mut cands: Vec<(f32, i64)> = u
            .items
            .iter()
            .filter(|it| it.backdrop && it.genres & (1 << g) != 0 && ok(it))
            .map(|it| {
                (
                    it.refs as f32 + it.watchers as f32 * 5.0 + it.rating.unwrap_or(5.0),
                    it.id,
                )
            })
            .collect();
        cands.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        *slot = cands.into_iter().find(|c| !taken.contains(&c.1));
        if let Some((_, id)) = *slot {
            taken.insert(id);
        }
    }
    let ids: Vec<i64> = best.iter().flatten().map(|b| b.1).collect();
    let art: HashMap<i64, Option<String>> = sqlx::query_as::<_, (i64, Option<String>)>(
        "SELECT id, metadata->>'backdrop' FROM titles WHERE id = ANY($1)",
    )
    .bind(&ids)
    .fetch_all(q.pool)
    .await?
    .into_iter()
    .collect();
    let kids = q.max_age.is_some_and(|m| m < 15);
    let mut out: Vec<(bool, usize, GenreOption)> = GENRES
        .iter()
        .enumerate()
        .filter(|(g, (id, _, _))| {
            count[*g] >= if kids { 3 } else { 1 } && !(kids && KIDS_HIDE.contains(id))
        })
        .map(|(g, (id, name, _))| {
            let art = best[g].and_then(|b| art.get(&b.1).cloned().flatten());
            let name = if kids {
                kids_name(id).unwrap_or(name)
            } else {
                name
            };
            (
                sig.love_genres & (1 << g) != 0,
                if kids {
                    KIDS_FIRST.iter().position(|k| k == id).unwrap_or(99)
                } else {
                    0
                },
                GenreOption {
                    id: id.to_string(),
                    name: name.to_string(),
                    art,
                },
            )
        })
        .collect();
    out.sort_by_key(|o| (!o.0, o.1));
    let out: Vec<(bool, GenreOption)> = out.into_iter().map(|o| (o.0, o.2)).collect();
    Ok(out.into_iter().map(|o| o.1).collect())
}

/// Titles to pick from in onboarding: the library's best-known, or a search.
async fn candidates(
    State(state): State<ApiState>,
    a: Authed,
    Query(cq): Query<CandidatesQuery>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let q = state.qa(&a).await?;
    let show = cq.kind.as_deref() != Some("movie");
    let ids: Vec<i64> = match cq.q.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(text) => {
            let hits = state.catalog.search(text, 60).await?;
            let want = if show { "show" } else { "movie" };
            let ids: Vec<i64> = hits.iter().map(|h| h.title.id.0).collect();
            sqlx::query_scalar("SELECT id FROM titles WHERE id = ANY($1) AND kind = $2 AND coalesce(metadata->>'poster', '') <> ''")
                .bind(&ids)
                .bind(want)
                .fetch_all(q.pool)
                .await
                .map(|found: Vec<i64>| ids.into_iter().filter(|i| found.contains(i)).take(36).collect())?
        }
        None => {
            let u = universe(q.pool).await?;
            let ok = allowed_fn(&q);
            let mut c: Vec<(f32, i64)> = u
                .items
                .iter()
                .filter(|it| it.show == show && it.backdrop && ok(it))
                .map(|it| {
                    (
                        (it.refs as f32).ln_1p() * 2.0
                            + it.watchers as f32 * 3.0
                            + it.rating.unwrap_or(5.0) * 0.3,
                        it.id,
                    )
                })
                .collect();
            c.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            c.into_iter().take(48).map(|c| c.1).collect()
        }
    };
    let ids = q.visible(ids).await?;
    Ok(Json(
        serde_json::json!({ "items": q.title_cards(&ids, a.profile).await? }),
    ))
}

/// What Home shows of the profile's recommendations (the full set is on Search): the day's
/// pick for the billboard, "Top picks for <name>", two "Because you liked …" rows and the
/// genre they love. `None` while there is nothing to go on yet (a new profile).
pub(crate) struct HomeRecs {
    pub pick: Option<(i64, String)>,
    pub rows: Vec<crate::dto::Row>,
}

/// `trending`: library titles in today's Top 10s (title id, label such as "#2 on Netflix in
/// Australia"), best charts first. The billboard is the one of them that suits the profile best;
/// only when none does is it a plain recommendation.
pub(crate) async fn home_recs(
    q: &Q<'_>,
    profile: ProfileId,
    tz_offset: Option<i32>,
    today: Option<chrono::NaiveDate>,
    trending: &[Trending],
) -> Result<Option<HomeRecs>, ApiError> {
    let u = universe(q.pool).await?;
    let mut sig = signals(q.pool, profile).await?;
    sig.today = today;
    with_daypart(q.pool, &u, &mut sig, profile, tz_offset).await?;
    let ok = allowed_fn(q);
    let seed_ids: Vec<i64> = sig.seeds.iter().map(|s| s.0).collect();
    let names: HashMap<i64, String> =
        sqlx::query_as::<_, (i64, String)>("SELECT id, name FROM titles WHERE id = ANY($1)")
            .bind(&seed_ids)
            .fetch_all(q.pool)
            .await?
            .into_iter()
            .collect();
    let kid_profile = q.max_age.is_some_and(|m| m <= 8);
    let Some(l) = home_layout(
        &u,
        &sig,
        &ok,
        day_seed(profile),
        kid_profile,
        trending,
        &names,
    ) else {
        return Ok(None);
    };
    let HomeLayout {
        pick,
        top,
        picked,
        kids,
    } = l;
    if top.is_empty() && picked.is_empty() {
        return Ok(pick.map(|pick| HomeRecs {
            pick: Some(pick),
            rows: vec![],
        }));
    }
    let mut all = top.clone();
    all.extend(picked.iter().flat_map(|r| r.items.iter().map(|i| i.0)));
    all.extend(&kids);
    let cards: HashMap<String, TitleCard> = q
        .title_cards(&all, profile)
        .await?
        .into_iter()
        .map(|c| (c.id.clone(), c))
        .collect();
    let to_cards = |ids: &mut dyn Iterator<Item = i64>| -> Vec<crate::dto::Card> {
        ids.filter_map(|id| {
            cards
                .get(&id.to_string())
                .cloned()
                .map(crate::dto::Card::Title)
        })
        .collect()
    };
    let name: Option<String> = sqlx::query_scalar("SELECT name FROM profiles WHERE id = $1")
        .bind(profile.0)
        .fetch_optional(q.pool)
        .await?;
    let mut rows = vec![];
    let items = to_cards(&mut top.iter().copied());
    if items.len() >= 4 {
        rows.push(crate::dto::Row {
            id: "top-picks".into(),
            title: match name {
                Some(n) if !n.trim().is_empty() => format!("Top picks for {}", n.trim()),
                _ => "Top picks for you".into(),
            },
            style: "poster".into(),
            items,
        });
    }
    for r in &picked {
        let items = to_cards(&mut r.items.iter().map(|i| i.0));
        if items.len() >= 4 {
            rows.push(crate::dto::Row {
                id: format!("for-you:{}", r.id),
                title: r.title.clone(),
                style: if r.landscape { "landscape" } else { "poster" }.into(),
                items,
            });
        }
    }
    let items = to_cards(&mut kids.iter().copied());
    if items.len() >= 4 {
        rows.push(crate::dto::Row {
            id: "for-you:kids".into(),
            title: "For the kids".into(),
            style: "poster".into(),
            items,
        });
    }
    Ok(Some(HomeRecs { pick, rows }))
}

/// Home's recommendations, before cards: the billboard, Top picks, "Because you watched" and
/// genre rows, and the children's row.
pub struct HomeLayout {
    pub pick: Option<(i64, String)>,
    pub top: Vec<i64>,
    pub picked: Vec<PlanRow>,
    pub kids: Vec<i64>,
}

/// Lays out Home for a profile (pure, so it can be replayed on real data). `kid_profile`: the
/// profile has a children's rating limit. `None` when there's nothing at all to show.
pub fn home_layout(
    u: &Universe,
    sig: &Signals,
    ok: &dyn Fn(&Item) -> bool,
    seed: u64,
    kid_profile: bool,
    trending: &[Trending],
    names: &HashMap<i64, String>,
) -> Option<HomeLayout> {
    // seasonal titles out of season stay in Search, My List and their own rows, not on Home's
    // billboard, Top picks or other recommendation rows
    let today = sig.today();
    let all_ranked: Vec<Scored> = rank(u, sig, ok, seed)
        .into_iter()
        .filter(|s| {
            !u.get(s.id)
                .is_some_and(|it| crate::seasons::out_of_season(it.seasons, today))
        })
        .collect();
    // children's titles are for the billboard, Top picks and the other rows only on a child's
    // profile or one whose viewing is mostly children's; anywhere else (a family sharing a
    // profile) they get a row of their own
    let kids_ok = kid_profile || kid_majority(u, sig);
    let is_kid = |id: i64| u.get(id).is_some_and(for_children);
    let (kid_ranked, ranked): (Vec<Scored>, Vec<Scored>) = all_ranked
        .into_iter()
        .partition(|s| !kids_ok && is_kid(s.id));
    let p = plan(u, sig, &ranked, names, 0, None);
    let hot = trending_pick(u, &ranked, trending);
    if !p.personalised {
        return hot.map(|pick| HomeLayout {
            pick: Some(pick),
            top: vec![],
            picked: vec![],
            kids: vec![],
        });
    }
    let pick = hot.or(p.pick.clone());
    let pick_id = pick.as_ref().map(|x| x.0);
    let rest: Vec<Scored> = ranked
        .iter()
        .filter(|s| Some(s.id) != pick_id)
        .cloned()
        .collect();
    // a few old ones are fine; a row of them isn't
    let this_year = Utc::now().year();
    let usual = usual_age(u, sig, this_year);
    let old = |id: i64| {
        u.get(id)
            .is_some_and(|it| release_age(it.year, this_year, usual) < -1.0)
    };
    let sprinkle = |ids: Vec<i64>| -> Vec<i64> {
        let mut n = 0;
        ids.into_iter()
            .filter(|id| {
                if old(*id) {
                    n += 1;
                    n <= 2
                } else {
                    true
                }
            })
            .collect()
    };
    let top: Vec<i64> = sprinkle(calibrate(u, sig, &rest, ROW + 6, CALIBRATION))
        .into_iter()
        .take(ROW)
        .collect();
    let picked: Vec<PlanRow> = p
        .rows
        .iter()
        .filter(|r| r.id.starts_with("because:"))
        .take(2)
        .chain(p.rows.iter().filter(|r| r.id.starts_with("genre:")).take(1))
        .map(|r| {
            let keep: HashSet<i64> = sprinkle(r.items.iter().map(|i| i.0).collect())
                .into_iter()
                .collect();
            PlanRow {
                items: r
                    .items
                    .iter()
                    .filter(|i| keep.contains(&i.0))
                    .cloned()
                    .collect(),
                ..r.clone()
            }
        })
        .collect();
    let kids: Vec<i64> = if audience(u, sig).0 > 0.0 {
        sprinkle(kid_ranked.iter().map(|s| s.id).take(ROW + 10).collect())
            .into_iter()
            .take(ROW)
            .collect()
    } else {
        vec![]
    };
    Some(HomeLayout {
        pick,
        top,
        picked,
        kids,
    })
}

/// A library title in today's charts: its id, the billboard's line for it, and whether the chart
/// is only TMDB popularity (never the billboard).
pub type Trending = (i64, String, bool);

/// How well a trending title must suit the profile to take the billboard, as a share of the
/// score of the profile's best pick. Below it, being in a Top 10 doesn't make it worth the biggest
/// space on Home: the profile's own pick goes there instead.
const TRENDING_FIT: f32 = 0.6;

/// The trending title (in the library, with a backdrop, not seen, allowed, and suiting the
/// profile nearly as well as its best pick) that ranks best for the profile; higher chart places
/// count a little.
pub fn trending_pick(
    u: &Universe,
    ranked: &[Scored],
    trending: &[Trending],
) -> Option<(i64, String)> {
    let scores: HashMap<i64, f32> = ranked.iter().map(|s| (s.id, s.score)).collect();
    let top = ranked.iter().map(|s| s.score).fold(f32::MIN, f32::max);
    let suits = |id: &i64| {
        scores
            .get(id)
            .is_some_and(|s| top <= 0.0 || *s >= top * TRENDING_FIT)
    };
    let best = |popular: bool| {
        trending
            .iter()
            .filter(|t| t.2 == popular)
            .enumerate()
            .filter(|(_, (id, _, _))| u.get(*id).is_some_and(|it| it.backdrop) && suits(id))
            .map(|(i, (id, label, _))| (scores[id] - 0.05 * i as f32, *id, label))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, id, label)| (id, label.clone()))
    };
    // only the services' own Top 10s count as trending (TMDB's "popular" is not what people watch)
    best(false)
}

pub(crate) fn day_seed(profile: ProfileId) -> u64 {
    (Utc::now().timestamp() / 86_400) as u64
        ^ (profile.0 as u64).wrapping_mul(0x2545_F491_4F6C_DD1D)
}

async fn discover(
    State(state): State<ApiState>,
    a: Authed,
    Query(dq): Query<DiscoverQuery>,
) -> Result<Json<Discover>, ApiError> {
    let q = state.qa(&a).await?;
    let genre = dq.genre.as_deref().and_then(genre_index);
    let (mut page, sig, names) = discover_page(
        &q,
        a.profile,
        dq.pick.unwrap_or(0),
        genre,
        day_seed(a.profile),
        a.tz_offset,
    )
    .await?;
    let u = universe(q.pool).await?;
    match crate::discover_wanted::rows(&state, &a, &u, &sig, genre, &names, page.rows.len()).await {
        Ok(rows) => page.request_rows = rows,
        Err(e) => tracing::warn!("discover: titles to request: {}", e.message),
    }
    Ok(Json(page))
}

/// The page, with the signals and seed names it was built from.
async fn discover_page(
    q: &Q<'_>,
    profile: ProfileId,
    pick: usize,
    genre: Option<usize>,
    seed: u64,
    tz_offset: Option<i32>,
) -> Result<(Discover, Signals, HashMap<i64, String>), ApiError> {
    let u = universe(q.pool).await?;
    let mut sig = signals(q.pool, profile).await?;
    with_daypart(q.pool, &u, &mut sig, profile, tz_offset).await?;
    let ok = allowed_fn(q);
    let ranked = rank(&u, &sig, &ok, seed);
    let seed_ids: Vec<i64> = sig.seeds.iter().map(|s| s.0).collect();
    let names: HashMap<i64, String> =
        sqlx::query_as::<_, (i64, String)>("SELECT id, name FROM titles WHERE id = ANY($1)")
            .bind(&seed_ids)
            .fetch_all(q.pool)
            .await?
            .into_iter()
            .collect();
    let p = plan(&u, &sig, &ranked, &names, pick, genre);

    let mut all: Vec<i64> = p
        .rows
        .iter()
        .flat_map(|r| r.items.iter().map(|i| i.0))
        .collect();
    if let Some((id, _)) = &p.pick {
        all.push(*id);
    }
    let cards: HashMap<String, TitleCard> = q
        .title_cards(&all, profile)
        .await?
        .into_iter()
        .map(|c| (c.id.clone(), c))
        .collect();
    let pick = match p.pick {
        Some((id, reason)) => match cards.get(&id.to_string()) {
            Some(card) => {
                let (overview, logo): (Option<String>, Option<String>) =
                    sqlx::query_as("SELECT overview, metadata->>'logo' FROM titles WHERE id = $1")
                        .bind(id)
                        .fetch_one(q.pool)
                        .await?;
                Some(DiscoverPick {
                    card: card.clone(),
                    reason,
                    overview: overview.and_then(|o| tachyon_media::richtext::describe_plain(&o)),
                    logo,
                })
            }
            None => None,
        },
        None => None,
    };
    let rows = p
        .rows
        .into_iter()
        .map(|r| DiscoverRow {
            id: r.id,
            title: r.title,
            subtitle: r.subtitle,
            style: if r.landscape {
                "landscape".into()
            } else {
                "poster".into()
            },
            items: r
                .items
                .into_iter()
                .filter_map(|(id, reason)| {
                    cards.get(&id.to_string()).map(|c| DiscoverItem {
                        card: c.clone(),
                        reason,
                    })
                })
                .collect(),
        })
        .filter(|r| !r.items.is_empty())
        .collect();
    let page = Discover {
        pick,
        genres: genre_options(q, &sig).await?,
        rows,
        personalised: p.personalised,
        request_rows: vec![],
    };
    Ok((page, sig, names))
}

/// Record a signal. Views are kept at most one an hour per title.
pub(crate) async fn record(
    pool: &PgPool,
    profile: ProfileId,
    title: i64,
    kind: &str,
    source: Option<&str>,
) -> Result<(), ApiError> {
    if !matches!(kind, "view" | "open" | "dismiss") {
        return Err(ApiError::bad_request("kind must be view, open or dismiss"));
    }
    // Events are about shows and movies: an episode or season counts for its show.
    let root: Option<i64> = sqlx::query_scalar(
        "SELECT CASE t.kind WHEN 'episode' THEN se.parent_id WHEN 'season' THEN t.parent_id ELSE t.id END
         FROM titles t LEFT JOIN titles se ON t.kind = 'episode' AND se.id = t.parent_id WHERE t.id = $1",
    )
    .bind(title)
    .fetch_optional(pool)
    .await?
    .flatten();
    let Some(root) = root else { return Ok(()) };
    sqlx::query(
        "INSERT INTO title_events (profile_id, title_id, kind, source)
         SELECT $1, $2, $3, $4 WHERE $3 <> 'view' OR NOT EXISTS (
             SELECT 1 FROM title_events WHERE profile_id = $1 AND title_id = $2 AND kind = 'view' AND at > now() - interval '1 hour')",
    )
    .bind(profile.0)
    .bind(root)
    .bind(kind)
    .bind(source)
    .execute(pool)
    .await?;
    Ok(())
}

async fn event(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<EventBody>,
) -> Result<axum::http::StatusCode, ApiError> {
    let id = parse_id(&b.title_id)?;
    state.qa(&a).await?.check_title(id).await?;
    record(
        state.catalog.pool(),
        a.profile,
        id.0,
        &b.kind,
        b.source.as_deref(),
    )
    .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

async fn not_interested(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<axum::http::StatusCode, ApiError> {
    let id = parse_id(&id)?;
    state.qa(&a).await?.check_title(id).await?;
    record(
        state.catalog.pool(),
        a.profile,
        id.0,
        "dismiss",
        Some("discover"),
    )
    .await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i64, show: bool, tmdb: i64, genres: &[&str], rating: f32, related: &[i64]) -> Item {
        Item {
            id,
            show,
            tmdb: Some(tmdb),
            library: Some(1),
            age: None,
            genres: genre_bits(&genres.iter().map(|g| g.to_string()).collect::<Vec<_>>()),
            rating: Some(rating),
            runtime_min: (!show).then_some(100),
            backdrop: true,
            added_days: 100.0,
            related: related.to_vec(),
            watchers: 0,
            refs: 0,
            year: None,
            seasons: 0,
        }
    }

    fn library() -> Universe {
        Universe::new(vec![
            item(
                1,
                true,
                101,
                &["Drama", "Sci-Fi & Fantasy"],
                8.5,
                &[102, 103],
            ), // Severance
            item(2, true, 102, &["Sci-Fi & Fantasy", "Drama"], 8.0, &[101]), // Silo
            item(3, true, 103, &["Drama", "Mystery"], 8.3, &[101]),          // Dark
            item(4, true, 104, &["Comedy"], 7.9, &[]),                       // Abbott
            item(5, true, 105, &["Horror"], 8.6, &[]),                       // a horror show
            item(6, false, 201, &["Comedy", "Romance"], 6.0, &[]),
            item(7, true, 106, &["Drama"], 7.0, &[101]),
        ])
    }

    #[test]
    fn genres_fold_into_buckets() {
        let bits = genre_bits(&["Sci-Fi & Fantasy".into(), "Kids".into()]);
        assert_ne!(bits & (1 << genre_index("scifi").unwrap()), 0);
        assert_ne!(bits & (1 << genre_index("fantasy").unwrap()), 0);
        assert_ne!(bits & (1 << genre_index("family").unwrap()), 0);
        assert_eq!(bits & (1 << genre_index("comedy").unwrap()), 0);
    }

    #[test]
    fn engagement_rewards_finishing_and_counts_bailing_against() {
        assert!(engagement(true, 8, 8, 0, true) > engagement(true, 3, 3, 0, true));
        assert!(engagement(true, 1, 1, 0, true) > 0.0);
        assert!(
            engagement(true, 0, 1, 4 * 60_000, true) < 0.0,
            "one episode, five minutes, never again"
        );
        assert!(
            engagement(true, 0, 1, 4 * 60_000, false) > 0.0,
            "started yesterday: not yet a no"
        );
        assert!(engagement(false, 1, 1, 0, true) > engagement(false, 0, 1, 40 * 60_000, true));
        assert!(engagement(false, 0, 1, 3 * 60_000, true) < 0.0);
    }

    #[test]
    fn grown_up_taste_isnt_shown_childrens_shows() {
        let aged = |mut it: Item, age: i32| {
            it.age = Some(age);
            it
        };
        let u = Universe::new(vec![
            aged(
                item(
                    1,
                    true,
                    101,
                    &["Animation", "Comedy"],
                    8.7,
                    &[102, 103, 104],
                ),
                17,
            ), // South Park
            aged(
                item(2, true, 102, &["Animation", "Kids", "Comedy"], 7.5, &[]),
                7,
            ), // Danger Mouse
            aged(item(3, true, 103, &["Animation", "Comedy"], 7.6, &[]), 17), // Big Mouth
            aged(item(4, true, 104, &["Documentary"], 7.0, &[]), 0),          // a TV-G documentary
        ]);
        let sig = Signals {
            seeds: vec![(1, 3.0)],
            exclude: [1].into(),
            ..Default::default()
        };
        let r = rank(&u, &sig, &|_| true, 7);
        assert!(
            r.iter().all(|s| s.id != 2),
            "no Danger Mouse because you liked South Park"
        );
        assert!(
            r.iter().any(|s| s.id == 3 && s.because == Some(1)),
            "Big Mouth still is"
        );
        assert!(
            r.iter().any(|s| s.id == 4 && s.because.is_some()),
            "TV-G alone isn't children's"
        );

        // a parent who also watches children's things still gets them
        let u2 = Universe::new(vec![
            aged(
                item(1, true, 101, &["Animation", "Comedy"], 8.7, &[102]),
                17,
            ),
            aged(item(2, true, 102, &["Animation", "Kids"], 7.5, &[]), 7),
            aged(item(5, true, 105, &["Animation", "Kids"], 8.9, &[102]), 0), // Bluey
        ]);
        let sig2 = Signals {
            seeds: vec![(1, 3.0), (5, 3.0)],
            exclude: [1, 5].into(),
            ..Default::default()
        };
        let r2 = rank(&u2, &sig2, &|_| true, 7);
        assert!(r2.iter().find(|s| s.id == 2).unwrap().because.is_some());
    }

    #[test]
    fn a_parents_profile_keeps_cartoons_with_cartoons() {
        let aged = |mut it: Item, age: i32| {
            it.age = Some(age);
            it
        };
        // South Park watched a lot; Despicable Me 4 once (with the kids)
        let u = Universe::new(vec![
            aged(
                item(1, true, 101, &["Animation", "Comedy"], 8.7, &[102, 103]),
                17,
            ), // South Park
            aged(item(2, true, 102, &["Animation", "Comedy"], 7.5, &[]), 0), // Danger Mouse (TV-Y)
            aged(item(3, true, 103, &["Animation", "Comedy"], 7.6, &[]), 17), // Big Mouth
            aged(
                item(
                    4,
                    false,
                    201,
                    &["Animation", "Comedy", "Family"],
                    7.2,
                    &[202],
                ),
                8,
            ), // Despicable Me 4
            aged(
                item(5, false, 202, &["Animation", "Comedy", "Family"], 7.0, &[]),
                0,
            ), // Chicken Run
            aged(item(6, true, 104, &["Animation", "Comedy"], 8.0, &[]), 8), // Futurama (TV-PG)
        ]);
        let sig = Signals {
            seeds: vec![(1, 3.0), (4, 1.2)],
            exclude: [1, 4].into(),
            ..Default::default()
        };
        let r = rank(&u, &sig, &|_| true, 7);
        let get = |id| r.iter().find(|s| s.id == id).unwrap();
        assert_eq!(
            get(2).because,
            None,
            "no Danger Mouse because of South Park"
        );
        assert_eq!(
            get(5).because,
            Some(4),
            "Chicken Run only because of Despicable Me"
        );
        let pos = |id| r.iter().position(|s| s.id == id).unwrap();
        assert!(
            pos(3) < pos(5) && pos(6) < pos(5),
            "grown-up titles first: {r:?}"
        );
        assert!(
            !for_children(u.get(6).unwrap()),
            "a PG cartoon isn't for children"
        );
    }

    #[test]
    fn top_picks_keep_the_mix_of_what_they_watch() {
        // they watch cartoons and dramas about equally; the ranking loves cartoons
        let mut items = vec![
            item(1, true, 101, &["Animation", "Comedy"], 8.0, &[]),
            item(2, true, 102, &["Drama"], 8.0, &[]),
        ];
        for i in 0..8 {
            items.push(item(
                10 + i,
                true,
                200 + i,
                &["Animation", "Comedy"],
                7.0,
                &[],
            ));
        }
        for i in 0..4 {
            items.push(item(30 + i, true, 300 + i, &["Drama"], 7.0, &[]));
        }
        let u = Universe::new(items);
        let sig = Signals {
            seeds: vec![(1, 2.0), (2, 2.0)],
            ..Default::default()
        };
        let ranked: Vec<Scored> = (10..18)
            .map(|id| Scored {
                id,
                score: 10.0 - (id - 10) as f32 * 0.1,
                because: None,
            })
            .chain((30..34).map(|id| Scored {
                id,
                score: 6.0,
                because: None,
            }))
            .collect();
        let top = calibrate(&u, &sig, &ranked, 6, CALIBRATION);
        let dramas = top.iter().filter(|id| **id >= 30).count();
        assert!(dramas >= 2, "dramas get their share: {top:?}");
        assert_eq!(top[0], 10, "the best one still leads");
    }

    #[test]
    fn newer_wins_unless_they_watch_old_things() {
        // usually watches recent things: a 1981 cartoon sinks, last year's show rises
        assert!(release_age(Some(2025), 2026, 5.0) > 0.0);
        assert!(release_age(Some(1981), 2026, 5.0) < -1.0);
        // watches 90s sitcoms: a 1995 show is fine
        assert!(release_age(Some(1995), 2026, 25.0) > -0.1);
    }

    #[test]
    fn grown_ups_only_ignores_the_childrens_history() {
        let aged = |mut it: Item, age: i32| {
            it.age = Some(age);
            it
        };
        let u = Universe::new(vec![
            aged(
                item(1, true, 101, &["Animation", "Comedy"], 8.7, &[103]),
                17,
            ), // South Park
            aged(item(2, true, 102, &["Animation"], 7.0, &[104]), 0), // Peppa Pig
            aged(item(3, true, 103, &["Animation", "Comedy"], 7.6, &[]), 17), // Big Mouth
            aged(item(4, true, 104, &["Animation"], 8.9, &[]), 0),    // Bluey
        ]);
        let mut sig = Signals {
            seeds: vec![(1, 2.0), (2, 6.0)],
            exclude: [1, 2].into(),
            ..Default::default()
        };
        assert!(kid_majority(&u, &sig), "mostly Peppa Pig");
        sig.no_kids = true;
        assert!(!kid_majority(&u, &sig));
        let r = rank(&u, &sig, &|_| true, 7);
        assert!(r.iter().all(|s| s.id != 4), "no Bluey: {r:?}");
        assert!(r.iter().any(|s| s.id == 3 && s.because == Some(1)));
        let l = home_layout(&u, &sig, &|_| true, 7, false, &[], &HashMap::new()).unwrap();
        assert!(l.kids.is_empty());
    }

    #[test]
    fn old_watches_count_less() {
        assert!(recency(10) > recency(400));
        assert!(recency(900) <= 0.2);
    }

    #[test]
    fn the_billboard_is_whats_trending_that_suits_them() {
        let u = library();
        let sig = Signals {
            seeds: vec![(1, 3.0)],
            exclude: [1].into(),
            ..Default::default()
        };
        let r = rank(&u, &sig, &|_| true, 7);
        // Abbott is #1 on a chart, Silo #3: Silo is like Severance, so it wins
        let trending = vec![
            (4, "#1 on Netflix".to_string(), false),
            (2, "#3 on Netflix".to_string(), false),
            (1, "#4 (seen)".to_string(), false),
            (3, "Popular on Max".to_string(), true),
        ];
        assert_eq!(
            trending_pick(&u, &r, &trending),
            Some((2, "#3 on Netflix".to_string()))
        );
        assert_eq!(
            trending_pick(&u, &r, &[(1, "seen".to_string(), false)]),
            None,
            "never what they've seen"
        );
        // TMDB "popular" isn't trending
        assert_eq!(
            trending_pick(&u, &r, &[(3, "Popular on Max".to_string(), true)]),
            None
        );
    }

    #[test]
    fn a_top_10_title_that_doesnt_suit_them_leaves_the_billboard_to_their_own_pick() {
        let u = library();
        let sig = Signals {
            seeds: vec![(1, 3.0)],
            exclude: [1].into(),
            ..Default::default()
        };
        let r = rank(&u, &sig, &|_| true, 7);
        let score = |id: i64| r.iter().find(|s| s.id == id).map(|s| s.score).unwrap();
        let top = r.iter().map(|s| s.score).fold(f32::MIN, f32::max);
        assert!(
            score(4) < top * TRENDING_FIT,
            "Abbott is nothing like Severance: {r:?}"
        );
        // #1 on a chart, but not their kind of thing
        assert_eq!(
            trending_pick(&u, &r, &[(4, "#1 on Netflix".to_string(), false)]),
            None
        );
        let l = home_layout(
            &u,
            &sig,
            &|_| true,
            7,
            false,
            &[(4, "#1 on Netflix".to_string(), false)],
            &HashMap::new(),
        )
        .unwrap();
        assert_ne!(
            l.pick.map(|p| p.0),
            Some(4),
            "their own pick takes the billboard"
        );
    }

    #[test]
    fn a_loved_title_brings_its_neighbours_up_with_a_reason() {
        let u = library();
        let sig = Signals {
            seeds: vec![(1, 3.0)],
            exclude: [1].into(),
            ..Default::default()
        };
        let ranked = rank(&u, &sig, &|_| true, 7);
        assert!(
            !ranked.iter().any(|s| s.id == 1),
            "never suggest what they already love"
        );
        let top: Vec<i64> = ranked.iter().take(3).map(|s| s.id).collect();
        assert!(
            top.contains(&2) && top.contains(&3),
            "Severance's similar titles first: {ranked:?}"
        );
        assert_eq!(ranked.iter().find(|s| s.id == 2).unwrap().because, Some(1));
        assert_eq!(ranked.iter().find(|s| s.id == 4).unwrap().because, None);
    }

    #[test]
    fn what_people_here_watch_together_pulls_up_with_a_reason() {
        // Abbott (4) has no TMDB neighbours; three profiles here watched it and the horror show (5)
        let sig = Signals {
            seeds: vec![(4, 3.0)],
            exclude: [4].into(),
            ..Default::default()
        };
        let before = rank(&library(), &sig, &|_| true, 7);
        let pos = |r: &[Scored], id| r.iter().position(|s| s.id == id).unwrap();
        let u = library().with_cowatch(&[vec![4, 5], vec![5, 4, 2], vec![4, 5, 6], vec![1, 2]]);
        assert_eq!(
            u.also_watched(4).first().map(|&(j, _)| u.items[j].id),
            Some(5)
        );
        assert!(
            u.also_watched(4).iter().all(|&(j, _)| u.items[j].id != 2),
            "one shared viewer isn't enough"
        );
        let after = rank(&u, &sig, &|_| true, 7);
        assert!(pos(&after, 5) < pos(&before, 5), "{after:?}");
        assert_eq!(after.iter().find(|s| s.id == 5).unwrap().because, Some(4));
    }

    #[test]
    fn what_they_watch_at_this_time_of_day_rises() {
        let u = library();
        // evenings: dramas (Severance 1, Dark 3); mornings: comedy (Abbott 4), a dozen times each
        let mut plays = vec![];
        for _ in 0..12 {
            plays.push((1, 20));
            plays.push((3, 21));
            plays.push((4, 8));
        }
        let morning = daypart_lift(&u, &plays, 9);
        let comedy = genre_index("comedy").unwrap();
        let drama = genre_index("drama").unwrap();
        assert!(morning[comedy] > 0.0 && morning[drama] < 0.0);
        let night = daypart_lift(&u, &plays, 2);
        assert!(night.is_empty(), "no late-night plays: nothing to say");
        let sig = |daypart| Signals {
            daypart,
            ..Default::default()
        };
        let pos = |r: &[Scored], id| r.iter().position(|s| s.id == id).unwrap();
        let flat = rank(&u, &sig(vec![]), &|_| true, 7);
        let am = rank(&u, &sig(morning), &|_| true, 7);
        assert!(
            pos(&am, 6) <= pos(&flat, 6),
            "the comedy film rises in the morning"
        );
        assert_eq!(daypart(23), daypart(3));
        assert_ne!(daypart(8), daypart(20));
    }

    #[test]
    fn not_for_me_genres_sink() {
        let u = library();
        let base = Signals {
            love_genres: 1 << genre_index("drama").unwrap(),
            ..Default::default()
        };
        let avoid = Signals {
            avoid_genres: 1 << genre_index("horror").unwrap(),
            ..base.clone()
        };
        let pos = |s: &Signals| {
            rank(&u, s, &|_| true, 3)
                .iter()
                .position(|x| x.id == 5)
                .unwrap()
        };
        assert!(pos(&avoid) > pos(&base));
        assert_eq!(
            pos(&avoid),
            u.items.len() - 1,
            "the horror show goes to the bottom"
        );
    }

    #[test]
    fn the_same_day_gives_the_same_page_and_access_rules_hold() {
        let u = library();
        let sig = Signals::default();
        assert_eq!(rank(&u, &sig, &|_| true, 11), rank(&u, &sig, &|_| true, 11));
        let only_movies = rank(&u, &sig, &|it| !it.show, 11);
        assert!(only_movies.iter().all(|s| s.id == 6));
    }

    #[test]
    fn the_page_has_a_pick_and_a_because_row() {
        let u = library();
        let sig = Signals {
            seeds: vec![(1, 3.0)],
            exclude: [1].into(),
            love_genres: 1 << genre_index("drama").unwrap(),
            ..Default::default()
        };
        let ranked = rank(&u, &sig, &|_| true, 5);
        let names: HashMap<i64, String> = [(1, "Severance".to_string())].into();
        // Only two related titles: not enough for a "Because you liked" row of its own.
        let p = plan(&u, &sig, &ranked, &names, 0, None);
        assert!(p.personalised);
        let (pick, reason) = p.pick.clone().unwrap();
        assert!(reason.starts_with("Because you"), "{reason}");
        assert!(
            !p.rows.iter().any(|r| r.items.iter().any(|i| i.0 == pick)),
            "the pick isn't repeated below"
        );
        let next = plan(&u, &sig, &ranked, &names, 1, None).pick.unwrap().0;
        assert_ne!(next, pick, "Something else gives another pick");
        // A genre chip narrows everything to the genre.
        let comedy = plan(&u, &sig, &ranked, &names, 0, genre_index("comedy"));
        assert!(comedy
            .rows
            .iter()
            .flat_map(|r| &r.items)
            .all(|i| [4, 6].contains(&i.0)));
        assert!(comedy.pick.is_none_or(|p| [4, 6].contains(&p.0)));
    }

    #[test]
    fn nothing_to_go_on_is_a_shuffle() {
        let u = library();
        let sig = Signals::default();
        let p = plan(
            &u,
            &sig,
            &rank(&u, &sig, &|_| true, 1),
            &HashMap::new(),
            0,
            None,
        );
        assert!(!p.personalised);
        assert_eq!(p.pick.unwrap().1, "Picked at random from your library");
    }
}

#[cfg(test)]
mod exposure_tests {
    #[test]
    fn a_hearted_title_stays_suggested_until_watched_and_a_low_rating_hides_it() {
        // (root, marked directly, hearted, rating)
        let marks: Vec<Mark> = vec![
            (1, true, true, None),
            (2, true, false, Some(9)),
            (3, true, false, Some(2)),
        ];
        let s = signals_from(None, &marks, &[], &[], Utc::now());
        assert!(!s.exclude.contains(&1) && !s.exclude.contains(&2));
        assert!(s.exclude.contains(&3));
        assert!(s.loved.contains(&1) && s.loved.contains(&2));
        // watching it takes it off
        let watched: Vec<Watched> = vec![(1, false, 1, 1, 1000, Some(Utc::now()))];
        let s = signals_from(None, &marks, &watched, &[], Utc::now());
        assert!(s.exclude.contains(&1));
    }

    use super::{signals_from, Exposure, Mark, Watched};
    use chrono::Utc;

    #[test]
    fn passed_over_sinks_and_a_long_look_rises() {
        let once = Exposure {
            seen: 1.0,
            opened: false,
            focus_ms: 0,
        };
        assert_eq!(once.adjust(), 0.0);
        let often = Exposure {
            seen: 6.0,
            opened: false,
            focus_ms: 0,
        };
        let very = Exposure {
            seen: 40.0,
            opened: false,
            focus_ms: 0,
        };
        assert!(often.adjust() < 0.0);
        assert!(very.adjust() < often.adjust());
        assert!(very.adjust() >= -2.5);
        let looked = Exposure {
            seen: 1.0,
            opened: false,
            focus_ms: 3000,
        };
        assert!(looked.adjust() > 0.0);
        let opened = Exposure {
            seen: 40.0,
            opened: true,
            focus_ms: 0,
        };
        assert_eq!(opened.adjust(), 0.0);
    }
}
