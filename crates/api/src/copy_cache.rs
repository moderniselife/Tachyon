//! The automatic local cache, part 2: what is worth having on local disk, and how much.
//!
//! [`candidates`] reads the signals the server already has and gives every movie and episode
//! someone is likely to play soon a score and a reason in plain words ("Next up for Joe"), best
//! first. Nothing here copies or deletes anything; the next parts fill the cache from this list
//! and clean it up when a copy stops being on it.
//!
//! The signals, strongest first:
//! - **Playing now**: an episode someone is in the middle of, and the rest of its season.
//! - **Next up**: the next few unwatched episodes of every show a profile has touched lately
//!   (Continue watching), the one in progress first.
//! - **New episodes**: recent arrivals in shows a profile follows (watched or on its watchlist).
//! - **Watchlists**: a movie, or the first episodes of a show; more profiles, a higher score.
//! - **Recommended**: each profile's top picks from Discover.
//!
//! The clock is an argument (`now`), so a simulated clock drives the tests.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use sqlx::PgPool;

use crate::error::ApiError;

/// Base scores. Higher is wanted sooner and removed later.
pub const PLAYING_NOW: f32 = 120.0;
pub const PLAYING_SEASON: f32 = 100.0;
pub const NEXT_UP: f32 = 90.0;
pub const NEW_EPISODE: f32 = 60.0;
pub const WATCHLIST: f32 = 50.0;
pub const RECOMMENDED: f32 = 40.0;
/// What a second profile wanting the same thing adds, and the most all of them add.
const EXTRA_PROFILE: f32 = 8.0;
const MAX_EXTRA: f32 = 32.0;
/// What another signal for the same title adds to its best one.
const ALSO: f32 = 4.0;

/// What a candidate was picked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Signal {
    PlayingNow,
    NextUp,
    NewEpisode,
    Watchlist,
    Recommended,
}

/// How the signals are read.
#[derive(Debug, Clone)]
pub struct Options {
    /// A show nobody touched for this many days stops being "next up".
    pub stale_days: i64,
    /// A play that updated its position within this many minutes is "playing now".
    pub playing_minutes: i64,
    /// Episodes ahead to copy for a show someone is watching.
    pub next_up_episodes: usize,
    /// Recent arrivals count for this many days.
    pub new_days: i64,
    /// Discover picks taken per profile (0 turns recommendations off).
    pub recommended_per_profile: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            stale_days: 30,
            playing_minutes: 15,
            next_up_episodes: 3,
            new_days: 14,
            recommended_per_profile: 5,
        }
    }
}

/// A movie or episode worth having locally.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub title_id: i64,
    pub score: f32,
    /// Plain words: "Next up for Joe", "On 3 watchlists".
    pub reason: String,
    pub signal: Signal,
    /// Someone is playing it, or its season, right now: it must never be cleaned up.
    pub playing: bool,
    /// Already has an available file on a local source (a copy, or a library that lives on disk).
    pub already_local: bool,
}

/// One profile's reason to want one title.
#[derive(Debug, Clone, PartialEq)]
struct Want {
    title_id: i64,
    signal: Signal,
    base: f32,
    profile: i64,
    profile_name: String,
    /// The show's name, for "New episode of ...".
    show: Option<String>,
}

/// An episode as one profile sees it.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct EpisodeRow {
    pub profile_id: i64,
    pub profile_name: String,
    pub show_id: i64,
    pub show_name: String,
    pub season_id: i64,
    pub episode_id: i64,
    pub played: bool,
    pub position_ms: i64,
    pub last_played: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    /// When the newest available file of the episode arrived.
    pub added_at: Option<DateTime<Utc>>,
}

impl EpisodeRow {
    fn started(&self) -> bool {
        self.played || self.position_ms > 0
    }
}

/// How much less a show is wanted the longer ago it was touched: down to 60 % at the stale limit.
fn recency(age_days: f64, stale_days: i64) -> f32 {
    let t = (age_days / stale_days.max(1) as f64).clamp(0.0, 1.0) as f32;
    1.0 - 0.4 * t
}

