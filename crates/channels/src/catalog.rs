//! Building the classified catalog snapshot from raw library rows (and loading it from Postgres).

use std::collections::BTreeMap;

use sqlx::PgPool;

use crate::classify::{classify_show, is_part_title, norm_title, rating_level, ShowFacts};
use crate::model::*;

#[derive(Debug, Clone, Default)]
pub struct RawEpisode {
    pub id: i64,
    pub season: i32,
    pub episode: i32,
    pub title: String,
    pub duration_ms: i64,
}

#[derive(Debug, Clone, Default)]
pub struct RawShow {
    pub title: String,
    pub year: Option<i32>,
    pub genres: Vec<String>,
    pub studios: Vec<String>,
    pub keywords: Vec<String>,
    pub original_language: Option<String>,
    pub rating: Option<String>,
    pub episodes: Vec<RawEpisode>,
}

#[derive(Debug, Clone, Default)]
pub struct RawMovie {
    pub id: i64,
    pub title: String,
    pub year: Option<i32>,
    pub genres: Vec<String>,
    pub rating: Option<String>,
    pub duration_ms: i64,
}

pub fn show_key(title: &str, year: Option<i32>) -> String {
    format!(
        "{}{}",
        norm_title(title),
        year.map(|y| y.to_string()).unwrap_or_default()
    )
}

impl Catalog {
    /// Classify raw rows. Shows with the same key merge; duplicate (season, episode) pairs keep the first.
    pub fn build(shows: Vec<RawShow>, movies: Vec<RawMovie>, settings: &Settings) -> Catalog {
        let mut by_key: BTreeMap<String, RawShow> = BTreeMap::new();
        for s in shows {
            let key = show_key(&s.title, s.year);
            match by_key.get_mut(&key) {
                None => {
                    by_key.insert(key, s);
                }
                Some(have) => {
                    for e in s.episodes {
                        if !have.episodes.iter().any(|x| {
                            x.season == e.season && x.episode == e.episode && e.episode != 0
                        }) {
                            have.episodes.push(e);
                        }
                    }
                }
            }
        }
        let mut out = Vec::new();
        for (key, mut s) in by_key {
            s.episodes.retain(|e| e.duration_ms > 0);
            if s.episodes.is_empty() {
                continue;
            }
            s.episodes
                .sort_by_key(|e| (e.season == 0, e.season, e.episode, e.id));
            let eps: Vec<Episode> = s
                .episodes
                .iter()
                .map(|e| Episode {
                    id: e.id,
                    s: e.season,
                    e: e.episode,
                    title: e.title.clone(),
                    duration_ms: e.duration_ms,
                    part: is_part_title(&e.title),
                })
                .collect();
            let avg = eps.iter().map(|e| e.duration_ms).sum::<i64>() as f64 / eps.len() as f64;
            let facts = ShowFacts {
                title: &s.title,
                genres: &s.genres,
                studios: &s.studios,
                keywords: &s.keywords,
                original_language: s.original_language.as_deref(),
                rating: s.rating.as_deref(),
                episodes: eps.len(),
                avg_minutes: avg / MIN as f64,
            };
            let c = classify_show(&facts, settings.override_for(&s.title));
            out.push(Show {
                key,
                title: s.title.clone(),
                year: s.year,
                genres: s.genres.clone(),
                rating: s.rating.clone(),
                episodes: eps,
                avg_duration: avg,
                c,
            });
        }
        let movies = movies
            .into_iter()
            .filter(|m| m.duration_ms > 0)
            .map(|m| Movie {
                level: rating_level(m.rating.as_deref()),
                id: m.id,
                title: m.title,
                year: m.year,
                genres: m.genres,
                rating: m.rating,
                duration_ms: m.duration_ms,
            })
            .collect();
        Catalog { shows: out, movies }
    }

    pub fn show_by_title_id(&self, episode_id: i64) -> Option<&Show> {
        self.shows
            .iter()
            .find(|s| s.episodes.iter().any(|e| e.id == episode_id))
    }

    /// A compact fingerprint used to notice that the library changed.
    pub fn fingerprint(&self) -> String {
        let eps: usize = self.shows.iter().map(|s| s.episodes.len()).sum();
        let sum: i64 = self
            .shows
            .iter()
            .flat_map(|s| s.episodes.iter().map(|e| e.id))
            .sum::<i64>()
            + self.movies.iter().map(|m| m.id).sum::<i64>();
        format!("{}:{}:{}:{}", self.shows.len(), eps, self.movies.len(), sum)
    }
}

