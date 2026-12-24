//! "Missing seasons and episodes": what TMDB says has aired for a show against the episodes the
//! library has files for, and the open requests that cover the gap. TMDB's season and episode
//! lists are cached in `tmdb_show_cache` and refreshed at most daily.

use std::collections::{HashMap, HashSet};

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;
use tachyon_metadata::TmdbClient;

use crate::{ApiError, ApiState, Authed};

const STILL: &str = "https://image.tmdb.org/t/p/w300";

pub(crate) fn router() -> Router<ApiState> {
    Router::new().route("/titles/:id/missing", get(missing))
}

/// One episode of a request: `{season, episode}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct Ep {
    pub season: i32,
    pub episode: i32,
}

/// What a request asks for: a whole season or a single episode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Part {
    Season(i32),
    Episode(i32, i32),
}

impl Part {
    pub fn key(self) -> String {
        match self {
            Part::Season(s) => format!("S{s}"),
            Part::Episode(s, e) => format!("S{s}E{e}"),
        }
    }
}

/// The parts of a request. `seasons: None` with no episodes means the whole show (no parts).
pub(crate) fn request_parts(seasons: Option<&[i32]>, episodes: &[Ep]) -> Vec<Part> {
    seasons
        .unwrap_or_default()
        .iter()
        .map(|s| Part::Season(*s))
        .chain(episodes.iter().map(|e| Part::Episode(e.season, e.episode)))
        .collect()
}

/// Which parts already have files. A season is done when every aired episode of it is present
/// (any episode, when TMDB's list isn't known); an episode when it is present.
pub(crate) fn done_parts(
    parts: &[Part],
    present: &HashSet<(i32, i32)>,
    aired: &HashMap<i32, Vec<i32>>,
) -> Vec<Part> {
    parts
        .iter()
        .copied()
        .filter(|p| match *p {
            Part::Episode(s, e) => present.contains(&(s, e)),
            Part::Season(s) => match aired.get(&s).filter(|v| !v.is_empty()) {
                Some(eps) => eps.iter().all(|e| present.contains(&(s, *e))),
                None => present.iter().any(|(ps, _)| *ps == s),
            },
        })
        .collect()
}

/// Folds a new request's parts into the user's earlier open request for the same show. `old` is
/// `(seasons, episodes)` of an open request; `None` when there is none (or it's closed).
/// `(None, [])` is "everything".
pub(crate) fn merge_parts(
    old: Option<(Option<Vec<i32>>, Vec<Ep>)>,
    seasons: Option<Vec<i32>>,
    episodes: Vec<Ep>,
) -> (Option<Vec<i32>>, Vec<Ep>) {
    let new_all = seasons.is_none() && episodes.is_empty();
    let (mut s, mut e) = (seasons.unwrap_or_default(), episodes);
    if let Some((os, oe)) = old {
        if os.is_none() && oe.is_empty() || new_all {
            return (None, Vec::new());
        }
        s.extend(os.unwrap_or_default());
        e.extend(oe);
    }
    s.sort_unstable();
    s.dedup();
    e.retain(|x| !s.contains(&x.season));
    e.sort_unstable();
    e.dedup();
    (if s.is_empty() { None } else { Some(s) }, e)
}

