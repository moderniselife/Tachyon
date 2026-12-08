//! TMDB enrichment of catalog titles: match, details, seasons and episodes, artwork.

use std::collections::{HashMap, HashSet};

use futures::stream::{self, StreamExt};
use serde::Serialize;
use serde_json::{json, Map, Value};
use sqlx::PgPool;
use tachyon_release_parser::normalize_title;

use crate::art::{self, ArtStore};
use crate::tmdb::{self, AbsoluteMap, Details, SearchHit, SeasonDetails, TmdbClient, TmdbError};

const ART_CONCURRENCY: usize = 8;

#[derive(Debug, thiserror::Error)]
pub enum EnrichError {
    #[error(transparent)]
    Tmdb(#[from] TmdbError),
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
    /// OMDb, fanart.tv or AniList.
    #[error("{0}")]
    Source(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Matched { tmdb_id: i64 },
    NoMatch,
    /// Not a movie or show (or gone).
    Skipped,
}

/// Choose the search hit that is this title: an exact (normalised) name match, within a year of
/// the title's year when it has one, the nearest year first, then the most popular.
pub fn pick_match<'a>(hits: &'a [SearchHit], name: &str, year: Option<i32>) -> Option<&'a SearchHit> {
    let want = normalize_title(name);
    if want.is_empty() {
        return None;
    }
    hits.iter()
        .filter(|h| h.names().iter().any(|n| normalize_title(n) == want))
        .filter(|h| match (year, h.year()) {
            (Some(y), Some(hy)) => (y - hy).abs() <= 1,
            _ => true,
        })
        .min_by(|a, b| {
            let dist = |h: &SearchHit| match (year, h.year()) {
                (Some(y), Some(hy)) => (y - hy).abs(),
                _ => 0,
            };
            dist(a).cmp(&dist(b)).then(b.popularity.total_cmp(&a.popularity))
        })
}

struct Localized {
    title: Option<String>,
    overview: Option<String>,
    tagline: Option<String>,
}

#[derive(Debug, sqlx::FromRow)]
pub(crate) struct TitleRow {
    id: i64,
    kind: String,
    name: String,
    year: Option<i32>,
    tmdb_id: Option<i64>,
    metadata: Value,
}

#[derive(Debug, sqlx::FromRow)]
struct ChildRow {
    season_id: i64,
    season_number: i32,
    season_has_poster: bool,
    season_has_plex: bool,
    ep_id: Option<i64>,
    ep_number: Option<i32>,
    ep_has_thumb: Option<bool>,
}

#[derive(Serialize, Default)]
struct Row {
    id: i64,
    name: Option<String>,
    overview: Option<String>,
    air_date: Option<String>,
    absolute_number: Option<i32>,
    /// Keys that overwrite.
    #[serde(rename = "put")]
    set: Value,
    /// Keys that only fill gaps.
    fill: Value,
}

const UPDATE_ROWS: &str = "
UPDATE titles t SET
    name = CASE WHEN r.name IS NOT NULL AND r.name <> '' AND NOT (t.metadata ? 'plexKey') THEN r.name ELSE t.name END,
    overview = COALESCE(NULLIF(t.overview, ''), NULLIF(r.overview, '')),
    air_date = COALESCE(t.air_date, r.air_date),
    absolute_number = COALESCE(t.absolute_number, r.absolute_number),
    metadata = (r.fill || t.metadata) || r.put,
    updated_at = now()
FROM jsonb_to_recordset($1::jsonb) AS r(id bigint, name text, overview text, air_date date, absolute_number int, put jsonb, fill jsonb)
WHERE t.id = r.id";

/// How deep a title's TMDB metadata goes; titles enriched at a lower depth are fetched again once
/// (people, keywords, trailers, collections, ...).
pub const DEPTH: i64 = 2;

#[derive(Clone)]
pub struct Enricher {
    pub(crate) pool: PgPool,
    pub(crate) tmdb: TmdbClient,
    pub(crate) art: ArtStore,
    pub(crate) extras: crate::deepen::Extras,
    /// Country whose certification is preferred (`metadata_country`).
    pub(crate) country: Option<String>,
    pub(crate) state: std::sync::Arc<crate::deepen::State>,
}

impl Enricher {
    pub fn new(pool: PgPool, tmdb: TmdbClient, art: ArtStore) -> Self {
        Self { pool, tmdb, art, extras: Default::default(), country: None, state: Default::default() }
    }