fn strings(v: Option<&serde_json::Value>) -> Vec<String> {
    v.and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn rating_of(meta: &serde_json::Value) -> Option<String> {
    if let Some(r) = meta
        .get("contentRating")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
    {
        return Some(r.to_owned());
    }
    meta.get("certifications")
        .and_then(|v| v.as_object())
        .and_then(|o| o.values().find_map(|v| v.as_str().map(str::to_owned)))
}

/// Load playable shows (episodes with an available file) and movies from Tachyon's library.
pub async fn load_raw(pool: &PgPool) -> Result<(Vec<RawShow>, Vec<RawMovie>), sqlx::Error> {
    let shows: Vec<(i64, String, Option<i32>, serde_json::Value)> =
        sqlx::query_as("SELECT id, name, year, metadata FROM titles WHERE kind = 'show'")
            .fetch_all(pool)
            .await?;
    let mut index: BTreeMap<i64, usize> = BTreeMap::new();
    let mut raw: Vec<RawShow> = Vec::new();
    for (id, name, year, meta) in shows {
        index.insert(id, raw.len());
        let mut studios = strings(meta.get("networks"));
        studios.extend(strings(meta.get("studios")));
        if let Some(n) = meta.get("network").and_then(|v| v.as_str()) {
            studios.push(n.to_owned());
        }
        raw.push(RawShow {
            title: name,
            year,
            genres: strings(meta.get("genres")),
            studios,
            keywords: strings(meta.get("keywords")),
            original_language: meta
                .get("originalLanguage")
                .and_then(|v| v.as_str())
                .map(str::to_owned),
            rating: rating_of(&meta),
            episodes: vec![],
        });
    }
    let eps: Vec<(i64, i64, Option<i32>, i32, String, Option<i64>, Option<i64>)> = sqlx::query_as(
        "SELECT e.id, COALESCE(se.parent_id, e.parent_id), se.season_number, e.episode_number, e.name, f.duration_ms, (e.metadata->>'runtimeMs')::bigint
         FROM titles e
         LEFT JOIN titles se ON se.id = e.parent_id AND se.kind = 'season'
         JOIN LATERAL (SELECT duration_ms FROM files WHERE title_id = e.id AND state = 'available' AND NOT suppressed ORDER BY duration_ms DESC NULLS LAST LIMIT 1) f ON true
         WHERE e.kind = 'episode'",
    )
    .fetch_all(pool)
    .await?;
    for (id, show, season, ep, name, dur, rt) in eps {
        let Some(&i) = index.get(&show) else { continue };
        let d = dur.filter(|d| *d > 0).or(rt).unwrap_or(0);
        raw[i].episodes.push(RawEpisode {
            id,
            season: season.unwrap_or(0),
            episode: ep,
            title: name,
            duration_ms: d,
        });
    }
    let movies: Vec<(i64, String, Option<i32>, serde_json::Value, Option<i64>)> = sqlx::query_as(
        "SELECT m.id, m.name, m.year, m.metadata, f.duration_ms FROM titles m
         JOIN LATERAL (SELECT duration_ms FROM files WHERE title_id = m.id AND state = 'available' AND NOT suppressed ORDER BY duration_ms DESC NULLS LAST LIMIT 1) f ON true
         WHERE m.kind = 'movie'",
    )
    .fetch_all(pool)
    .await?;
    let movies = movies
        .into_iter()
        .map(|(id, name, year, meta, dur)| RawMovie {
            id,
            title: name,
            year,
            genres: strings(meta.get("genres")),
            rating: rating_of(&meta),
            duration_ms: dur
                .filter(|d| *d > 0)
                .or_else(|| meta.get("runtimeMs").and_then(|v| v.as_i64()))
                .unwrap_or(0),
        })
        .collect();
    raw.retain(|s| !s.episodes.is_empty());
    Ok((raw, movies))
}

pub async fn load(pool: &PgPool, settings: &Settings) -> Result<Catalog, sqlx::Error> {
    let (s, m) = load_raw(pool).await?;
    Ok(Catalog::build(s, m, settings))
}