// ---- TMDB cache ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct CachedEp {
    pub episode: i32,
    pub name: Option<String>,
    pub air_date: Option<String>,
    pub still: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct CachedSeason {
    pub number: i32,
    pub name: Option<String>,
    pub air_date: Option<String>,
    pub episodes: Vec<CachedEp>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub(crate) struct ShowData {
    pub seasons: Vec<CachedSeason>,
}

fn aired(air_date: &Option<String>, today: &str) -> bool {
    air_date
        .as_deref()
        .is_some_and(|d| !d.is_empty() && d <= today)
}

impl ShowData {
    /// Season number to its aired episode numbers.
    pub fn aired_map(&self, today: &str) -> HashMap<i32, Vec<i32>> {
        self.seasons
            .iter()
            .map(|s| {
                (
                    s.number,
                    s.episodes
                        .iter()
                        .filter(|e| aired(&e.air_date, today))
                        .map(|e| e.episode)
                        .collect(),
                )
            })
            .collect()
    }
}

/// TMDB's seasons (> 0) and episodes for a show, from the cache when it is under a day old,
/// else fetched (a failed fetch falls back to a stale copy). `None` without TMDB or a copy.
pub(crate) async fn show_data(
    pool: &PgPool,
    tmdb: Option<&TmdbClient>,
    tmdb_id: i64,
) -> Result<Option<ShowData>, ApiError> {
    let row: Option<(Value, bool)> = sqlx::query_as("SELECT data, fetched_at > now() - interval '1 day' FROM tmdb_show_cache WHERE tmdb_id = $1").bind(tmdb_id).fetch_optional(pool).await?;
    let stale = row
        .as_ref()
        .and_then(|(v, _)| serde_json::from_value::<ShowData>(v.clone()).ok());
    if let (Some(d), Some((_, true))) = (&stale, &row) {
        return Ok(Some(d.clone()));
    }
    let Some(tmdb) = tmdb else { return Ok(stale) };
    match fetch(tmdb, tmdb_id).await {
        Ok(d) => {
            sqlx::query("INSERT INTO tmdb_show_cache (tmdb_id, data) VALUES ($1, $2) ON CONFLICT (tmdb_id) DO UPDATE SET data = EXCLUDED.data, fetched_at = now()")
                .bind(tmdb_id)
                .bind(serde_json::to_value(&d).unwrap_or_default())
                .execute(pool)
                .await?;
            Ok(Some(d))
        }
        Err(_) if stale.is_some() => Ok(stale),
        Err(e) => Err(e),
    }
}

async fn fetch(tmdb: &TmdbClient, id: i64) -> Result<ShowData, ApiError> {
    let err = |e: tachyon_metadata::tmdb::TmdbError| match e {
        tachyon_metadata::tmdb::TmdbError::Status(404, _) => {
            ApiError::not_found("TMDB has no such show")
        }
        e => ApiError::bad_gateway(&format!("TMDB: {e}")),
    };
    let d = tmdb.tv(id).await.map_err(err)?;
    let mut seasons = Vec::new();
    for s in d.seasons.iter().filter(|s| s.season_number > 0) {
        let sd = tmdb.season(id, s.season_number).await.map_err(err)?;
        seasons.push(CachedSeason {
            number: s.season_number,
            name: sd.name.clone().or_else(|| s.name.clone()),
            air_date: sd.air_date.clone().or_else(|| s.air_date.clone()),
            episodes: sd
                .episodes
                .iter()
                .map(|e| CachedEp {
                    episode: e.episode_number,
                    name: e.name.clone(),
                    air_date: e.air_date.clone(),
                    still: e.still_path.clone(),
                })
                .collect(),
        });
    }
    seasons.sort_by_key(|s| s.number);
    Ok(ShowData { seasons })
}

/// `(season, episode)` pairs of a show (by TMDB id) that have an available file. One file can hold
/// several ("S01E01-E02"), and the show can be in the library twice (a second entry that has its
/// IMDb id but couldn't get the TMDB id, because the first has it): both count.
pub(crate) async fn present_episodes(
    pool: &PgPool,
    tmdb_id: i64,
) -> Result<HashSet<(i32, i32)>, ApiError> {
    let rows: Vec<(i32, i32, Option<Value>)> = sqlx::query_as(
        "WITH main AS (SELECT id, imdb_id FROM titles WHERE kind = 'show' AND tmdb_id = $1),
              shows AS (SELECT id FROM main
                        UNION SELECT t.id FROM titles t JOIN main m ON t.imdb_id = m.imdb_id WHERE t.kind = 'show' AND t.tmdb_id IS NULL)
         SELECT DISTINCT se.season_number, e.episode_number,
                CASE WHEN jsonb_typeof(f.release->'episodes') = 'array' THEN f.release->'episodes' END
         FROM shows sh
         JOIN titles se ON se.parent_id = sh.id AND se.kind = 'season'
         JOIN titles e ON e.parent_id = se.id AND e.kind = 'episode'
         JOIN files f ON f.title_id = e.id AND f.state = 'available'
         WHERE se.season_number IS NOT NULL AND e.episode_number IS NOT NULL AND NOT e.lang_hidden",
    )
    .bind(tmdb_id)
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .flat_map(|(season, episode, held)| {
            in_file(episode, held).into_iter().map(move |e| (season, e))
        })
        .collect())
}

/// The episodes a file filed under `episode` holds. Its name is only believed when it starts with
/// that same number (anime counts from the start of the show instead).
fn in_file(episode: i32, held: Option<Value>) -> Vec<i32> {
    held.and_then(|v| serde_json::from_value::<Vec<i32>>(v).ok())
        .filter(|h| h.first() == Some(&episode))
        .unwrap_or_else(|| vec![episode])
}