/// What one profile wants of one show, from its episodes in watching order (specials last):
/// playing now, the rest of that season, the next few unwatched ones, recent arrivals.
/// `follows` says the profile is only following the show (watchlist, a recommendation): then it
/// has not started it, and the first unwatched episodes are wanted instead of the next ones.
fn show_wants(
    eps: &[EpisodeRow],
    follows: Option<(Signal, f32)>,
    now: DateTime<Utc>,
    o: &Options,
) -> Vec<Want> {
    if eps.is_empty() {
        return vec![];
    }
    let want = |e: &EpisodeRow, signal: Signal, base: f32| Want {
        title_id: e.episode_id,
        signal,
        base,
        profile: e.profile_id,
        profile_name: e.profile_name.clone(),
        show: Some(e.show_name.clone()),
    };
    let mut out = Vec::new();
    let last_touch = eps
        .iter()
        .filter_map(|e| e.last_played.or(e.updated_at))
        .max();
    let started = eps.iter().any(EpisodeRow::started);
    let fresh = last_touch.is_none_or(|t| now - t <= Duration::days(o.stale_days));
    let age = last_touch.map_or(0.0, |t| (now - t).num_minutes().max(0) as f64 / 1440.0);
    if started && fresh {
        let factor = recency(age, o.stale_days);
        // playing now: an unfinished episode whose position moved a moment ago
        let playing = eps.iter().position(|e| {
            !e.played
                && e.position_ms > 0
                && e.updated_at
                    .is_some_and(|t| now - t <= Duration::minutes(o.playing_minutes) && t <= now)
        });
        if let Some(i) = playing {
            out.push(want(&eps[i], Signal::PlayingNow, PLAYING_NOW));
            let season = eps[i].season_id;
            for (k, e) in eps[i + 1..]
                .iter()
                .filter(|e| e.season_id == season && !e.played)
                .enumerate()
            {
                out.push(want(e, Signal::PlayingNow, PLAYING_SEASON - k as f32));
            }
        } else {
            // next up: the episode in progress, else the first unwatched one after the last watched
            let last = eps
                .iter()
                .enumerate()
                .filter(|(_, e)| e.started())
                .max_by_key(|(_, e)| e.last_played.or(e.updated_at))
                .map(|(i, _)| i)
                .unwrap_or(0);
            let from = if !eps[last].played { last } else { last + 1 };
            for (k, e) in eps[from..]
                .iter()
                .filter(|e| !e.played)
                .take(o.next_up_episodes)
                .enumerate()
            {
                // a show with nothing ahead of the last watched one has nothing next up
                let base = if k == 0 && e.position_ms > 0 {
                    NEXT_UP + 5.0
                } else {
                    NEXT_UP - 10.0 * k as f32
                };
                out.push(want(e, Signal::NextUp, base * factor));
            }
        }
    }
    if started || follows.is_some() {
        // new arrivals in a show the profile watches or follows
        let mut fresh: Vec<&EpisodeRow> = eps
            .iter()
            .filter(|e| !e.played && e.position_ms == 0)
            .filter(|e| {
                e.added_at
                    .is_some_and(|a| now - a <= Duration::days(o.new_days))
            })
            .collect();
        fresh.sort_by_key(|e| std::cmp::Reverse(e.added_at));
        for e in fresh.into_iter().take(3) {
            out.push(want(e, Signal::NewEpisode, NEW_EPISODE));
        }
    }
    if let (false, Some((signal, base))) = (started, follows) {
        for (k, e) in eps.iter().filter(|e| !e.played).take(2).enumerate() {
            out.push(want(e, signal, base - 5.0 * k as f32));
        }
    }
    out
}

/// "Joe", "Joe and Sam", "Joe and 2 others".
pub fn names_phrase(names: &BTreeSet<String>) -> String {
    let v: Vec<&String> = names.iter().collect();
    match v.len() {
        0 => "someone".into(),
        1 => v[0].clone(),
        2 => format!("{} and {}", v[0], v[1]),
        n => format!("{} and {} others", v[0], n - 1),
    }
}

fn reason_for(signal: Signal, names: &BTreeSet<String>, show: Option<&str>) -> String {
    match signal {
        Signal::PlayingNow => "Playing now".into(),
        Signal::NextUp => format!("Next up for {}", names_phrase(names)),
        Signal::NewEpisode => match show {
            Some(s) => format!("New episode of {s} for {}", names_phrase(names)),
            None => format!("New episode for {}", names_phrase(names)),
        },
        Signal::Watchlist => match names.len() {
            1 => format!("On {}'s watchlist", names_phrase(names)),
            n => format!("On {n} watchlists"),
        },
        Signal::Recommended => format!("Recommended for {}", names_phrase(names)),
    }
}

