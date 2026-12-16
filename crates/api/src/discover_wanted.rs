//! Search Discover's "not here yet" rows: films and shows TMDB pairs with what a profile likes
//! that the library doesn't have, to request. Discovery that only shows the library shows
//! people what they have already found. Home stays ready to play: these are for Search only.
//!
//! Where they come from: TMDB's recommendations for the profile's strongest seeds (what it
//! loved or watched, and what it watched on other services: `history_import`); with a genre chip, TMDB's most popular titles in that genre; with nothing
//! to go on yet, what is trending this week. Only for profiles that may request (never a kids
//! profile), and each TMDB answer is kept a day.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::discover::{Signals, Universe, GENRES};
use crate::{ApiError, ApiState, Authed};

/// A row of titles to request, shown after the library row at `after` (0: before the first).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RequestRow {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub after: usize,
    pub items: Vec<RequestSuggestion>,
}

/// A film or show the library doesn't have. Opens the same details-and-request page as a
/// search result that isn't in the library.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RequestSuggestion {
    /// "movie" or "tv".
    pub media_type: String,
    pub tmdb_id: i64,
    pub title: String,
    pub year: Option<i32>,
    pub poster: Option<String>,
    /// Someone here has already asked for it.
    pub requested: bool,
}

/// Rows at most, and titles in each.
const ROWS: usize = 2;
const PER_ROW: usize = 15;
/// How long a TMDB answer is kept.
const KEEP: Duration = Duration::from_secs(24 * 3600);

/// TMDB genre ids for each Discover genre chip: (movies, shows). Missing where TMDB has none.
pub(crate) fn tmdb_genres(id: &str) -> (Option<&'static str>, Option<&'static str>) {
    match id {
        "comedy" => (Some("35"), Some("35")),
        "drama" => (Some("18"), Some("18")),
        "crime" => (Some("80"), Some("80")),
        "scifi" => (Some("878"), Some("10765")),
        "thriller" => (Some("53"), None),
        "action" => (Some("28|12"), Some("10759")),
        "animation" => (Some("16"), Some("16")),
        "mystery" => (Some("9648"), Some("9648")),
        "horror" => (Some("27"), None),
        "fantasy" => (Some("14"), Some("10765")),
        "romance" => (Some("10749"), None),
        "family" => (Some("10751"), Some("10751")),
        "history" => (Some("36"), Some("10768")),
        "documentary" => (Some("99"), Some("99")),
        "music" => (Some("10402"), None),
        "reality" => (None, Some("10764")),
        _ => (None, None),
    }
}

/// One TMDB GET, kept a day (the same seeds come up for every Search a profile opens).
pub(crate) async fn tmdb_get(
    state: &ApiState,
    path: &str,
    query: &[(&str, &str)],
) -> Option<Value> {
    type Cache = Mutex<HashMap<String, (Instant, Value)>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let key = format!("{path}?{query:?}");
    if let Some((at, v)) = cache.lock().unwrap().get(&key) {
        if at.elapsed() < KEEP {
            return Some(v.clone());
        }
    }
    let tmdb = state.enricher.as_deref()?.tmdb();
    let v = tmdb.get_json(path, query).await.ok()?;
    let mut c = cache.lock().unwrap();
    if c.len() > 2000 {
        c.retain(|_, (at, _)| at.elapsed() < KEEP);
    }
    c.insert(key, (Instant::now(), v.clone()));
    Some(v)
}