/// Episodes the library has files for that are hidden for their language (counted as missing
/// above), with the languages their copies are in: `(season, episode)` to ISO 639-1 codes.
pub(crate) async fn hidden_episodes(
    pool: &PgPool,
    tmdb_id: i64,
) -> Result<HashMap<(i32, i32), Vec<String>>, ApiError> {
    let rows: Vec<(i32, i32, Vec<String>)> = sqlx::query_as(
        "SELECT se.season_number, e.episode_number, e.lang_found FROM titles sh
         JOIN titles se ON se.parent_id = sh.id AND se.kind = 'season'
         JOIN titles e ON e.parent_id = se.id AND e.kind = 'episode'
         WHERE sh.tmdb_id = $1 AND sh.kind = 'show' AND se.season_number IS NOT NULL AND e.lang_hidden AND e.kind = 'episode'",
    )
    .bind(tmdb_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|(s, e, f)| ((s, e), f)).collect())
}

/// "Only in German", "Only in German and French".
pub(crate) fn only_in(found: &[String]) -> String {
    if found.is_empty() {
        return "Only in another language".into();
    }
    format!(
        "Only in {}",
        found
            .iter()
            .map(|c| crate::languages::lang_name(c))
            .collect::<Vec<_>>()
            .join(" and ")
    )
}

// ---- the endpoint -------------------------------------------------------------------------

/// The report: seasons with what's missing, the next unaired episode.
pub(crate) fn report(
    show: &ShowData,
    present: &HashSet<(i32, i32)>,
    hidden: &HashMap<(i32, i32), Vec<String>>,
    today: &str,
) -> Value {
    let mut upcoming: Option<(String, i32, i32, Option<String>)> = None;
    let mut seasons = Vec::new();
    // Seasons TMDB knows of that have nothing out yet: they can be requested ahead.
    let mut coming = Vec::new();
    for s in &show.seasons {
        let mut have = 0;
        let mut total = 0;
        let mut missing = Vec::new();
        for e in &s.episodes {
            if !aired(&e.air_date, today) {
                if let Some(d) = e.air_date.as_deref().filter(|d| !d.is_empty()) {
                    if upcoming
                        .as_ref()
                        .is_none_or(|u| (d, s.number, e.episode) < (u.0.as_str(), u.1, u.2))
                    {
                        upcoming = Some((d.to_string(), s.number, e.episode, e.name.clone()));
                    }
                }
                continue;
            }
            total += 1;
            if present.contains(&(s.number, e.episode)) {
                have += 1;
            } else {
                let mut m = json!({ "episode": e.episode, "name": e.name, "airDate": e.air_date, "still": e.still.as_ref().map(|p| format!("{STILL}{p}")) });
                if let Some(f) = hidden.get(&(s.number, e.episode)) {
                    m["reason"] = json!(only_in(f));
                }
                missing.push(m);
            }
        }
        if total == 0 {
            if s.number > 0 {
                coming.push(json!({ "number": s.number, "name": s.name, "airDate": s.air_date, "announced": true }));
            }
            continue;
        }
        // Every missing episode is one the library has in a language nobody here wants.
        let reason =
            (!missing.is_empty() && missing.iter().all(|m| m["reason"].is_string())).then(|| {
                let mut langs: Vec<String> = s
                    .episodes
                    .iter()
                    .filter_map(|e| hidden.get(&(s.number, e.episode)))
                    .flatten()
                    .cloned()
                    .collect();
                langs.sort();
                langs.dedup();
                only_in(&langs)
            });
        let mut season = json!({
            "number": s.number, "name": s.name, "airDate": s.air_date, "episodeCount": total, "haveCount": have,
            "wholeSeasonMissing": have == 0, "missing": missing,
        });
        if let Some(r) = reason {
            season["reason"] = json!(r);
        }
        seasons.push(season);
    }
    let upcoming =
        upcoming.map(|(d, s, e, n)| json!({ "season": s, "episode": e, "name": n, "airDate": d }));
    json!({ "seasons": seasons, "upcoming": upcoming, "upcomingSeasons": coming })
}