/// What one signal says about one title: strongest base, who wants it, the show's name.
type Said = (f32, BTreeSet<String>, BTreeSet<i64>, Option<String>);

/// Merges what each profile wants into one scored list: the same title wanted by several
/// profiles scores higher, a title with several signals takes its strongest and a little more.
/// Best first; ties by title id so the order is stable.
fn merge(wants: Vec<Want>) -> Vec<Candidate> {
    // title -> signal -> (best base, profiles)
    let mut by_title: BTreeMap<i64, BTreeMap<Signal, Said>> = BTreeMap::new();
    for w in wants {
        let e = by_title
            .entry(w.title_id)
            .or_default()
            .entry(w.signal)
            .or_insert((0.0, BTreeSet::new(), BTreeSet::new(), w.show.clone()));
        e.0 = e.0.max(w.base);
        e.1.insert(w.profile_name);
        e.2.insert(w.profile);
    }
    let mut out: Vec<Candidate> = by_title
        .into_iter()
        .map(|(title_id, signals)| {
            let scored: Vec<(Signal, f32, &BTreeSet<String>, &Option<String>)> = signals
                .iter()
                .map(|(s, (base, names, profiles, show))| {
                    let extra =
                        (profiles.len().saturating_sub(1) as f32 * EXTRA_PROFILE).min(MAX_EXTRA);
                    (*s, base + extra, names, show)
                })
                .collect();
            let best = scored
                .iter()
                .max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0)))
                .expect("a title with wants has a signal");
            let others = (scored.len() - 1) as f32 * ALSO;
            Candidate {
                title_id,
                score: best.1 + others,
                reason: reason_for(best.0, best.2, best.3.as_deref()),
                signal: best.0,
                playing: signals.contains_key(&Signal::PlayingNow),
                already_local: false,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(a.title_id.cmp(&b.title_id))
    });
    out
}

/// How much a source's copies are worth to have locally, as a multiplier of the score: slow or
/// rate-limited remote sources gain most from a local copy, so their titles go first.
pub fn source_weight(rpm_limited: bool, slow_or_unhealthy: bool) -> f32 {
    let mut w = 1.0;
    if rpm_limited {
        w += 0.15;
    }
    if slow_or_unhealthy {
        w += 0.15;
    }
    w
}

// ---- reading the signals --------------------------------------------------------------------

/// Episodes (in watching order, specials last) of the given shows, as each profile sees them.
/// `pairs` are `(profile, show)`.
async fn episode_rows(pool: &PgPool, pairs: &[(i64, i64)]) -> Result<Vec<EpisodeRow>, ApiError> {
    if pairs.is_empty() {
        return Ok(vec![]);
    }
    let profiles: Vec<i64> = pairs.iter().map(|p| p.0).collect();
    let shows: Vec<i64> = pairs.iter().map(|p| p.1).collect();
    Ok(sqlx::query_as(
        "SELECT x.profile_id, p.name AS profile_name, x.show_id, sh.name AS show_name, se.id AS season_id, e.id AS episode_id,
                coalesce(w.played, false) AS played, coalesce(w.position_ms, 0) AS position_ms, w.last_played, w.updated_at,
                (SELECT max(f.added_at) FROM files f WHERE f.title_id = e.id AND f.state = 'available') AS added_at
         FROM unnest($1::bigint[], $2::bigint[]) AS x(profile_id, show_id)
         JOIN profiles p ON p.id = x.profile_id
         JOIN titles sh ON sh.id = x.show_id
         JOIN titles se ON se.parent_id = x.show_id AND se.kind = 'season'
         JOIN titles e ON e.parent_id = se.id AND e.kind = 'episode' AND NOT e.lang_hidden
         LEFT JOIN watch_state w ON w.profile_id = x.profile_id AND w.title_id = e.id
         WHERE EXISTS (SELECT 1 FROM files f WHERE f.title_id = e.id AND f.state = 'available')
         ORDER BY x.profile_id, x.show_id, (se.season_number = 0), se.season_number, e.episode_number",
    )
    .bind(&profiles)
    .bind(&shows)
    .fetch_all(pool)
    .await?)
}