/// TMDB's results as suggestions (`tv`: what they are when TMDB doesn't say).
pub(crate) fn suggestions(state: &ApiState, v: &Value, tv: Option<bool>) -> Vec<RequestSuggestion> {
    let Some(tmdb) = state.enricher.as_deref().map(|e| e.tmdb()) else {
        return vec![];
    };
    v.get("results")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|r| !r.get("adult").and_then(Value::as_bool).unwrap_or(false))
        .filter_map(|r| {
            let s = |k: &str| {
                r.get(k)
                    .and_then(Value::as_str)
                    .filter(|x| !x.is_empty())
                    .map(str::to_string)
            };
            let show = match (r.get("media_type").and_then(Value::as_str), tv) {
                (Some("tv"), _) => true,
                (Some("movie"), _) => false,
                (Some(_), _) => return None,
                (None, Some(t)) => t,
                (None, None) => return None,
            };
            let date = s("release_date").or_else(|| s("first_air_date"));
            Some(RequestSuggestion {
                media_type: if show { "tv" } else { "movie" }.into(),
                tmdb_id: r.get("id")?.as_i64()?,
                title: s("title").or_else(|| s("name"))?,
                year: date.and_then(|d| d.get(..4)?.parse().ok()),
                // a suggestion without a poster is hard to want
                poster: Some(tmdb.image_url("w342", &s("poster_path")?)),
                requested: false,
            })
        })
        .collect()
}

/// Two lists, one item from each in turn.
fn interleave<T>(a: Vec<T>, b: Vec<T>) -> Vec<T> {
    let mut out = Vec::with_capacity(a.len() + b.len());
    let (mut a, mut b) = (a.into_iter(), b.into_iter());
    loop {
        match (a.next(), b.next()) {
            (None, None) => break,
            (x, y) => out.extend(x.into_iter().chain(y)),
        }
    }
    out
}