/// A show that is still being made with no next season listed yet: the next season, unannounced,
/// so it can be requested now and fetched when it airs.
pub(crate) fn add_next_season(report: &mut Value, show: &ShowData, status: Option<&str>) {
    let returning = matches!(
        status,
        Some("Returning Series" | "In Production" | "Planned")
    );
    let coming = report["upcomingSeasons"]
        .as_array()
        .is_some_and(|c| !c.is_empty());
    if !returning || coming {
        return;
    }
    let next = show.seasons.iter().map(|s| s.number).max().unwrap_or(0) + 1;
    report["upcomingSeasons"] =
        json!([{ "number": next, "name": null, "airDate": null, "announced": false }]);
}

/// Open requests for a show, folded together: `all` (the whole show), seasons and episodes.
pub(crate) async fn requested(pool: &PgPool, tmdb_id: i64) -> Result<Value, ApiError> {
    let rows: Vec<(Option<Value>, Option<Value>)> = sqlx::query_as("SELECT seasons, episodes FROM media_requests WHERE media_type = 'tv' AND tmdb_id = $1 AND status NOT IN ('available', 'declined')")
        .bind(tmdb_id)
        .fetch_all(pool)
        .await?;
    let mut all = false;
    let mut seasons = Vec::new();
    let mut episodes = Vec::new();
    for (s, e) in rows {
        let s: Option<Vec<i32>> = s.and_then(|v| serde_json::from_value(v).ok());
        let e: Vec<Ep> = e
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        if s.is_none() && e.is_empty() {
            all = true;
        }
        seasons.extend(s.unwrap_or_default());
        episodes.extend(e);
    }
    seasons.sort_unstable();
    seasons.dedup();
    episodes.sort_unstable();
    episodes.dedup();
    Ok(json!({ "all": all, "seasons": seasons, "episodes": episodes }))
}

async fn missing(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = crate::parse_id(&id)?;
    // A show hidden for its language is still asked about here: its episodes count as missing.
    let mut q = state.qa(&a).await?;
    q.show_hidden = true;
    q.check_title(id).await?;
    let pool = state.catalog.pool();
    let row: Option<(String, Option<i64>)> =
        sqlx::query_as("SELECT kind, tmdb_id FROM titles WHERE id = $1")
            .bind(id.0)
            .fetch_optional(pool)
            .await?;
    let Some((_, Some(tmdb_id))) = row.filter(|(k, t)| k == "show" && t.is_some()) else {
        return Err(ApiError::not_found("no TMDB match for this show"));
    };
    Ok(Json(report_by_tmdb(&state, tmdb_id).await?))
}