/// Splits rows (ordered by profile and show) into one slice per (profile, show).
fn per_show(rows: &[EpisodeRow]) -> Vec<&[EpisodeRow]> {
    let mut out = Vec::new();
    let mut start = 0;
    for i in 1..=rows.len() {
        if i == rows.len()
            || (rows[i].profile_id, rows[i].show_id)
                != (rows[start].profile_id, rows[start].show_id)
        {
            out.push(&rows[start..i]);
            start = i;
        }
    }
    out
}

/// Every scored candidate, best first. Reads: Continue watching and what is playing now (the
/// watch state), watchlists, recent arrivals and Discover's top picks per profile.
pub async fn candidates(
    pool: &PgPool,
    now: DateTime<Utc>,
    o: &Options,
) -> Result<Vec<Candidate>, ApiError> {
    let cutoff = now - Duration::days(o.stale_days);
    let mut wants: Vec<Want> = Vec::new();

    // Shows each profile touched lately (Continue watching).
    let touched: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT DISTINCT w.profile_id, sh.id
         FROM watch_state w
         JOIN titles e ON e.id = w.title_id AND e.kind = 'episode'
         JOIN titles se ON se.id = e.parent_id
         JOIN titles sh ON sh.id = se.parent_id
         WHERE w.updated_at > $1 AND w.updated_at <= $2",
    )
    .bind(cutoff)
    .bind(now)
    .fetch_all(pool)
    .await?;
    let touched_set: HashSet<(i64, i64)> = touched.iter().copied().collect();
    let rows = episode_rows(pool, &touched).await?;
    for eps in per_show(&rows) {
        wants.extend(show_wants(eps, None, now, o));
    }

    // Watchlists.
    let listed: Vec<(i64, String, i64, String)> = sqlx::query_as(
        "SELECT l.profile_id, p.name, t.id, t.kind
         FROM user_watchlist l JOIN profiles p ON p.id = l.profile_id JOIN titles t ON t.id = l.title_id
         WHERE t.kind IN ('movie', 'show')",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(p, n, t, k): (i64, String, i64, String)| (p, n, t, k))
    .collect();
    let mut follow: Vec<(i64, i64, Signal, f32)> = Vec::new();
    let movie_ids: Vec<i64> = listed
        .iter()
        .filter(|l| l.3 == "movie")
        .map(|l| l.2)
        .collect();
    let unseen_movies = unwatched_movies(pool, &listed, &movie_ids).await?;
    for (profile, name, title, kind) in &listed {
        if kind == "movie" {
            if unseen_movies.contains(&(*profile, *title)) {
                wants.push(Want {
                    title_id: *title,
                    signal: Signal::Watchlist,
                    base: WATCHLIST,
                    profile: *profile,
                    profile_name: name.clone(),
                    show: None,
                });
            }
        } else if !touched_set.contains(&(*profile, *title)) {
            follow.push((*profile, *title, Signal::Watchlist, WATCHLIST));
        } else {
            // already watching it: its next episodes are "next up"; new ones are picked above
        }
    }

    // Discover's top picks per profile.
    if o.recommended_per_profile > 0 {
        let profiles: BTreeSet<i64> = touched.iter().map(|t| t.0).collect();
        for (profile, name, title, is_show, pos) in
            recommendations(pool, &profiles, o.recommended_per_profile, now).await?
        {
            if is_show {
                if !touched_set.contains(&(profile, title)) {
                    follow.push((
                        profile,
                        title,
                        Signal::Recommended,
                        RECOMMENDED - pos as f32,
                    ));
                }
            } else {
                wants.push(Want {
                    title_id: title,
                    signal: Signal::Recommended,
                    base: RECOMMENDED - pos as f32,
                    profile,
                    profile_name: name,
                    show: None,
                });
            }
        }
    }

    // Shows only followed (watchlist, recommended): their first unwatched episodes, and arrivals.
    follow.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then(b.3.total_cmp(&a.3)));
    follow.dedup_by_key(|f| (f.0, f.1));
    let pairs: Vec<(i64, i64)> = follow.iter().map(|f| (f.0, f.1)).collect();
    let rows = episode_rows(pool, &pairs).await?;
    let how: HashMap<(i64, i64), (Signal, f32)> =
        follow.iter().map(|f| ((f.0, f.1), (f.2, f.3))).collect();
    for eps in per_show(&rows) {
        let key = (eps[0].profile_id, eps[0].show_id);
        wants.extend(show_wants(eps, how.get(&key).copied(), now, o));
    }

    let mut list = merge(wants);
    mark_local(pool, &mut list).await?;
    Ok(list)
}