    /// Turn on the optional sources (OMDb, fanart.tv, AniList).
    pub fn with_extras(mut self, extras: crate::deepen::Extras) -> Self {
        self.extras = extras;
        self
    }

    pub fn with_country(mut self, country: Option<String>) -> Self {
        self.country = country.filter(|c| !c.trim().is_empty());
        self
    }

    /// `(enriched, total)` movies and shows.
    pub async fn counts(&self) -> Result<(i64, i64), sqlx::Error> {
        counts(&self.pool).await
    }

    /// Titles still to enrich, newest first, skipping `exclude`.
    pub async fn pending(&self, limit: i64, exclude: &[i64]) -> Result<Vec<i64>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT id FROM titles
             WHERE kind IN ('movie', 'show') AND id <> ALL($2)
               AND (NOT (metadata ? 'enrichedAt')
                    OR (metadata->>'tmdbMatched' = 'true' AND coalesce((metadata->>'tmdbDepth')::int, 0) < 2))
             ORDER BY added_at DESC, id DESC LIMIT $1",
        )
        .bind(limit)
        .bind(exclude)
        .fetch_all(&self.pool)
        .await
    }

    /// The movie or show an id belongs to (itself, or the show above a season or episode).
    pub async fn root_of(&self, id: i64) -> Result<Option<i64>, sqlx::Error> {
        sqlx::query_scalar(
            "WITH RECURSIVE up AS (
                 SELECT id, parent_id, kind FROM titles WHERE id = $1
                 UNION ALL SELECT t.id, t.parent_id, t.kind FROM titles t JOIN up ON t.id = up.parent_id)
             SELECT id FROM up WHERE kind IN ('movie', 'show') LIMIT 1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await
    }

    pub async fn enrich_title(&self, id: i64) -> Result<Outcome, EnrichError> {
        let Some(t) = sqlx::query_as::<_, TitleRow>("SELECT id, kind, name, year, tmdb_id, metadata FROM titles WHERE id = $1").bind(id).fetch_optional(&self.pool).await? else {
            return Ok(Outcome::Skipped);
        };
        let is_show = match t.kind.as_str() {
            "movie" => false,
            "show" => true,
            _ => return Ok(Outcome::Skipped),
        };
        let known = t.tmdb_id.or_else(|| t.metadata.get("tmdbId").and_then(Value::as_i64));
        let tmdb_id = match known {
            Some(k) => k,
            None => match self.find(&t, is_show).await? {
                Some(k) => k,
                None => {
                    sqlx::query("UPDATE titles SET metadata = metadata || jsonb_build_object('enrichedAt', now(), 'tmdbMatched', false) WHERE id = $1")
                        .bind(id)
                        .execute(&self.pool)
                        .await?;
                    return Ok(Outcome::NoMatch);
                }
            },
        };
        let details = match if is_show { self.tmdb.tv(tmdb_id).await } else { self.tmdb.movie(tmdb_id).await } {
            Ok(d) => d,
            // A stale or wrong id (e.g. from Plex): remember that, so we do not retry forever.
            Err(e) if e.is_not_found() => {
                sqlx::query("UPDATE titles SET metadata = metadata || jsonb_build_object('enrichedAt', now(), 'tmdbMatched', false) WHERE id = $1").bind(id).execute(&self.pool).await?;
                return Ok(Outcome::NoMatch);
            }
            Err(e) => return Err(e.into()),
        };
        self.apply_details(&t, is_show, &details).await?;
        self.apply_credits(t.id, &details).await?;
        if !is_show {
            if let Some(c) = &details.belongs_to_collection {
                // A broken collection lookup must not fail the title.
                if let Err(e) = self.ensure_collection(c).await {
                    tracing::warn!("tmdb collection {} for title {}: {e}", c.id, t.id);
                }
            }
        }
        // A title refreshed only for the deeper metadata keeps its seasons as they are.
        let refresh = t.metadata.get("enrichedAt").is_some();
        if is_show && !refresh {
            self.apply_seasons(&t, &details).await?;
        }
        Ok(Outcome::Matched { tmdb_id })
    }

    /// Title, overview and tagline in the configured language: what TMDB answered for it, else
    /// the translation for that language, else the English one.
    fn localized(&self, d: &Details) -> Localized {
        let pick = |own: Option<&str>, f: &dyn Fn(&tmdb::TranslationData) -> Option<String>| -> Option<String> {
            own.filter(|s| !s.is_empty())
                .map(str::to_owned)
                .or_else(|| d.translation(self.tmdb.language()).and_then(f).filter(|s| !s.is_empty()))
                .or_else(|| d.translation("en").and_then(f).filter(|s| !s.is_empty()))
        };
        Localized {
            title: pick(Some(d.display_name()), &|t| t.title.clone().or_else(|| t.name.clone())),
            overview: pick(d.overview.as_deref(), &|t| t.overview.clone()),
            tagline: pick(d.tagline.as_deref(), &|t| t.tagline.clone()),
        }
    }

    async fn find(&self, t: &TitleRow, is_show: bool) -> Result<Option<i64>, TmdbError> {
        let search = |year: Option<i32>| async move {
            if is_show {
                self.tmdb.search_tv(&t.name, year).await
            } else {
                self.tmdb.search_movie(&t.name, year).await
            }
        };
        if let Some(y) = t.year {
            if let Some(h) = pick_match(&search(Some(y)).await?, &t.name, t.year) {
                return Ok(Some(h.id));
            }
        }
        Ok(pick_match(&search(None).await?, &t.name, t.year).map(|h| h.id))
    }

    pub(crate) async fn fetch_art(&self, size: &str, path: &str) -> Option<String> {
        let url = self.tmdb.image_url(size, path);
        match self.art.fetch(&format!("tmdb:{size}{path}"), &url, &[]).await {
            Ok(k) => Some(k),
            Err(e) => {
                tracing::debug!("tmdb image {path}: {e}");
                None
            }
        }
    }

    async fn apply_details(&self, t: &TitleRow, is_show: bool, d: &Details) -> Result<(), EnrichError> {
        let mut set = Map::new();
        let mut fill = Map::new();
        set.insert("tmdbId".into(), json!(d.id));
        set.insert("enrichedAt".into(), json!(chrono::Utc::now().to_rfc3339()));
        set.insert("tmdbMatched".into(), json!(true));
        if let Some(s) = d.status.as_deref().filter(|s| !s.is_empty()) {
            set.insert("status".into(), json!(s));
        }
        let cast: Vec<Value> = d
            .top_cast(20)
            .into_iter()
            .map(|c| {
                json!({
                    "name": c.name,
                    "character": c.character.as_deref().filter(|s| !s.is_empty()),
                    "photo": c.profile_path.as_deref().map(|p| self.tmdb.image_url("w185", p)),
                })
            })
            .collect();
        if !cast.is_empty() {
            set.insert("cast".into(), json!(cast));
        }
        let names = |v: &[tmdb::Named]| v.iter().map(|n| n.name.clone()).filter(|n| !n.is_empty()).collect::<Vec<_>>();
        let genres = names(&d.genres);
        if !genres.is_empty() {
            fill.insert("genres".into(), json!(genres));
        }
        let networks = names(&d.networks);
        if !networks.is_empty() {
            set.insert("networks".into(), json!(networks));
        }
        let companies = names(&d.production_companies);
        if !companies.is_empty() {
            set.insert("studios".into(), json!(companies));
        }
        let countries = tmdb::country_order(self.country.as_deref());
        if let Some(c) = d.certification_for(&countries) {
            fill.insert("contentRating".into(), json!(c));
        }
        let certs = d.certifications();
        if !certs.is_empty() {
            set.insert("certifications".into(), json!(certs));
        }
        set.insert("tmdbDepth".into(), json!(DEPTH));
        let keywords = d.keyword_names();
        if !keywords.is_empty() {
            set.insert("keywords".into(), json!(keywords));
        }
        let trailers: Vec<Value> = d.trailers(6).into_iter().map(|v| json!({"key": v.key, "name": v.name, "type": v.kind})).collect();
        if !trailers.is_empty() {
            set.insert("videos".into(), json!(trailers));
        }
        set.insert("recommendations".into(), json!(d.recommended_ids()));
        set.insert("similar".into(), json!(d.similar_ids()));
        if let Some(o) = d.original_display_name() {
            set.insert("originalTitle".into(), json!(o));
        }
        if let Some(l) = d.original_language.as_deref().filter(|l| !l.is_empty()) {
            set.insert("originalLanguage".into(), json!(l));
        }
        if let Some(c) = &d.belongs_to_collection {
            set.insert("collection".into(), json!({"id": c.id, "name": c.name}));
        }
        let local = self.localized(d);
        if let Some(title) = local.title.as_deref().filter(|n| *n != t.name) {
            set.insert("localizedTitle".into(), json!(title));
        }
        if let Some(r) = d.runtime_ms() {
            fill.insert("runtimeMs".into(), json!(r));
        }
        if let Some(r) = d.vote_average.filter(|&r| r > 0.0) {
            fill.insert("rating".into(), json!(r));
        }
        if let Some(date) = d.date() {
            set.insert("releaseDate".into(), json!(date));
        }
        if let Some(date) = d.last_air_date.as_deref().filter(|s| !s.is_empty()) {
            set.insert("lastAirDate".into(), json!(date));
        }
        if let Some(tag) = local.tagline.as_deref().filter(|s| !s.is_empty()) {
            fill.insert("tagline".into(), json!(tag));
        }

        // Artwork: only the slots that are still empty.
        let has = |k: &str| t.metadata.get(k).and_then(Value::as_str).is_some();
        let images = d.images.clone().unwrap_or_default();
        let poster = tmdb::best_image(&images.posters).map(|i| i.file_path.clone()).or(d.poster_path.clone());
        let backdrop = tmdb::best_image(&images.backdrops).map(|i| i.file_path.clone()).or(d.backdrop_path.clone());
        let logo = tmdb::best_image(&images.logos).map(|i| i.file_path.clone());
        let (poster_key, backdrop_key, logo_key) = futures::join!(
            async { if has("poster") { None } else { match &poster { Some(p) => self.fetch_art("w780", p).await, None => None } } },
            async { if has("backdrop") { None } else { match &backdrop { Some(p) => self.fetch_art("original", p).await, None => None } } },
            async { if has("logo") { None } else { match &logo { Some(p) => self.fetch_art("w500", p).await, None => None } } },
        );
        if let Some(k) = &poster_key {
            fill.insert("poster".into(), json!(art::url_for(k)));
        }
        if let Some(k) = backdrop_key {
            fill.insert("backdrop".into(), json!(art::url_for(&k)));
        }
        if let Some(k) = logo_key {
            fill.insert("logo".into(), json!(art::url_for(&k)));
        }
        if !has("bg") {
            let key = poster_key.or_else(|| t.metadata.get("poster").and_then(Value::as_str).and_then(art::key_from_url).map(str::to_owned));
            if let Some(key) = key {
                if let Ok((bg, ink)) = self.art.palette(&key).await {
                    fill.insert("bg".into(), json!(bg));
                    fill.insert("ink".into(), json!(ink));
                }
            }
        }

        // The tmdb id column is unique per kind: leave it off when another title owns it.
        let owner: Option<i64> = sqlx::query_scalar("SELECT id FROM titles WHERE kind = $1 AND tmdb_id = $2 AND id <> $3").bind(&t.kind).bind(d.id).bind(t.id).fetch_optional(&self.pool).await?;
        let tmdb_col = match owner {
            Some(other) => {
                tracing::warn!("tmdb {} already belongs to {} {other}; not setting it on {} {} (candidate to merge)", d.id, t.kind, t.kind, t.id);
                set.insert("tmdbDuplicateOf".into(), json!(other));
                None
            }
            None => Some(d.id),
        };
        let air = d.date().map(str::to_owned);
        sqlx::query(
            "UPDATE titles SET
                 tmdb_id = COALESCE(tmdb_id, $2),
                 imdb_id = COALESCE(imdb_id, $3),
                 tvdb_id = COALESCE(tvdb_id, $4),
                 overview = COALESCE(NULLIF(overview, ''), NULLIF($5, '')),
                 air_date = COALESCE(air_date, $6::date),
                 metadata = ($7::jsonb || metadata) || $8::jsonb,
                 updated_at = now()
             WHERE id = $1",
        )
        .bind(t.id)
        .bind(tmdb_col)
        .bind(d.imdb())
        .bind(if is_show { d.tvdb() } else { None })
        .bind(local.overview.clone())
        .bind(air)
        .bind(Value::Object(fill))
        .bind(Value::Object(set))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn apply_seasons(&self, t: &TitleRow, d: &Details) -> Result<(), EnrichError> {
        let children: Vec<ChildRow> = sqlx::query_as(
            "SELECT s.id AS season_id, s.season_number, (s.metadata ? 'poster') AS season_has_poster, (s.metadata ? 'plexKey') AS season_has_plex,
                    e.id AS ep_id, e.episode_number AS ep_number, (e.metadata ? 'thumb') AS ep_has_thumb
             FROM titles s LEFT JOIN titles e ON e.parent_id = s.id AND e.kind = 'episode'
             WHERE s.parent_id = $1 AND s.kind = 'season'",
        )
        .bind(t.id)
        .fetch_all(&self.pool)
        .await?;
        if children.is_empty() {
            return Ok(());
        }
        let layout = AbsoluteMap::new(&d.seasons);
        let season1_max = children.iter().filter(|c| c.season_number == 1).filter_map(|c| c.ep_number).max().unwrap_or(0);
        let absolute = layout.is_absolute(season1_max);
        if absolute {
            tracing::info!("show {} ({}) is numbered absolutely: mapping {season1_max} episodes across TMDB seasons", t.id, t.name);
        }

        // Which TMDB seasons we need.
        let have: HashSet<i32> = children.iter().map(|c| c.season_number).collect();
        let mut wanted: Vec<i32> = d.seasons.iter().map(|s| s.season_number).filter(|n| have.contains(n)).collect();
        if absolute {
            for s in d.seasons.iter().map(|s| s.season_number).filter(|&n| n > 0) {
                if !wanted.contains(&s) {
                    wanted.push(s);
                }
            }
        }
        let mut tmdb_seasons: HashMap<i32, SeasonDetails> = HashMap::new();
        for n in wanted {
            match self.tmdb.season(d.id, n).await {
                Ok(s) => {
                    tmdb_seasons.insert(n, s);
                }
                Err(e) if e.is_not_found() => {}
                Err(e) => return Err(e.into()),
            }
        }

        // Tachyon episodes: (season, episode) -> (id, has thumb); seasons: number -> row.
        let mut season_rows: HashMap<i32, &ChildRow> = HashMap::new();
        let mut episodes: Vec<(i32, i32, i64, bool)> = Vec::new();
        for c in &children {
            season_rows.entry(c.season_number).or_insert(c);
            if let (Some(id), Some(n)) = (c.ep_id, c.ep_number) {
                episodes.push((c.season_number, n, id, c.ep_has_thumb.unwrap_or(false)));
            }
        }

        // Season rows.
        let mut season_jobs: Vec<(usize, String)> = Vec::new();
        let mut srows: Vec<Row> = Vec::new();
        for (&n, c) in &season_rows {
            let Some(ts) = tmdb_seasons.get(&n) else { continue };
            let mut set = Map::new();
            set.insert("tmdbSeason".into(), json!(n));
            if !c.season_has_poster {
                if let Some(p) = ts.poster_path.as_deref() {
                    season_jobs.push((srows.len(), p.to_owned()));
                }
            }
            srows.push(Row {
                id: c.season_id,
                name: ts.name.clone().filter(|_| !c.season_has_plex),
                overview: ts.overview.clone(),
                air_date: ts.air_date.clone().filter(|s| !s.is_empty()),
                set: Value::Object(set),
                fill: json!({}),
                ..Default::default()
            });
        }
        let arts: Vec<_> = stream::iter(season_jobs)
            .map(|(i, p)| async move { (i, self.fetch_art("w500", &p).await) })
            .buffer_unordered(ART_CONCURRENCY)
            .collect()
            .await;
        for (i, key) in arts {
            if let Some(k) = key {
                srows[i].fill = json!({ "poster": art::url_for(&k) });
            }
        }
        self.write(&srows).await?;

        // Episode rows: direct mapping, or absolute numbers across TMDB's seasons for season 1.
        let mut erows: Vec<Row> = Vec::new();
        let mut still_jobs: Vec<(usize, String)> = Vec::new();
        for &(season, number, id, has_thumb) in &episodes {
            let (tmdb_season, tmdb_ep, abs) = if absolute && season == 1 {
                match layout.slot(number) {
                    Some(s) => (s.season, s.episode, Some(number)),
                    None => continue,
                }
            } else {
                (season, number, None)
            };
            let Some(info) = tmdb_seasons.get(&tmdb_season).and_then(|s| s.episodes.iter().find(|e| e.episode_number == tmdb_ep)) else { continue };
            let mut fill = Map::new();
            if let Some(r) = info.runtime.filter(|&r| r > 0) {
                fill.insert("runtimeMs".into(), json!(r * 60_000));
            }
            if absolute && season == 1 {
                fill.insert("tmdbSeason".into(), json!(tmdb_season));
                fill.insert("tmdbEpisode".into(), json!(tmdb_ep));
            }
            if !has_thumb {
                if let Some(p) = info.still_path.as_deref() {
                    still_jobs.push((erows.len(), p.to_owned()));
                }
            }
            erows.push(Row {
                id,
                name: info.name.clone(),
                overview: info.overview.clone(),
                air_date: info.air_date.clone().filter(|s| !s.is_empty()),
                absolute_number: abs,
                set: json!({}),
                fill: Value::Object(fill),
            });
        }
        let stills: Vec<_> = stream::iter(still_jobs)
            .map(|(i, p)| async move { (i, self.fetch_art("w780", &p).await) })
            .buffer_unordered(ART_CONCURRENCY)
            .collect()
            .await;
        for (i, key) in stills {
            if let (Some(k), Some(f)) = (key, erows[i].fill.as_object_mut()) {
                f.insert("thumb".into(), json!(art::url_for(&k)));
            }
        }
        for chunk in erows.chunks(500) {
            self.write(chunk).await?;
        }
        Ok(())
    }

    async fn write(&self, rows: &[Row]) -> Result<(), sqlx::Error> {
        if rows.is_empty() {
            return Ok(());
        }
        sqlx::query(UPDATE_ROWS).bind(serde_json::to_value(rows).expect("rows serialise")).execute(&self.pool).await?;
        Ok(())
    }
}