/// The missing report for a show by TMDB id (the library need not have it).
pub(crate) async fn report_by_tmdb(state: &ApiState, tmdb_id: i64) -> Result<Value, ApiError> {
    let pool = state.catalog.pool();
    let tmdb = state.enricher.as_deref().map(|e| e.tmdb());
    let Some(show) = show_data(pool, tmdb, tmdb_id).await? else {
        return Err(ApiError::unavailable("TMDB isn't set up on this server"));
    };
    let present = present_episodes(pool, tmdb_id).await?;
    let today = chrono::Utc::now().date_naive().to_string();
    let hidden = hidden_episodes(pool, tmdb_id).await?;
    let mut out = report(&show, &present, &hidden, &today);
    let status: Option<String> = sqlx::query_scalar(
        "SELECT metadata->>'status' FROM titles WHERE tmdb_id = $1 AND kind = 'show' AND metadata ? 'status' LIMIT 1",
    )
    .bind(tmdb_id)
    .fetch_optional(pool)
    .await?
    .flatten();
    add_next_season(&mut out, &show, status.as_deref());
    out["requested"] = requested(pool, tmdb_id).await?;
    out["tmdbId"] = json!(tmdb_id);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_can_hold_two_episodes() {
        assert_eq!(in_file(1, Some(serde_json::json!([1, 2]))), [1, 2]);
        assert_eq!(in_file(3, Some(serde_json::json!([28, 29]))), [3]);
        assert_eq!(in_file(9, None), [9]);
    }

    fn show() -> ShowData {
        let ep = |n, d: &str| CachedEp {
            episode: n,
            name: Some(format!("E{n}")),
            air_date: Some(d.into()),
            still: None,
        };
        ShowData {
            seasons: vec![
                CachedSeason {
                    number: 1,
                    name: Some("S1".into()),
                    air_date: None,
                    episodes: vec![ep(1, "2020-01-01"), ep(2, "2020-01-08")],
                },
                CachedSeason {
                    number: 2,
                    name: None,
                    air_date: None,
                    episodes: vec![ep(1, "2021-01-01"), ep(2, "2999-01-01")],
                },
            ],
        }
    }

    #[test]
    fn reports_missing_and_upcoming() {
        let present: HashSet<(i32, i32)> = [(1, 2)].into();
        let r = report(&show(), &present, &HashMap::new(), "2026-01-01");
        assert_eq!(r["seasons"][0]["haveCount"], 1);
        assert_eq!(r["seasons"][0]["missing"][0]["episode"], 1);
        assert_eq!(r["seasons"][1]["wholeSeasonMissing"], true);
        assert_eq!(
            r["seasons"][1]["episodeCount"], 1,
            "unaired episodes don't count"
        );
        assert_eq!(r["upcoming"]["episode"], 2);
    }

    #[test]
    fn unaired_and_unannounced_seasons_can_be_requested() {
        let present: HashSet<(i32, i32)> = [(1, 1), (1, 2)].into();
        // season 2 listed with nothing out yet
        let mut s = show();
        s.seasons[1].episodes.retain(|e| e.episode == 2);
        let mut r = report(&s, &present, &HashMap::new(), "2026-01-01");
        assert_eq!(r["upcomingSeasons"][0]["number"], 2);
        assert_eq!(r["upcomingSeasons"][0]["announced"], true);
        add_next_season(&mut r, &s, Some("Returning Series"));
        assert_eq!(
            r["upcomingSeasons"].as_array().unwrap().len(),
            1,
            "a listed one is enough"
        );
        // only season 1 known, still running: season 2 offered, not announced
        s.seasons.truncate(1);
        let mut r = report(&s, &present, &HashMap::new(), "2026-01-01");
        add_next_season(&mut r, &s, Some("Returning Series"));
        assert_eq!(r["upcomingSeasons"][0]["number"], 2);
        assert_eq!(r["upcomingSeasons"][0]["announced"], false);
        // ended: nothing to wait for
        let mut r = report(&s, &present, &HashMap::new(), "2026-01-01");
        add_next_season(&mut r, &s, Some("Ended"));
        assert_eq!(r["upcomingSeasons"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn hidden_episodes_carry_a_reason() {
        let present: HashSet<(i32, i32)> = [(1, 2)].into();
        let hidden: HashMap<(i32, i32), Vec<String>> = [
            ((1, 1), vec!["de".to_string()]),
            ((2, 1), vec!["de".to_string(), "fr".to_string()]),
        ]
        .into();
        let r = report(&show(), &present, &hidden, "2026-01-01");
        assert_eq!(r["seasons"][0]["missing"][0]["reason"], "Only in German");
        assert_eq!(r["seasons"][0]["reason"], "Only in German");
        assert_eq!(r["seasons"][1]["reason"], "Only in German and French");
        let none = report(&show(), &present, &HashMap::new(), "2026-01-01");
        assert!(none["seasons"][0]["missing"][0]["reason"].is_null());
        assert!(none["seasons"][0]["reason"].is_null());
    }

    #[test]
    fn parts_complete_when_files_arrive() {
        let aired = show().aired_map("2026-01-01");
        let parts = request_parts(
            Some(&[1]),
            &[Ep {
                season: 2,
                episode: 1,
            }],
        );
        let mut present: HashSet<(i32, i32)> = [(1, 1)].into();
        assert!(done_parts(&parts, &present, &aired).is_empty());
        present.insert((1, 2));
        assert_eq!(done_parts(&parts, &present, &aired), vec![Part::Season(1)]);
        present.insert((2, 1));
        assert_eq!(done_parts(&parts, &present, &aired).len(), 2);
    }

    #[test]
    fn merging_requests() {
        let e = |s, e| Ep {
            season: s,
            episode: e,
        };
        assert_eq!(
            merge_parts(None, Some(vec![2]), vec![]),
            (Some(vec![2]), vec![])
        );
        assert_eq!(
            merge_parts(
                Some((Some(vec![2]), vec![e(1, 3)])),
                Some(vec![1]),
                vec![e(3, 1)]
            ),
            (Some(vec![1, 2]), vec![e(3, 1)])
        );
        assert_eq!(
            merge_parts(Some((None, vec![])), Some(vec![2]), vec![]),
            (None, vec![]),
            "an everything request stays everything"
        );
        assert_eq!(
            merge_parts(Some((Some(vec![1]), vec![])), None, vec![]),
            (None, vec![])
        );
        assert_eq!(
            merge_parts(Some((None, vec![e(1, 1)])), None, vec![e(1, 1), e(1, 2)]),
            (None, vec![e(1, 1), e(1, 2)])
        );
    }
}