/// Which `(profile, movie)` of the watchlist the profile has not finished.
async fn unwatched_movies(
    pool: &PgPool,
    listed: &[(i64, String, i64, String)],
    movies: &[i64],
) -> Result<HashSet<(i64, i64)>, ApiError> {
    if movies.is_empty() {
        return Ok(HashSet::new());
    }
    let done: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT profile_id, title_id FROM watch_state WHERE played AND title_id = ANY($1)",
    )
    .bind(movies)
    .fetch_all(pool)
    .await?;
    let done: HashSet<(i64, i64)> = done.into_iter().collect();
    // a movie with no available file has nothing to copy
    let have: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT title_id FROM files WHERE state = 'available' AND title_id = ANY($1)",
    )
    .bind(movies)
    .fetch_all(pool)
    .await?;
    let have: HashSet<i64> = have.into_iter().collect();
    Ok(listed
        .iter()
        .filter(|l| l.3 == "movie" && have.contains(&l.2) && !done.contains(&(l.0, l.2)))
        .map(|l| (l.0, l.2))
        .collect())
}

/// Each profile's best Discover picks, best first: `(profile, name, title, is_show, position)`.
async fn recommendations(
    pool: &PgPool,
    profiles: &BTreeSet<i64>,
    per_profile: usize,
    now: DateTime<Utc>,
) -> Result<Vec<(i64, String, i64, bool, usize)>, ApiError> {
    if profiles.is_empty() {
        return Ok(vec![]);
    }
    let ids: Vec<i64> = profiles.iter().copied().collect();
    let names: HashMap<i64, String> =
        sqlx::query_as::<_, (i64, String)>("SELECT id, name FROM profiles WHERE id = ANY($1)")
            .bind(&ids)
            .fetch_all(pool)
            .await?
            .into_iter()
            .collect();
    let u = crate::discover::universe(pool).await?;
    let seed = (now.timestamp() / 86_400) as u64;
    let mut out = Vec::new();
    for p in ids {
        let sig = crate::discover::signals(pool, crate::ProfileId(p)).await?;
        let ranked = crate::discover::rank(&u, &sig, &|_| true, seed);
        for (pos, s) in ranked.into_iter().take(per_profile).enumerate() {
            if let Some(it) = u.get(s.id) {
                out.push((
                    p,
                    names.get(&p).cloned().unwrap_or_default(),
                    s.id,
                    it.show,
                    pos,
                ));
            }
        }
    }
    Ok(out)
}

/// Flags candidates that already have an available file on a local source.
async fn mark_local(pool: &PgPool, list: &mut [Candidate]) -> Result<(), ApiError> {
    let ids: Vec<i64> = list.iter().map(|c| c.title_id).collect();
    let local: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT f.title_id FROM files f JOIN sources s ON s.id = f.source_id
         WHERE s.kind = 'local' AND f.state = 'available' AND f.title_id = ANY($1)",
    )
    .bind(&ids)
    .fetch_all(pool)
    .await?;
    let local: HashSet<i64> = local.into_iter().collect();
    for c in list {
        c.already_local = local.contains(&c.title_id);
    }
    Ok(())
}