/// `(enriched, total)` movies and shows.
pub async fn counts(pool: &PgPool) -> Result<(i64, i64), sqlx::Error> {
    sqlx::query_as(
        "SELECT count(*) FILTER (WHERE metadata ? 'enrichedAt'), count(*) FROM titles WHERE kind IN ('movie', 'show')",
    )
    .fetch_one(pool)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(id: i64, name: &str, date: &str, pop: f64) -> SearchHit {
        SearchHit { id, title: Some(name.into()), release_date: Some(date.into()), popularity: pop, ..Default::default() }
    }

    #[test]
    fn matches_exact_normalised_name_and_year() {
        let hits = [hit(1, "Heat", "2023-01-01", 90.0), hit(2, "Heat", "1995-12-15", 20.0), hit(3, "Heat Wave", "1995-01-01", 99.0)];
        assert_eq!(pick_match(&hits, "Heat", Some(1995)).map(|h| h.id), Some(2));
        // no year: most popular exact name
        assert_eq!(pick_match(&hits, "heat", None).map(|h| h.id), Some(1));
        // a year more than one away is a different film
        assert_eq!(pick_match(&hits, "Heat", Some(2010)).map(|h| h.id), None);
    }

    #[test]
    fn matches_across_punctuation_and_accents() {
        let hits = [hit(1, "Amélie", "2001-04-25", 10.0), hit(2, "Spider-Man", "2002-05-01", 10.0)];
        assert_eq!(pick_match(&hits, "Amelie", Some(2001)).map(|h| h.id), Some(1));
        assert_eq!(pick_match(&hits, "Spider Man", Some(2002)).map(|h| h.id), Some(2));
        assert_eq!(pick_match(&hits, "", None).map(|h| h.id), None);
    }

    #[test]
    fn year_off_by_one_is_tolerated_and_nearest_wins() {
        let hits = [hit(1, "Dune", "2021-10-22", 10.0), hit(2, "Dune", "2020-01-01", 50.0)];
        assert_eq!(pick_match(&hits, "Dune", Some(2021)).map(|h| h.id), Some(1));
        assert_eq!(pick_match(&hits, "Dune", Some(2022)).map(|h| h.id), Some(1));
    }

    #[test]
    fn matches_shows_by_name_field() {
        let h = SearchHit { id: 5, name: Some("One Piece".into()), first_air_date: Some("1999-10-20".into()), ..Default::default() };
        assert_eq!(pick_match(&[h], "One Piece", Some(1999)).map(|h| h.id), Some(5));
    }
}