/// The rows, for a page with `library_rows` rows of its own. Empty when this profile can't
/// request, or TMDB isn't set up or can't be reached: Discover works without them.
pub async fn rows(
    state: &ApiState,
    a: &Authed,
    u: &Universe,
    sig: &Signals,
    genre: Option<usize>,
    names: &HashMap<i64, String>,
    library_rows: usize,
) -> Result<Vec<RequestRow>, ApiError> {
    let (movies, series) = crate::requests::requestable_kinds(state, a).await?;
    if !(movies || series) || state.enricher.is_none() {
        return Ok(vec![]);
    }
    // (id, title, subtitle, items)
    let mut planned: Vec<(String, String, String, Vec<RequestSuggestion>)> = vec![];
    if let Some(g) = genre {
        let (key, name, _) = GENRES[g];
        let (mg, tg) = tmdb_genres(key);
        let mut film = vec![];
        let mut tv = vec![];
        if let Some(mg) = mg.filter(|_| movies) {
            let q = [
                ("with_genres", mg),
                ("sort_by", "popularity.desc"),
                ("vote_count.gte", "300"),
            ];
            if let Some(v) = tmdb_get(state, "/discover/movie", &q).await {
                film = suggestions(state, &v, Some(false));
            }
        }
        if let Some(tg) = tg.filter(|_| series) {
            let q = [
                ("with_genres", tg),
                ("sort_by", "popularity.desc"),
                ("vote_count.gte", "150"),
            ];
            if let Some(v) = tmdb_get(state, "/discover/tv", &q).await {
                tv = suggestions(state, &v, Some(true));
            }
        }
        planned.push((
            format!("request-genre-{key}"),
            format!("{name} you don't have yet"),
            "Not on the server: ask for one".into(),
            interleave(film, tv),
        ));
    } else {
        // the strongest seeds first: what it loved, then what it watched
        let mut seeds: Vec<(i64, f32)> = sig.seeds.iter().filter(|s| s.1 > 0.0).copied().collect();
        seeds.sort_by(|x, y| {
            (sig.loved.contains(&y.0), y.1)
                .partial_cmp(&(sig.loved.contains(&x.0), x.1))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        // one row is kept for what it watched on other services, when it imported any
        let from_library = if sig.outside.is_empty() {
            ROWS
        } else {
            ROWS - 1
        };
        for (id, _) in seeds {
            if planned.len() >= from_library {
                break;
            }
            let Some(it) = u.get(id) else { continue };
            let Some(tmdb) = it.tmdb else { continue };
            if (it.show && !series) || (!it.show && !movies) {
                continue;
            }
            let path = format!(
                "/{}/{tmdb}/recommendations",
                if it.show { "tv" } else { "movie" }
            );
            let Some(v) = tmdb_get(state, &path, &[]).await else {
                continue;
            };
            let items = suggestions(state, &v, Some(it.show));
            let name = names.get(&id).cloned().unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            planned.push((
                format!("request-like-{id}"),
                format!("More like {name}"),
                "Not on the server yet: ask for one".into(),
                items,
            ));
        }
        for (show, tmdb, name, _) in &sig.outside {
            if planned.len() >= ROWS {
                break;
            }
            if (*show && !series) || (!*show && !movies) {
                continue;
            }
            let path = format!(
                "/{}/{tmdb}/recommendations",
                if *show { "tv" } else { "movie" }
            );
            let Some(v) = tmdb_get(state, &path, &[]).await else {
                continue;
            };
            planned.push((
                format!(
                    "request-outside-{}-{tmdb}",
                    if *show { "tv" } else { "movie" }
                ),
                format!("Because you watched {name}"),
                "Not on the server yet: ask for one".into(),
                suggestions(state, &v, Some(*show)),
            ));
        }
        if planned.is_empty() {
            if let Some(v) = tmdb_get(state, "/trending/all/week", &[]).await {
                planned.push((
                    "request-trending".into(),
                    "Popular this week".into(),
                    "Not on the server yet: ask for one".into(),
                    suggestions(state, &v, None),
                ));
            }
        }
    }

    // not what the library has (with or without art), nothing twice, only kinds it may ask for
    let pool = state.catalog.pool();
    let all: Vec<(String, i64)> = planned
        .iter()
        .flat_map(|p| p.3.iter().map(|s| (s.media_type.clone(), s.tmdb_id)))
        .collect();
    let ids = |kind: &str| -> Vec<i64> {
        all.iter()
            .filter(|(m, _)| m == kind)
            .map(|(_, t)| *t)
            .collect()
    };
    let (film_ids, tv_ids) = (ids("movie"), ids("tv"));
    let here: HashSet<(bool, i64)> = sqlx::query_as::<_, (bool, i64)>(
        "SELECT kind = 'show', tmdb_id FROM titles
          WHERE (kind = 'movie' AND tmdb_id = ANY($1)) OR (kind = 'show' AND tmdb_id = ANY($2))",
    )
    .bind(&film_ids)
    .bind(&tv_ids)
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect();
    let asked: HashSet<(bool, i64)> = sqlx::query_as::<_, (bool, i64)>(
        "SELECT media_type = 'tv', tmdb_id FROM media_requests
          WHERE status <> 'declined'
            AND ((media_type = 'movie' AND tmdb_id = ANY($1)) OR (media_type = 'tv' AND tmdb_id = ANY($2)))",
    )
    .bind(&film_ids)
    .bind(&tv_ids)
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect();
    let mut seen: HashSet<(bool, i64)> = HashSet::new();
    let mut out = vec![];
    for (n, (id, title, subtitle, items)) in planned.into_iter().enumerate() {
        let items: Vec<RequestSuggestion> = items
            .into_iter()
            .filter(|s| if s.media_type == "tv" { series } else { movies })
            .filter_map(|mut s| {
                let key = (s.media_type == "tv", s.tmdb_id);
                // not what the library has, nor what it watched elsewhere, nor twice
                if u.has_tmdb(key.0, key.1)
                    || here.contains(&key)
                    || sig.outside_seen.contains(&key)
                    || !seen.insert(key)
                {
                    return None;
                }
                s.requested = asked.contains(&key);
                Some(s)
            })
            .take(PER_ROW)
            .collect();
        if items.len() < 3 {
            continue;
        }
        out.push(RequestRow {
            id,
            title,
            subtitle,
            // sprinkled: after the second library row, then after the fourth
            after: (1 + 2 * n + 1).min(library_rows),
            items,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interleave_takes_turns_and_keeps_the_rest() {
        assert_eq!(
            interleave(vec![1, 3, 5, 7], vec![2, 4]),
            vec![1, 2, 3, 4, 5, 7]
        );
        assert_eq!(interleave(Vec::<i32>::new(), vec![1]), vec![1]);
    }

    #[test]
    fn every_genre_chip_has_tmdb_genres() {
        for (key, _, _) in GENRES {
            let (m, t) = tmdb_genres(key);
            assert!(m.is_some() || t.is_some(), "{key} has no TMDB genre");
        }
    }
}