/// Tells the cached copies still on the list why they are there and how much they are worth, and
/// when they were last wanted. Kept copies are left alone. Returns how many were refreshed.
pub async fn refresh_copies(
    pool: &PgPool,
    list: &[Candidate],
    now: DateTime<Utc>,
) -> Result<u64, ApiError> {
    if list.is_empty() {
        return Ok(0);
    }
    let ids: Vec<i64> = list.iter().map(|c| c.title_id).collect();
    let scores: Vec<f32> = list.iter().map(|c| c.score).collect();
    let reasons: Vec<String> = list.iter().map(|c| c.reason.clone()).collect();
    let r = sqlx::query(
        "UPDATE local_copies lc SET score = c.score, reason = c.reason, wanted_at = $4
         FROM unnest($1::bigint[], $2::real[], $3::text[]) AS c(title_id, score, reason)
         WHERE lc.title_id = c.title_id AND lc.kind = 'cached'",
    )
    .bind(&ids)
    .bind(&scores)
    .bind(&reasons)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(r.rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000 + day * 86_400, 0).unwrap()
    }

    #[allow(clippy::too_many_arguments)]
    fn ep(
        profile: i64,
        name: &str,
        season: i64,
        id: i64,
        played: bool,
        pos: i64,
        touched: Option<DateTime<Utc>>,
        added: Option<DateTime<Utc>>,
    ) -> EpisodeRow {
        EpisodeRow {
            profile_id: profile,
            profile_name: name.into(),
            show_id: 1,
            show_name: "Lost".into(),
            season_id: season,
            episode_id: id,
            played,
            position_ms: pos,
            last_played: touched,
            updated_at: touched,
            added_at: added,
        }
    }

    fn ids(w: &[Want], s: Signal) -> Vec<i64> {
        w.iter()
            .filter(|w| w.signal == s)
            .map(|w| w.title_id)
            .collect()
    }

    #[test]
    fn next_up_is_the_next_three_unwatched_after_the_last_watched() {
        let now = at(10);
        let t = Some(at(9));
        let eps = vec![
            ep(1, "Joe", 100, 1, true, 0, Some(at(8)), None),
            ep(1, "Joe", 100, 2, true, 0, t, None),
            ep(1, "Joe", 100, 3, false, 0, None, None),
            ep(1, "Joe", 100, 4, false, 0, None, None),
            ep(1, "Joe", 100, 5, false, 0, None, None),
            ep(1, "Joe", 100, 6, false, 0, None, None),
        ];
        let w = show_wants(&eps, None, now, &Options::default());
        assert_eq!(ids(&w, Signal::NextUp), vec![3, 4, 5]);
        assert!(
            w[0].base > w[1].base && w[1].base > w[2].base,
            "the nearest is wanted first"
        );
        assert!(ids(&w, Signal::PlayingNow).is_empty());
    }

    #[test]
    fn an_episode_in_progress_comes_first_and_playing_now_adds_the_season() {
        let now = at(10);
        // stopped half way yesterday: next up, the half-watched one first
        let eps = vec![
            ep(1, "Joe", 100, 1, true, 0, Some(at(8)), None),
            ep(1, "Joe", 100, 2, false, 600_000, Some(at(9)), None),
            ep(1, "Joe", 100, 3, false, 0, None, None),
        ];
        let w = show_wants(&eps, None, now, &Options::default());
        assert_eq!(ids(&w, Signal::NextUp), vec![2, 3]);
        assert!(w.iter().find(|w| w.title_id == 2).unwrap().base > NEXT_UP);
        // the same position updated two minutes ago: playing now, and the rest of the season
        let live = now - Duration::minutes(2);
        let mut eps = eps;
        eps[1].updated_at = Some(live);
        eps[1].last_played = Some(live);
        eps.push(ep(1, "Joe", 200, 4, false, 0, None, None));
        let w = show_wants(&eps, None, now, &Options::default());
        assert_eq!(
            ids(&w, Signal::PlayingNow),
            vec![2, 3],
            "the rest of the season, not the next one"
        );
        assert!(ids(&w, Signal::NextUp).is_empty());
        assert_eq!(w[0].base, PLAYING_NOW);
    }

    #[test]
    fn a_show_nobody_touched_for_n_days_is_not_next_up() {
        let eps = vec![
            ep(1, "Joe", 100, 1, true, 0, Some(at(0)), None),
            ep(1, "Joe", 100, 2, false, 0, None, None),
        ];
        let o = Options::default();
        assert_eq!(show_wants(&eps, None, at(29), &o).len(), 1);
        assert!(show_wants(&eps, None, at(31), &o).is_empty());
        let fresh = show_wants(&eps, None, at(1), &o)[0].base;
        let older = show_wants(&eps, None, at(25), &o)[0].base;
        assert!(fresh > older, "less wanted the longer it sits");
        let o = Options {
            stale_days: 60,
            ..o
        };
        assert_eq!(
            show_wants(&eps, None, at(31), &o).len(),
            1,
            "the setting decides"
        );
    }

    #[test]
    fn new_arrivals_in_followed_shows_and_first_episodes_of_a_watchlisted_one() {
        let now = at(10);
        // watched episode 1; episode 3 arrived two days ago
        let eps = vec![
            ep(1, "Joe", 100, 1, true, 0, Some(at(9)), Some(at(0))),
            ep(1, "Joe", 100, 2, false, 0, None, Some(at(-30))),
            ep(1, "Joe", 100, 3, false, 0, None, Some(at(8))),
        ];
        let w = show_wants(&eps, None, now, &Options::default());
        assert_eq!(ids(&w, Signal::NewEpisode), vec![3]);
        assert_eq!(ids(&w, Signal::NextUp), vec![2, 3]);
        // not started, on the watchlist: the first two, no "next up"
        let eps = vec![
            ep(2, "Sam", 100, 1, false, 0, None, Some(at(0))),
            ep(2, "Sam", 100, 2, false, 0, None, Some(at(0))),
            ep(2, "Sam", 100, 3, false, 0, None, Some(at(0))),
        ];
        let w = show_wants(
            &eps,
            Some((Signal::Watchlist, WATCHLIST)),
            now,
            &Options::default(),
        );
        assert_eq!(ids(&w, Signal::Watchlist), vec![1, 2]);
        // a show that nobody started and nobody follows wants nothing
        assert!(show_wants(&eps, None, now, &Options::default()).is_empty());
    }

    fn want(title: i64, signal: Signal, base: f32, profile: i64, name: &str) -> Want {
        Want {
            title_id: title,
            signal,
            base,
            profile,
            profile_name: name.into(),
            show: Some("Lost".into()),
        }
    }

    #[test]
    fn several_profiles_and_signals_score_higher_and_read_plainly() {
        let c = merge(vec![
            want(1, Signal::Watchlist, WATCHLIST, 1, "Joe"),
            want(2, Signal::Watchlist, WATCHLIST, 1, "Joe"),
            want(2, Signal::Watchlist, WATCHLIST, 2, "Sam"),
            want(2, Signal::Watchlist, WATCHLIST, 3, "Kim"),
            want(3, Signal::NextUp, NEXT_UP, 1, "Joe"),
            want(3, Signal::Recommended, RECOMMENDED, 1, "Joe"),
            want(4, Signal::NextUp, NEXT_UP, 1, "Joe"),
            want(4, Signal::NextUp, NEXT_UP, 2, "Sam"),
            want(5, Signal::NewEpisode, NEW_EPISODE, 1, "Joe"),
            want(6, Signal::PlayingNow, PLAYING_NOW, 1, "Joe"),
            want(6, Signal::NextUp, NEXT_UP, 1, "Joe"),
        ]);
        let order: Vec<i64> = c.iter().map(|c| c.title_id).collect();
        assert_eq!(order, vec![6, 4, 3, 2, 5, 1], "{c:?}");
        let by = |id: i64| c.iter().find(|c| c.title_id == id).unwrap();
        assert_eq!(by(1).reason, "On Joe's watchlist");
        assert_eq!(by(2).reason, "On 3 watchlists");
        assert_eq!(by(2).score, WATCHLIST + 2.0 * EXTRA_PROFILE);
        assert_eq!(by(3).reason, "Next up for Joe");
        assert_eq!(by(3).score, NEXT_UP + ALSO);
        assert_eq!(by(4).reason, "Next up for Joe and Sam");
        assert_eq!(by(5).reason, "New episode of Lost for Joe");
        assert_eq!(by(6).reason, "Playing now");
        assert!(by(6).playing && !by(5).playing);
        assert_eq!(
            names_phrase(&["A", "B", "C"].map(String::from).into()),
            "A and 2 others"
        );
    }

    #[test]
    fn slow_and_limited_sources_are_worth_more() {
        assert_eq!(source_weight(false, false), 1.0);
        assert!(source_weight(true, false) > 1.0);
        assert!(source_weight(true, true) > source_weight(true, false));
    }
}
