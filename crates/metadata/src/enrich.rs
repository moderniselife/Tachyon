//! TMDB enrichment of catalog titles: match, details, seasons and episodes, artwork.

use std::collections::{HashMap, HashSet};

use futures::stream::{self, StreamExt};
use serde::Serialize;
use serde_json::{json, Map, Value};
use sqlx::PgPool;
use tachyon_release_parser::normalize_title;

use crate::art::{self, ArtStore};
use crate::locks;
use crate::tmdb::{self, AbsoluteMap, Details, SearchHit, SeasonDetails, TmdbClient, TmdbError};
use crate::variants::{self, Query};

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
    /// Another title of the same kind already has this TMDB id (candidate to merge).
    #[error("title {0} already has that TMDB id")]
    Duplicate(i64),
    #[error("{0}")]
    Invalid(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Matched {
        tmdb_id: i64,
    },
    NoMatch,
    /// Not a movie or show (or gone).
    Skipped,
}

/// Bump when the matcher (or the title parser feeding it) improves enough that titles TMDB
/// could not match before deserve one more try: `pending` re-queues `tmdbMatched = false` titles
/// whose stored `matcherVersion` is older.
pub const MATCHER_VERSION: i32 = 3;

/// Matches found through a rewritten query (one half of "A - B", a sequel number dropped, ...)
/// never score above this, however well the year agrees.
const DERIVED_CONFIDENCE_CAP: f64 = 0.8;

/// Matches below this confidence (and titles with no match at all) go to the review queue.
pub const REVIEW_THRESHOLD: f64 = 0.7;
/// The least sure a name-only match can be (no year to compare) and still be reported as a hint
/// that a title is the other kind: a hint changes nothing, and titles with an episode marker
/// rarely have a year.
const HINT_MIN_CONFIDENCE: f64 = 0.6;

/// Choose the search hit that is this title: an exact (normalised) name match, within a year of
/// the title's year when it has one, the nearest year first, then the most popular.
pub fn pick_match<'a>(
    hits: &'a [SearchHit],
    name: &str,
    year: Option<i32>,
) -> Option<&'a SearchHit> {
    pick_match_scored(hits, name, year).map(|(h, _)| h)
}

/// [`pick_match`] with how sure it is, 0 to 1: the same year is 0.95, a year off by one 0.75, no
/// year to compare 0.6; two equally good candidates take 0.3 off (below the review threshold).
pub fn pick_match_scored<'a>(
    hits: &'a [SearchHit],
    name: &str,
    year: Option<i32>,
) -> Option<(&'a SearchHit, f64)> {
    let want = normalize_title(name);
    if want.is_empty() {
        return None;
    }
    let dist = |h: &SearchHit| match (year, h.year()) {
        (Some(y), Some(hy)) => Some((y - hy).abs()),
        _ => None,
    };
    let mut cands: Vec<&SearchHit> = hits
        .iter()
        .filter(|h| h.names().iter().any(|n| normalize_title(n) == want))
        .filter(|h| dist(h).is_none_or(|d| d <= 1))
        .collect();
    cands.sort_by(|a, b| {
        dist(a)
            .unwrap_or(0)
            .cmp(&dist(b).unwrap_or(0))
            .then(b.popularity.total_cmp(&a.popularity))
    });
    let best = *cands.first()?;
    let mut confidence = match dist(best) {
        Some(0) => 0.95,
        Some(_) => 0.75,
        None => 0.6,
    };
    if cands
        .get(1)
        .is_some_and(|second| dist(second).unwrap_or(0) == dist(best).unwrap_or(0))
    {
        confidence -= 0.3;
    }
    Some((best, confidence))
}

/// For a show whose folder year is a later season's year: an exact-name show that first aired
/// in or before that year, the most popular one. Less sure than a year match.
pub fn pick_running_show<'a>(
    hits: &'a [SearchHit],
    name: &str,
    year: Option<i32>,
) -> Option<(&'a SearchHit, f64)> {
    let want = normalize_title(name);
    let y = year?;
    if want.is_empty() {
        return None;
    }
    let mut cands: Vec<&SearchHit> = hits
        .iter()
        .filter(|h| h.names().iter().any(|n| normalize_title(n) == want))
        .filter(|h| h.year().is_some_and(|hy| hy <= y))
        .collect();
    cands.sort_by(|a, b| b.popularity.total_cmp(&a.popularity));
    let best = *cands.first()?;
    // A rival nearly as popular makes it a guess.
    let confidence = if cands
        .get(1)
        .is_some_and(|c| c.popularity * 2.0 > best.popularity)
    {
        0.5
    } else {
        REVIEW_THRESHOLD
    };
    Some((best, confidence))
}

/// One TMDB search result offered in the fix-match dialog.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchCandidate {
    pub tmdb_id: i64,
    pub title: String,
    pub year: Option<i32>,
    pub overview: Option<String>,
    pub poster: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageChoice {
    /// TMDB file path (`/abc.jpg`), sent back to choose it.
    pub path: String,
    pub thumb: String,
    pub width: u32,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ImageChoices {
    pub posters: Vec<ImageChoice>,
    pub backdrops: Vec<ImageChoice>,
    pub logos: Vec<ImageChoice>,
}

/// `/abc123.jpg`: what TMDB image paths look like (keeps odd input out of the download URL).
pub fn valid_image_path(p: &str) -> bool {
    p.len() < 80
        && p.starts_with('/')
        && p.len() > 1
        && p[1..]
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Metadata keys written by enrichment (and the extras); a re-match or unmatch clears the ones
/// whose field is not locked.
const MATCH_KEYS: &[&str] = &[
    "tmdbMatched",
    "tmdbDepth",
    "enrichedAt",
    "status",
    "cast",
    "genres",
    "networks",
    "studios",
    "contentRating",
    "certifications",
    "keywords",
    "videos",
    "recommendations",
    "similar",
    "originalTitle",
    "originalLanguage",
    "spokenLanguages",
    "originCountry",
    "collection",
    "localizedTitle",
    "runtimeMs",
    "rating",
    "releaseDate",
    "lastAirDate",
    "tmdbEpisodes",
    "nextAirDate",
    "episodeExtras",
    "tagline",
    "poster",
    "posterGenerated",
    "posterStyle",
    "posterDirected",
    "backdrop",
    "logo",
    "bg",
    "ink",
    "tmdbDuplicateOf",
    "matchConfidence",
    "matchSource",
    "matchReviewed",
    "ratings",
    "ratingsAt",
    "fanartAt",
    "clearlogo",
    "clearart",
    "banner",
    "anilistAt",
    "anime",
];

/// Clear what TMDB filled in for a title, keeping locked fields, ready for a new match
/// (`target` = name, year and id of the TMDB title) or for none (an unmatch).
pub(crate) async fn reset_for_match(
    pool: &PgPool,
    t: &TitleRow,
    target: Option<(&str, Option<i32>, i64)>,
) -> Result<(), sqlx::Error> {
    let locked = &t.locked_fields;
    let mut drop: Vec<&str> = MATCH_KEYS
        .iter()
        .copied()
        .filter(|k| !locked.iter().any(|f| locks::metadata_keys(f).contains(k)))
        .collect();
    // The id the admin chose (or none), written below.
    drop.push("tmdbId");
    let keep = |f: &str| locks::is_locked(locked, f);
    let (new_name, new_year, new_tmdb) = match target {
        Some((n, y, id)) => (Some(n.to_owned()), y, Some(id)),
        None => (None, None, None),
    };
    let rename = new_name.is_some() && !keep("title");
    let new_sort = new_name
        .as_deref()
        .filter(|_| rename && !keep("sortTitle"))
        .map(tachyon_catalog::sort_name_of);
    let set_year = target.is_some() && !keep("year") && new_year.is_some();
    let mut tx = pool.begin().await?;
    sqlx::query(
        "UPDATE titles SET
             tmdb_id = $2,
             imdb_id = CASE WHEN 'imdbId' = ANY(locked_fields) THEN imdb_id ELSE NULL END,
             tvdb_id = CASE WHEN 'tvdbId' = ANY(locked_fields) THEN tvdb_id ELSE NULL END,
             overview = CASE WHEN 'overview' = ANY(locked_fields) THEN overview ELSE NULL END,
             air_date = NULL,
             name = CASE WHEN $3 THEN $4 ELSE name END,
             sort_name = COALESCE($5, sort_name),
             match_year = CASE WHEN $6 THEN COALESCE(match_year, coalesce(year, 0)) ELSE match_year END,
             year = CASE WHEN $6 THEN $7 ELSE year END,
             locked_fields = CASE WHEN $2::bigint IS NULL THEN array_remove(locked_fields, 'tmdbId')
                                  WHEN 'tmdbId' = ANY(locked_fields) THEN locked_fields ELSE array_append(locked_fields, 'tmdbId') END,
             metadata = ((metadata - $8::text[]) || $9::jsonb),
             updated_at = now()
         WHERE id = $1",
    )
    .bind(t.id)
    .bind(new_tmdb)
    .bind(rename)
    .bind(new_name.as_deref())
    .bind(new_sort)
    .bind(set_year)
    .bind(new_year)
    .bind(drop.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    .bind(match new_tmdb {
        Some(id) => json!({"tmdbId": id, "matchSource": "manual", "matchConfidence": 1.0}),
        None => json!({"enrichedAt": chrono::Utc::now().to_rfc3339(), "tmdbMatched": false, "matchSource": "manual"}),
    })
    .execute(&mut *tx)
    .await?;
    // Seasons and episodes stay; what TMDB said about them is cleared so the new match fills it.
    sqlx::query(
        "UPDATE titles c SET
             overview = CASE WHEN 'overview' = ANY(c.locked_fields) THEN c.overview ELSE NULL END,
             air_date = NULL,
             metadata = c.metadata - CASE WHEN 'poster' = ANY(c.locked_fields)
                 THEN ARRAY['runtimeMs', 'tmdbSeason', 'tmdbEpisode']
                 ELSE ARRAY['runtimeMs', 'tmdbSeason', 'tmdbEpisode', 'thumb', 'poster'] END,
             updated_at = now()
         WHERE c.parent_id = $1 OR c.parent_id IN (SELECT id FROM titles WHERE parent_id = $1)",
    )
    .bind(t.id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Start a title's TMDB match over from `tmdb_id` (an NFO named it): what TMDB filled in is
/// cleared and the title is enriched again from the new id.
pub(crate) async fn retarget(pool: &PgPool, id: i64, tmdb_id: i64) -> Result<(), sqlx::Error> {
    let Some(t) = sqlx::query_as::<_, TitleRow>(
        "SELECT id, kind, name, year, tmdb_id, metadata, locked_fields FROM titles WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?
    else {
        return Ok(());
    };
    reset_for_match(pool, &t, Some((&t.name, None, tmdb_id))).await
}

/// Detach a movie or show from TMDB: clear what it filled in (locked fields stay) and leave the
/// title unmatched, so it is listed for review and enrichment does not pick it up again.
pub async fn unmatch(pool: &PgPool, id: i64) -> Result<bool, sqlx::Error> {
    let Some(t) = sqlx::query_as::<_, TitleRow>("SELECT id, kind, name, year, tmdb_id, metadata, locked_fields FROM titles WHERE id = $1 AND kind IN ('movie', 'show')").bind(id).fetch_optional(pool).await? else {
        return Ok(false);
    };
    reset_for_match(pool, &t, None).await?;
    sqlx::query("DELETE FROM credits WHERE title_id = $1")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(true)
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
    locked_fields: Vec<String>,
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
    name = CASE WHEN r.name IS NOT NULL AND r.name <> '' AND NOT (t.metadata ? 'plexKey') AND NOT ('title' = ANY(t.locked_fields)) THEN r.name ELSE t.name END,
    overview = CASE WHEN 'overview' = ANY(t.locked_fields) THEN t.overview ELSE COALESCE(NULLIF(t.overview, ''), NULLIF(r.overview, '')) END,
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
    /// The TMDB client (for request search and details).
    pub fn tmdb(&self) -> &TmdbClient {
        &self.tmdb
    }

    pub fn new(pool: PgPool, tmdb: TmdbClient, art: ArtStore) -> Self {
        Self {
            pool,
            tmdb,
            art,
            extras: Default::default(),
            country: None,
            state: Default::default(),
        }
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

    /// Titles still to enrich, skipping `exclude`: ones with no poster first (they look broken),
    /// then ones Plex didn't already describe, newest first within each. Titles whose files are in
    /// no library are left alone: they are not shown to anyone, so TMDB isn't asked about them.
    pub async fn pending(&self, limit: i64, exclude: &[i64]) -> Result<Vec<i64>, sqlx::Error> {
        sqlx::query_scalar(&format!(
            "SELECT id FROM titles
             WHERE kind IN ('movie', 'show') AND id <> ALL($2) AND {}
               AND (NOT (metadata ? 'enrichedAt')
                    OR (metadata->>'tmdbMatched' = 'true' AND coalesce((metadata->>'tmdbDepth')::int, 0) < 2)
                    -- matched shows from before the episode count and next air date were kept
                    OR (kind = 'show' AND metadata->>'tmdbMatched' = 'true' AND NOT (metadata ? 'nextAirDate'))
                    OR (kind = 'show' AND metadata->>'tmdbMatched' = 'true' AND NOT (metadata ? 'episodeExtras'))
                    OR (metadata->>'tmdbMatched' = 'false' AND coalesce((metadata->>'matcherVersion')::int, 0) < $3
                        AND metadata->>'matchSource' IS DISTINCT FROM 'manual' AND NOT (metadata ? 'matchReviewed')))
             ORDER BY (metadata ? 'poster'), (metadata ? 'plexKey'), added_at DESC, id DESC LIMIT $1",
            tachyon_catalog::in_a_library("titles")
        ))
        .bind(limit)
        .bind(exclude)
        .bind(MATCHER_VERSION)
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

    /// The title an automatic match should merge into: another title of the same kind that
    /// already is this TMDB film or show, in the same library (or this one is in none). Never a title split out by hand
    /// (or this one, if it was), nor one whose match an admin chose and this one contradicts.
    async fn merge_target(
        &self,
        id: i64,
        kind: &str,
        tmdb_id: i64,
    ) -> Result<Option<i64>, sqlx::Error> {
        sqlx::query_scalar(
            "SELECT o.id FROM titles o JOIN titles t ON t.id = $1
             WHERE o.kind = $2 AND o.tmdb_id = $3 AND o.id <> t.id
               AND (t.library_id IS NULL OR o.library_id IS NOT DISTINCT FROM t.library_id)
               AND coalesce(o.match_key, '') NOT LIKE 'split:%' AND coalesce(t.match_key, '') NOT LIKE 'split:%'
               AND NOT ('tmdbId' = ANY(t.locked_fields))
             LIMIT 1",
        )
        .bind(id)
        .bind(kind)
        .bind(tmdb_id)
        .fetch_optional(&self.pool)
        .await
    }

    /// Films and shows filed under a name with a release site's address in front ("www 1TamilMV cz -
    /// Heart Beat", from file names the parser didn't clean before): the address comes off. When
    /// another title of the kind already has the clean name and year, this one is merged into it
    /// (the same site under another domain ending made six "Heart Beat"s); an unmatched one is
    /// looked up on TMDB again under the clean name. A locked name is left alone.
    pub async fn repair_site_prefixed_names(&self, limit: i64) -> Result<usize, EnrichError> {
        // id, kind, name, year, tmdb id
        type Row = (i64, String, String, Option<i32>, Option<i64>);
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT id, kind, name, year, tmdb_id FROM titles
             WHERE kind IN ('movie', 'show') AND name ~* '^www[. ]' AND NOT ('title' = ANY(locked_fields))
             ORDER BY id LIMIT $1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        let mut n = 0;
        for (id, kind, name, year, tmdb_id) in rows {
            let Some(clean) = tachyon_release_parser::strip_site_prefix(&name) else {
                continue;
            };
            let clean = clean.to_owned();
            // Another title already filed under the clean name and year: one title, not two. Not
            // when both are matched to different TMDB titles (then only the name is fixed, if free).
            let other: Option<(i64, Option<i64>)> = sqlx::query_as(
                "SELECT id, tmdb_id FROM titles WHERE id <> $1 AND kind = $2 AND lower(name) = lower($3)
                   AND coalesce(year, 0) = coalesce($4, 0) ORDER BY tmdb_id IS NULL, id LIMIT 1",
            )
            .bind(id)
            .bind(&kind)
            .bind(&clean)
            .bind(year)
            .fetch_optional(&self.pool)
            .await?;
            let mut tx = self.pool.begin().await?;
            match other {
                Some((into, other_tmdb))
                    if tmdb_id.is_none() || other_tmdb.is_none() || tmdb_id == other_tmdb =>
                {
                    // Keep the matched one: merge the unmatched into it.
                    let (from, into) = if tmdb_id.is_some() && other_tmdb.is_none() {
                        (into, id)
                    } else {
                        (id, into)
                    };
                    tachyon_catalog::merge_titles(&mut tx, from, into).await?;
                    sqlx::query("UPDATE titles SET name = $2, sort_name = $3, updated_at = now() WHERE id = $1 AND name ~* '^www[. ]'")
                        .bind(into)
                        .bind(&clean)
                        .bind(tachyon_catalog::sort_name_of(&clean))
                        .execute(&mut *tx)
                        .await?;
                }
                Some(_) => {}
                None => {
                    sqlx::query(
                        "UPDATE titles SET name = $2, sort_name = $3, updated_at = now(),
                             metadata = CASE WHEN tmdb_id IS NULL THEN metadata - 'enrichedAt' - 'tmdbMatched' ELSE metadata END
                         WHERE id = $1",
                    )
                    .bind(id)
                    .bind(&clean)
                    .bind(tachyon_catalog::sort_name_of(&clean))
                    .execute(&mut *tx)
                    .await?;
                }
            }
            tx.commit().await?;
            n += 1;
        }
        if n > 0 {
            tracing::info!("took a release site's address off {n} title names");
        }
        Ok(n)
    }

    /// Duplicates the other repairs leave behind. Each is one title that really is another:
    ///
    /// 1. Two films or shows with the same name that TMDB says are the same one (the second has
    ///    the id in its metadata, the first owns the id column, which is unique per kind). The
    ///    ordinary duplicate merge holds back anything under the review threshold, which
    ///    "Heart Beat" without a year was; with the same name there is nothing to doubt.
    /// 2. An unmatched title with no year next to the only unmatched title of that name that has
    ///    one ("Heart Beat" and "Heart Beat (2024)"): the year is just missing from the folder.
    /// 3. A film and an unmatched "show" of the same name and year whose whole content is one
    ///    episode (a file name's "7GB - ESub" read as an episode): the file is another version of
    ///    the film, and the show goes.
    ///
    /// Titles split out by hand, and ones with a locked match, are left alone. A kept title that
    /// is in no library takes the library of the one merged into it. Returns how many merged.
    pub async fn merge_leftover_duplicates(&self, limit: i64) -> Result<usize, EnrichError> {
        let mut n = 0;
        // 1. the same TMDB film or show, by name
        let rows: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT t.id, o.id FROM titles t
             JOIN titles o ON o.kind = t.kind AND o.tmdb_id = (t.metadata->>'tmdbId')::bigint AND o.id <> t.id
             WHERE t.kind IN ('movie', 'show') AND t.tmdb_id IS NULL AND t.metadata->>'tmdbId' ~ '^[0-9]+$'
               AND lower(t.name) = lower(o.name)
               AND (t.library_id IS NULL OR o.library_id IS NULL OR t.library_id = o.library_id)
               AND coalesce(o.match_key, '') NOT LIKE 'split:%' AND coalesce(t.match_key, '') NOT LIKE 'split:%'
               AND NOT ('tmdbId' = ANY(t.locked_fields)) AND NOT ('tmdbId' = ANY(o.locked_fields))
             ORDER BY t.id LIMIT $1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        for (from, into) in rows {
            self.merge_keeping_library(from, into).await?;
            n += 1;
        }
        // 2. a missing year on an unmatched title
        let rows: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT t.id, (SELECT min(o.id) FROM titles o WHERE o.kind = t.kind AND o.id <> t.id AND lower(o.name) = lower(t.name)
                              AND o.year IS NOT NULL AND o.tmdb_id IS NULL
                              AND (t.library_id IS NULL OR o.library_id IS NULL OR t.library_id = o.library_id)
                              AND coalesce(o.match_key, '') NOT LIKE 'split:%')
             FROM titles t
             WHERE t.kind IN ('movie', 'show') AND t.tmdb_id IS NULL AND t.year IS NULL
               AND coalesce(t.match_key, '') NOT LIKE 'split:%'
               AND (SELECT count(*) FROM titles o WHERE o.kind = t.kind AND o.id <> t.id AND lower(o.name) = lower(t.name)
                      AND o.year IS NOT NULL AND o.tmdb_id IS NULL
                      AND (t.library_id IS NULL OR o.library_id IS NULL OR t.library_id = o.library_id)
                      AND coalesce(o.match_key, '') NOT LIKE 'split:%') = 1
             ORDER BY t.id LIMIT $1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        for (from, into) in rows {
            self.merge_keeping_library(from, into).await?;
            n += 1;
        }
        // 3. one stray "episode" that is another version of a film
        let rows: Vec<(i64, i64, i64)> = sqlx::query_as(
            "SELECT s.id, m.id, (SELECT e.id FROM titles se JOIN titles e ON e.parent_id = se.id WHERE se.parent_id = s.id LIMIT 1)
             FROM titles s JOIN titles m ON m.kind = 'movie' AND lower(m.name) = lower(s.name) AND m.year IS NOT DISTINCT FROM s.year
             WHERE s.kind = 'show' AND s.tmdb_id IS NULL AND coalesce(s.metadata->>'tmdbMatched', 'false') <> 'true'
               AND (s.library_id IS NULL OR m.library_id IS NULL OR s.library_id = m.library_id)
               AND coalesce(m.match_key, '') NOT LIKE 'split:%'
               AND (SELECT count(*) FROM titles se JOIN titles e ON e.parent_id = se.id WHERE se.parent_id = s.id AND e.kind = 'episode') = 1
               AND (SELECT count(*) FROM titles se WHERE se.parent_id = s.id) = 1
               AND EXISTS (SELECT 1 FROM files f WHERE f.title_id = m.id)
             ORDER BY s.id LIMIT $1",
        )
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        for (show, movie, episode) in rows {
            let mut tx = self.pool.begin().await?;
            // the episode's files and watch state become the film's; then the empty season and show go
            tachyon_catalog::merge_titles_into_movie(&mut tx, show, episode, movie).await?;
            tx.commit().await?;
            n += 1;
        }
        if n > 0 {
            tracing::info!("merged {n} duplicate titles left behind by earlier name fixes");
        }
        Ok(n)
    }

    /// Merge `from` into `into`; when `into` is in no library it takes `from`'s.
    async fn merge_keeping_library(&self, from: i64, into: i64) -> Result<(), sqlx::Error> {
        let mut tx = self.pool.begin().await?;
        let lib: Option<i64> = sqlx::query_scalar("SELECT library_id FROM titles WHERE id = $1")
            .bind(from)
            .fetch_one(&mut *tx)
            .await?;
        tachyon_catalog::merge_titles(&mut tx, from, into).await?;
        if let Some(lib) = lib {
            sqlx::query(
                "UPDATE titles SET library_id = $2 WHERE library_id IS NULL
                   AND (id = $1 OR parent_id = $1 OR parent_id IN (SELECT id FROM titles WHERE parent_id = $1))",
            )
            .bind(into)
            .bind(lib)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await
    }

    /// Titles an earlier pass matched to a TMDB id another title already had (it only flagged
    /// them, as `tmdbDuplicateOf`): merge them now, under the same rules as a fresh match.
    pub async fn merge_flagged_duplicates(&self, limit: i64) -> Result<usize, EnrichError> {
        let rows: Vec<(i64, String, i64)> = sqlx::query_as(
            "SELECT id, kind, (metadata->>'tmdbId')::bigint FROM titles
             WHERE kind IN ('movie', 'show') AND tmdb_id IS NULL AND metadata ? 'tmdbDuplicateOf' AND metadata->>'tmdbId' ~ '^[0-9]+$'
               AND coalesce((metadata->>'matchConfidence')::float, 1) >= $2
             LIMIT $1",
        )
        .bind(limit)
        .bind(REVIEW_THRESHOLD)
        .fetch_all(&self.pool)
        .await?;
        let mut n = 0;
        for (id, kind, tmdb_id) in rows {
            match self.merge_target(id, &kind, tmdb_id).await? {
                Some(into) => {
                    let mut tx = self.pool.begin().await?;
                    tachyon_catalog::merge_titles(&mut tx, id, into).await?;
                    tx.commit().await?;
                    n += 1;
                }
                // Nothing to merge into after all (a split, another library): stop flagging it.
                None => {
                    sqlx::query("UPDATE titles SET metadata = metadata - 'tmdbDuplicateOf' || '{\"mergeSkipped\": true}'::jsonb WHERE id = $1").bind(id).execute(&self.pool).await?;
                }
            }
        }
        if n > 0 {
            tracing::info!("merged {n} titles into the titles that already had their TMDB match");
        }
        Ok(n)
    }

    /// A film whose stored name has no letters ("00000", from a disc's 00000.m2ts) gets its name
    /// (and year, if missing) re-derived from the paths of its files with the current parser.
    /// Returns whether the title was renamed. Skipped when the name is locked or another title
    /// of the kind already has the derived name and year.
    async fn repair_letterless(&self, t: &TitleRow) -> Result<bool, sqlx::Error> {
        if t.kind != "movie"
            || t.name.chars().any(char::is_alphabetic)
            || t.locked_fields.iter().any(|f| f == "title")
        {
            return Ok(false);
        }
        let paths: Vec<String> = sqlx::query_scalar(
            "SELECT path FROM files WHERE title_id = $1 ORDER BY size DESC LIMIT 5",
        )
        .bind(t.id)
        .fetch_all(&self.pool)
        .await?;
        for path in paths {
            let r = tachyon_release_parser::parse(&path);
            if r.title.chars().any(char::is_alphabetic) {
                let year = t.year.or(r.year.map(i32::from));
                let clash: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM titles o WHERE o.id <> $1 AND o.kind = $2 AND lower(o.name) = lower($3) AND coalesce(o.year, 0) = coalesce($4, 0))")
                    .bind(t.id)
                    .bind(&t.kind)
                    .bind(&r.title)
                    .bind(year)
                    .fetch_one(&self.pool)
                    .await?;
                if clash {
                    return Ok(false);
                }
                sqlx::query("UPDATE titles SET name = $2, sort_name = $3, year = $4, updated_at = now() WHERE id = $1")
                    .bind(t.id)
                    .bind(&r.title)
                    .bind(tachyon_catalog::sort_name_of(&r.title))
                    .bind(year)
                    .execute(&self.pool)
                    .await?;
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub async fn enrich_title(&self, id: i64) -> Result<Outcome, EnrichError> {
        let Some(mut t) = sqlx::query_as::<_, TitleRow>("SELECT id, kind, name, year, tmdb_id, metadata, locked_fields FROM titles WHERE id = $1").bind(id).fetch_optional(&self.pool).await? else {
            return Ok(Outcome::Skipped);
        };
        if t.tmdb_id.is_none() && self.repair_letterless(&t).await? {
            if let Some(fresh) = sqlx::query_as::<_, TitleRow>("SELECT id, kind, name, year, tmdb_id, metadata, locked_fields FROM titles WHERE id = $1").bind(id).fetch_optional(&self.pool).await? {
                t = fresh;
            }
        }
        let is_show = match t.kind.as_str() {
            "movie" => false,
            "show" => true,
            _ => return Ok(Outcome::Skipped),
        };
        let known = t
            .tmdb_id
            .or_else(|| t.metadata.get("tmdbId").and_then(Value::as_i64));
        let (tmdb_id, found_by_search) = match known {
            Some(k) => (k, None),
            None => match self.find(&t, is_show).await? {
                Some((k, confidence)) => (k, Some(confidence)),
                None => {
                    let hint = self.other_kind_hint(&t, is_show).await.unwrap_or(None);
                    sqlx::query("UPDATE titles SET metadata = (metadata - 'otherKindMatch') || jsonb_build_object('enrichedAt', now(), 'tmdbMatched', false, 'matcherVersion', $2::int) || coalesce($3::jsonb, '{}'::jsonb) WHERE id = $1")
                        .bind(id)
                        .bind(MATCHER_VERSION)
                        .bind(hint.map(|h| json!({"otherKindMatch": h})))
                        .execute(&self.pool)
                        .await?;
                    return Ok(Outcome::NoMatch);
                }
            },
        };
        if let Some(confidence) = found_by_search {
            if confidence >= REVIEW_THRESHOLD {
                if let Some(into) = self.merge_target(t.id, &t.kind, tmdb_id).await? {
                    let mut tx = self.pool.begin().await?;
                    tachyon_catalog::merge_titles(&mut tx, t.id, into).await?;
                    tx.commit().await?;
                    tracing::info!("{} {} \"{}\" is tmdb {tmdb_id}, which {} {into} already is: merged into it", t.kind, t.id, t.name, t.kind);
                    return Ok(Outcome::Matched { tmdb_id });
                }
            }
        }
        let details = match if is_show {
            self.tmdb.tv(tmdb_id).await
        } else {
            self.tmdb.movie(tmdb_id).await
        } {
            Ok(d) => d,
            // A stale or wrong id (e.g. from Plex): remember that, so we do not retry forever.
            Err(e) if e.is_not_found() => {
                sqlx::query("UPDATE titles SET metadata = metadata || jsonb_build_object('enrichedAt', now(), 'tmdbMatched', false, 'matcherVersion', $2::int) WHERE id = $1").bind(id).bind(MATCHER_VERSION).execute(&self.pool).await?;
                return Ok(Outcome::NoMatch);
            }
            Err(e) => return Err(e.into()),
        };
        self.apply_details(&t, is_show, &details, found_by_search)
            .await?;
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
        // (A title that was enriched but never matched has no seasons yet.)
        let refresh = t.metadata.get("enrichedAt").is_some()
            && t.metadata.get("tmdbMatched").and_then(Value::as_bool) == Some(true);
        // ... unless its episodes predate their ratings and credits (`episodeExtras`).
        if is_show && (!refresh || t.metadata.get("episodeExtras").is_none()) {
            self.apply_seasons(&t, &details).await?;
        }
        Ok(Outcome::Matched { tmdb_id })
    }

    // ---- manual matching ---------------------------------------------------------------

    /// TMDB search for the fix-match dialog. `is_show` picks TV or movies.
    pub async fn search(
        &self,
        is_show: bool,
        query: &str,
        year: Option<i32>,
    ) -> Result<Vec<MatchCandidate>, TmdbError> {
        let hits = if is_show {
            self.tmdb.search_tv(query, year).await?
        } else {
            self.tmdb.search_movie(query, year).await?
        };
        Ok(hits
            .into_iter()
            .take(20)
            .map(|h| MatchCandidate {
                tmdb_id: h.id,
                title: h.names().first().map(|s| s.to_string()).unwrap_or_default(),
                year: h.year(),
                overview: h.overview.clone().filter(|s| !s.is_empty()),
                poster: h
                    .poster_path
                    .as_deref()
                    .map(|p| self.tmdb.image_url("w185", p)),
            })
            .collect())
    }

    /// The artwork TMDB offers for a movie or show.
    pub async fn images(&self, is_show: bool, tmdb_id: i64) -> Result<ImageChoices, TmdbError> {
        let imgs = self.tmdb.images(is_show, tmdb_id).await?;
        let pick = |list: &[tmdb::ImageRef], thumb: &str| -> Vec<ImageChoice> {
            let mut v: Vec<&tmdb::ImageRef> = list
                .iter()
                .filter(|i| matches!(i.iso_639_1.as_deref(), None | Some("") | Some("en")))
                .collect();
            v.sort_by(|a, b| {
                b.vote_average
                    .total_cmp(&a.vote_average)
                    .then(b.width.cmp(&a.width))
            });
            v.into_iter()
                .take(24)
                .map(|i| ImageChoice {
                    path: i.file_path.clone(),
                    thumb: self.tmdb.image_url(thumb, &i.file_path),
                    width: i.width,
                })
                .collect()
        };
        Ok(ImageChoices {
            posters: pick(&imgs.posters, "w342"),
            backdrops: pick(&imgs.backdrops, "w780"),
            logos: pick(&imgs.logos, "w300"),
        })
    }

    /// Use a TMDB image for a slot (`poster`, `backdrop` or `logo`): download it into the art
    /// store and return its `/art/` URL.
    pub async fn fetch_choice(&self, slot: &str, path: &str) -> Result<String, EnrichError> {
        let size = match slot {
            "poster" => "w780",
            "backdrop" => "original",
            "logo" => "w500",
            _ => {
                return Err(EnrichError::Invalid(
                    "slot must be poster, backdrop or logo".into(),
                ))
            }
        };
        if !valid_image_path(path) {
            return Err(EnrichError::Invalid("not a TMDB image path".into()));
        }
        self.fetch_art(size, path)
            .await
            .map(|k| art::url_for(&k))
            .ok_or_else(|| EnrichError::Source("could not download that image from TMDB".into()))
    }

    /// Point a movie or show at a TMDB title the admin picked, and refresh its metadata.
    ///
    /// Fields the admin locked keep their values. What TMDB filled in before (overview, genres,
    /// artwork, credits, season and episode details, ...) is replaced by the new title's. A show
    /// keeps its seasons and episodes, which stay attached by number. The TMDB id itself is set
    /// and locked: choosing it is the admin's decision, so enrichment will not undo it.
    pub async fn rematch(&self, id: i64, tmdb_id: i64) -> Result<Outcome, EnrichError> {
        let Some(t) = sqlx::query_as::<_, TitleRow>("SELECT id, kind, name, year, tmdb_id, metadata, locked_fields FROM titles WHERE id = $1").bind(id).fetch_optional(&self.pool).await? else {
            return Ok(Outcome::Skipped);
        };
        let is_show = match t.kind.as_str() {
            "movie" => false,
            "show" => true,
            _ => return Ok(Outcome::Skipped),
        };
        let details = if is_show {
            self.tmdb.tv(tmdb_id).await?
        } else {
            self.tmdb.movie(tmdb_id).await?
        };
        let owner: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM titles WHERE kind = $1 AND tmdb_id = $2 AND id <> $3",
        )
        .bind(&t.kind)
        .bind(tmdb_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        if let Some(other) = owner {
            return Err(EnrichError::Duplicate(other));
        }
        let name = self
            .localized(&details)
            .title
            .unwrap_or_else(|| details.display_name().to_owned());
        let year = details.date().and_then(|d| tmdb::year_of(Some(d)));
        reset_for_match(&self.pool, &t, Some((&name, year, tmdb_id))).await?;
        self.enrich_title(id).await
    }

    /// Title, overview and tagline in the configured language: what TMDB answered for it, else
    /// the translation for that language, else the English one.
    fn localized(&self, d: &Details) -> Localized {
        let pick = |own: Option<&str>,
                    f: &dyn Fn(&tmdb::TranslationData) -> Option<String>|
         -> Option<String> {
            own.filter(|s| !s.is_empty())
                .map(str::to_owned)
                .or_else(|| {
                    d.translation(self.tmdb.language())
                        .and_then(f)
                        .filter(|s| !s.is_empty())
                })
                .or_else(|| d.translation("en").and_then(f).filter(|s| !s.is_empty()))
        };
        Localized {
            title: pick(Some(d.display_name()), &|t| {
                t.title.clone().or_else(|| t.name.clone())
            }),
            overview: pick(d.overview.as_deref(), &|t| t.overview.clone()),
            tagline: pick(d.tagline.as_deref(), &|t| t.tagline.clone()),
        }
    }

    async fn run_search(
        &self,
        is_show: bool,
        q: &Query,
        year: Option<i32>,
    ) -> Result<Vec<SearchHit>, TmdbError> {
        if is_show {
            self.tmdb.search_tv_in(&q.text, year, q.lang).await
        } else {
            self.tmdb.search_movie_in(&q.text, year, q.lang).await
        }
    }

    /// The TMDB movie or show a title is, searched for under its cleaned name first and then under
    /// rewrites of it (see [`variants::variants`]), one query at a time and stopping at the first
    /// match: each query costs a slot of the shared rate limit.
    async fn find(&self, t: &TitleRow, is_show: bool) -> Result<Option<(i64, f64)>, TmdbError> {
        let qs = variants::variants(&t.name);
        let Some(primary) = qs.first() else {
            return Ok(None);
        };
        // The cleaned title: with the year, then without, as before ...
        if let Some(y) = t.year {
            if let Some((h, c)) = pick_match_scored(
                &self.run_search(is_show, primary, Some(y)).await?,
                &primary.text,
                t.year,
            ) {
                return Ok(Some((h.id, c)));
            }
        }
        let any_year = self.run_search(is_show, primary, None).await?;
        if let Some((h, c)) = pick_match_scored(&any_year, &primary.text, t.year) {
            return Ok(Some((h.id, c)));
        }
        // A show filed by year ("Running Man (2022)", "Running Man (2023)" …) is one show that
        // began earlier: take the show of that name that was already running by then.
        if is_show {
            if let Some((h, c)) = pick_running_show(&any_year, &primary.text, t.year) {
                return Ok(Some((h.id, c)));
            }
        }
        // ... then a year either side (a folder year is often the release or the disc year).
        if let Some(y) = t.year {
            for near in [y - 1, y + 1] {
                if let Some((h, c)) = pick_match_scored(
                    &self.run_search(is_show, primary, Some(near)).await?,
                    &primary.text,
                    t.year,
                ) {
                    return Ok(Some((h.id, c)));
                }
            }
        }
        // The rewrites. A year narrows TMDB's results to the right film, so it is used when we
        // have one; without it only a longer name is trusted (a lone "Man" would match anything).
        for q in qs.iter().skip(1) {
            let hits = if t.year.is_some() {
                self.run_search(is_show, q, t.year).await?
            } else if normalize_title(&q.text).chars().count() >= 8 {
                self.run_search(is_show, q, None).await?
            } else {
                continue;
            };
            let found = if q.derived {
                pick_match_scored(&hits, &q.text, t.year)
                    .map(|(h, c)| (h, c.min(DERIVED_CONFIDENCE_CAP)))
            } else {
                pick_match_scored(&hits, &q.text, t.year)
            };
            if let Some((h, c)) = found {
                return Ok(Some((h.id, c)));
            }
        }
        Ok(None)
    }

    /// When a film's name still has an episode marker, or a show has no episodes at all, the
    /// parse may have mistaken one for the other: look for the title under the other kind.
    /// Only reported (as `otherKindMatch` in the metadata, for review): changing a title's kind
    /// would orphan its files or episodes.
    async fn other_kind_hint(
        &self,
        t: &TitleRow,
        is_show: bool,
    ) -> Result<Option<Value>, TmdbError> {
        let ambiguous = if is_show {
            sqlx::query_scalar::<_, bool>(
                "SELECT NOT EXISTS (SELECT 1 FROM titles WHERE parent_id = $1)",
            )
            .bind(t.id)
            .fetch_one(&self.pool)
            .await
            .unwrap_or(false)
        } else {
            variants::looks_like_episode(&t.name)
        };
        if !ambiguous {
            return Ok(None);
        }
        let Some(primary) = variants::variants(&t.name).into_iter().next() else {
            return Ok(None);
        };
        let other = !is_show;
        let mut found: Option<(i64, f64)> = None;
        for year in [t.year, None] {
            if found.is_none() {
                let hits = self.run_search(other, &primary, year).await?;
                found = pick_match_scored(&hits, &primary.text, t.year).map(|(h, c)| (h.id, c));
            }
            if t.year.is_none() {
                break;
            }
        }
        Ok(found.filter(|(_, c)| *c >= HINT_MIN_CONFIDENCE).map(|(id, c)| json!({"kind": if other { "show" } else { "movie" }, "tmdbId": id, "confidence": c})))
    }

    pub(crate) async fn fetch_art(&self, size: &str, path: &str) -> Option<String> {
        let url = self.tmdb.image_url(size, path);
        match self
            .art
            .fetch(&format!("tmdb:{size}{path}"), &url, &[])
            .await
        {
            Ok(k) => Some(k),
            Err(e) => {
                tracing::debug!("tmdb image {path}: {e}");
                None
            }
        }
    }

    async fn apply_details(
        &self,
        t: &TitleRow,
        is_show: bool,
        d: &Details,
        confidence: Option<f64>,
    ) -> Result<(), EnrichError> {
        let mut set = Map::new();
        let mut fill = Map::new();
        set.insert("tmdbId".into(), json!(d.id));
        set.insert("enrichedAt".into(), json!(chrono::Utc::now().to_rfc3339()));
        set.insert("tmdbMatched".into(), json!(true));
        if let Some(c) = confidence {
            set.insert("matchConfidence".into(), json!((c * 100.0).round() / 100.0));
            set.insert("matchSource".into(), json!("auto"));
        }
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
        let names = |v: &[tmdb::Named]| {
            v.iter()
                .map(|n| n.name.clone())
                .filter(|n| !n.is_empty())
                .collect::<Vec<_>>()
        };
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
        let trailers: Vec<Value> = d
            .trailers(6)
            .into_iter()
            .map(|v| json!({"key": v.key, "name": v.name, "type": v.kind}))
            .collect();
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
        let spoken = d.spoken_language_codes();
        if !spoken.is_empty() {
            set.insert("spokenLanguages".into(), json!(spoken));
        }
        let countries = d.country_codes();
        if !countries.is_empty() {
            set.insert("originCountry".into(), json!(countries));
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
        if is_show {
            // What the Binge ready and Returning badges check besides the status
            if let Some(n) = d.number_of_episodes.filter(|&n| n > 0) {
                set.insert("tmdbEpisodes".into(), json!(n));
            }
            let next = d
                .next_episode_to_air
                .as_ref()
                .and_then(|n| n.air_date.clone())
                .filter(|s| !s.is_empty());
            set.insert("nextAirDate".into(), json!(next));
        }
        if let Some(tag) = local.tagline.as_deref().filter(|s| !s.is_empty()) {
            fill.insert("tagline".into(), json!(tag));
        }

        // Artwork: only the slots that are still empty.
        let locked = &t.locked_fields;
        // A poster Tachyon made from the video (tachyon-poster) gives way to a real one.
        let generated = t.metadata.get("posterGenerated").and_then(Value::as_bool) == Some(true);
        let has = |k: &str| {
            (t.metadata.get(k).and_then(Value::as_str).is_some() && !(k == "poster" && generated))
                || locks::is_locked(locked, k)
        };
        let images = d.images.clone().unwrap_or_default();
        let poster = tmdb::best_image(&images.posters)
            .map(|i| i.file_path.clone())
            .or(d.poster_path.clone());
        let backdrop = tmdb::best_image(&images.backdrops)
            .map(|i| i.file_path.clone())
            .or(d.backdrop_path.clone());
        let logo = tmdb::best_image(&images.logos).map(|i| i.file_path.clone());
        let (poster_key, backdrop_key, logo_key) = futures::join!(
            async {
                if has("poster") {
                    None
                } else {
                    match &poster {
                        Some(p) => self.fetch_art("w780", p).await,
                        None => None,
                    }
                }
            },
            async {
                if has("backdrop") {
                    None
                } else {
                    match &backdrop {
                        Some(p) => self.fetch_art("original", p).await,
                        None => None,
                    }
                }
            },
            async {
                if has("logo") {
                    None
                } else {
                    match &logo {
                        Some(p) => self.fetch_art("w500", p).await,
                        None => None,
                    }
                }
            },
        );
        if let Some(k) = &poster_key {
            if generated {
                set.insert("poster".into(), json!(art::url_for(k)));
                set.insert("posterGenerated".into(), json!(false));
            } else {
                fill.insert("poster".into(), json!(art::url_for(k)));
            }
        }
        if let Some(k) = backdrop_key {
            fill.insert("backdrop".into(), json!(art::url_for(&k)));
        }
        if let Some(k) = logo_key {
            fill.insert("logo".into(), json!(art::url_for(&k)));
        }
        if !has("bg") && !locks::is_locked(locked, "poster") {
            let key = poster_key.or_else(|| {
                t.metadata
                    .get("poster")
                    .and_then(Value::as_str)
                    .and_then(art::key_from_url)
                    .map(str::to_owned)
            });
            if let Some(key) = key {
                if let Ok((bg, ink)) = self.art.palette(&key).await {
                    fill.insert("bg".into(), json!(bg));
                    fill.insert("ink".into(), json!(ink));
                }
            }
        }

        // The tmdb id column is unique per kind: leave it off when another title owns it.
        let owner: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM titles WHERE kind = $1 AND tmdb_id = $2 AND id <> $3",
        )
        .bind(&t.kind)
        .bind(d.id)
        .bind(t.id)
        .fetch_optional(&self.pool)
        .await?;
        let tmdb_col = match owner {
            Some(other) => {
                tracing::warn!("tmdb {} already belongs to {} {other}; not setting it on {} {} (candidate to merge)", d.id, t.kind, t.kind, t.id);
                set.insert("tmdbDuplicateOf".into(), json!(other));
                None
            }
            None => Some(d.id),
        };
        let air = d.date().map(str::to_owned);
        // TMDB's title replaces a filed name that isn't really a name: no letters at all (a disc's
        // 00000.m2ts), all one case ("1 happy family usa" from 1.happy.family.usa), or the same
        // words with worse punctuation ("1 Happy Family USA" for "#1 Happy Family USA"). A name
        // that reads like a name of its own keeps the one it was filed under. A collection's
        // index in front ("039 Raiders of the Lost Ark") counts as worse punctuation, and so does a
        // release site's address ("www 1TamilMV de - A Deadly Affair...") ending in TMDB's title.
        let mut fixed_name = local
            .title
            .clone()
            .or_else(|| Some(d.display_name().to_owned()))
            .filter(|n| n.chars().any(char::is_alphabetic));
        // Another title already filed under that name and year (one name per kind and year): keep
        // this one's name rather than fail the whole update. The tmdb id check above flags it to merge.
        if let Some(n) = fixed_name.as_deref() {
            let clash: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM titles o, titles me WHERE me.id = $1 AND o.id <> me.id AND o.kind = me.kind
                     AND lower(o.name) = lower($2) AND coalesce(o.year, 0) = coalesce(me.year, 0))",
            )
            .bind(t.id)
            .bind(n)
            .fetch_one(&self.pool)
            .await?;
            if clash {
                fixed_name = None;
            }
        }
        locks::strip_locked(&mut set, locked);
        locks::strip_locked(&mut fill, locked);
        sqlx::query(
            "UPDATE titles SET
                 tmdb_id = COALESCE(tmdb_id, $2),
                 imdb_id = COALESCE(imdb_id, $3),
                 tvdb_id = COALESCE(tvdb_id, $4),
                 overview = CASE WHEN 'overview' = ANY(locked_fields) THEN overview ELSE COALESCE(NULLIF(overview, ''), NULLIF($5, '')) END,
                 air_date = COALESCE(air_date, $6::date),
                 metadata = ($7::jsonb || metadata) || $8::jsonb,
                 name = CASE WHEN $9::text IS NOT NULL AND NOT ('title' = ANY(locked_fields)) AND (
                     name !~ '[[:alpha:]]'
                     OR name = lower(name) OR name = upper(name)
                     OR lower(regexp_replace(name, '[^[:alnum:]]', '', 'g')) = lower(regexp_replace($9, '[^[:alnum:]]', '', 'g'))
                     OR (name ~* '^www[. ]' AND right(lower(regexp_replace(name, '[^[:alnum:]]', '', 'g')), length(lower(regexp_replace($9, '[^[:alnum:]]', '', 'g')))) = lower(regexp_replace($9, '[^[:alnum:]]', '', 'g')))
                     OR (name ~ '^[0-9]{2,4}([[:space:]]+-[[:space:]]+|[[:space:]]*[.-][[:space:]]*|[[:space:]]+)[[:alpha:]]'
                         AND lower(regexp_replace(regexp_replace(name, '^[0-9]{2,4}[^[:alnum:]]*', ''), '[^[:alnum:]]', '', 'g')) = lower(regexp_replace($9, '[^[:alnum:]]', '', 'g')))) THEN $9 ELSE name END,
                 sort_name = CASE WHEN $9::text IS NOT NULL AND NOT ('title' = ANY(locked_fields)) AND (
                     name !~ '[[:alpha:]]'
                     OR name = lower(name) OR name = upper(name)
                     OR lower(regexp_replace(name, '[^[:alnum:]]', '', 'g')) = lower(regexp_replace($9, '[^[:alnum:]]', '', 'g'))
                     OR (name ~* '^www[. ]' AND right(lower(regexp_replace(name, '[^[:alnum:]]', '', 'g')), length(lower(regexp_replace($9, '[^[:alnum:]]', '', 'g')))) = lower(regexp_replace($9, '[^[:alnum:]]', '', 'g')))
                     OR (name ~ '^[0-9]{2,4}([[:space:]]+-[[:space:]]+|[[:space:]]*[.-][[:space:]]*|[[:space:]]+)[[:alpha:]]'
                         AND lower(regexp_replace(regexp_replace(name, '^[0-9]{2,4}[^[:alnum:]]*', ''), '[^[:alnum:]]', '', 'g')) = lower(regexp_replace($9, '[^[:alnum:]]', '', 'g')))) AND NOT ('sortTitle' = ANY(locked_fields)) THEN $10 ELSE sort_name END,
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
        .bind(fixed_name.as_deref())
        .bind(fixed_name.as_deref().map(tachyon_catalog::sort_name_of))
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
            self.mark_episode_extras(t.id).await?;
            return Ok(());
        }
        let layout = AbsoluteMap::new(&d.seasons);
        let season1_max = children
            .iter()
            .filter(|c| c.season_number == 1)
            .filter_map(|c| c.ep_number)
            .max()
            .unwrap_or(0);
        let absolute = layout.is_absolute(season1_max);
        if absolute {
            tracing::info!("show {} ({}) is numbered absolutely: mapping {season1_max} episodes across TMDB seasons", t.id, t.name);
        }

        // Which TMDB seasons we need.
        let have: HashSet<i32> = children.iter().map(|c| c.season_number).collect();
        let mut wanted: Vec<i32> = d
            .seasons
            .iter()
            .map(|s| s.season_number)
            .filter(|n| have.contains(n))
            .collect();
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
            let Some(ts) = tmdb_seasons.get(&n) else {
                continue;
            };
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
            let Some(info) = tmdb_seasons
                .get(&tmdb_season)
                .and_then(|s| s.episodes.iter().find(|e| e.episode_number == tmdb_ep))
            else {
                continue;
            };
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
                set: episode_extras(info),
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
        self.mark_episode_extras(t.id).await?;
        Ok(())
    }

    /// Episodes now carry TMDB's rating and credits; a show enriched before that gets them on its
    /// next pass (see `pending`).
    async fn mark_episode_extras(&self, show: i64) -> Result<(), sqlx::Error> {
        sqlx::query("UPDATE titles SET metadata = metadata || '{\"episodeExtras\": true}'::jsonb WHERE id = $1").bind(show).execute(&self.pool).await?;
        Ok(())
    }

    async fn write(&self, rows: &[Row]) -> Result<(), sqlx::Error> {
        if rows.is_empty() {
            return Ok(());
        }
        sqlx::query(UPDATE_ROWS)
            .bind(serde_json::to_value(rows).expect("rows serialise"))
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// `(enriched, total)` movies and shows.
pub async fn counts(pool: &PgPool) -> Result<(i64, i64), sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT count(*) FILTER (WHERE metadata ? 'enrichedAt'), count(*) FROM titles WHERE kind IN ('movie', 'show') AND {}",
        tachyon_catalog::in_a_library("titles")
    ))
    .fetch_one(pool)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(id: i64, name: &str, date: &str, pop: f64) -> SearchHit {
        SearchHit {
            id,
            title: Some(name.into()),
            release_date: Some(date.into()),
            popularity: pop,
            ..Default::default()
        }
    }

    #[test]
    fn matches_exact_normalised_name_and_year() {
        let hits = [
            hit(1, "Heat", "2023-01-01", 90.0),
            hit(2, "Heat", "1995-12-15", 20.0),
            hit(3, "Heat Wave", "1995-01-01", 99.0),
        ];
        assert_eq!(pick_match(&hits, "Heat", Some(1995)).map(|h| h.id), Some(2));
        // no year: most popular exact name
        assert_eq!(pick_match(&hits, "heat", None).map(|h| h.id), Some(1));
        // a year more than one away is a different film
        assert_eq!(pick_match(&hits, "Heat", Some(2010)).map(|h| h.id), None);
    }

    #[test]
    fn matches_across_punctuation_and_accents() {
        let hits = [
            hit(1, "Amélie", "2001-04-25", 10.0),
            hit(2, "Spider-Man", "2002-05-01", 10.0),
        ];
        assert_eq!(
            pick_match(&hits, "Amelie", Some(2001)).map(|h| h.id),
            Some(1)
        );
        assert_eq!(
            pick_match(&hits, "Spider Man", Some(2002)).map(|h| h.id),
            Some(2)
        );
        assert_eq!(pick_match(&hits, "", None).map(|h| h.id), None);
    }

    #[test]
    fn year_off_by_one_is_tolerated_and_nearest_wins() {
        let hits = [
            hit(1, "Dune", "2021-10-22", 10.0),
            hit(2, "Dune", "2020-01-01", 50.0),
        ];
        assert_eq!(pick_match(&hits, "Dune", Some(2021)).map(|h| h.id), Some(1));
        assert_eq!(pick_match(&hits, "Dune", Some(2022)).map(|h| h.id), Some(1));
    }

    #[test]
    fn matches_shows_by_name_field() {
        let h = SearchHit {
            id: 5,
            name: Some("One Piece".into()),
            first_air_date: Some("1999-10-20".into()),
            ..Default::default()
        };
        assert_eq!(
            pick_match(&[h], "One Piece", Some(1999)).map(|h| h.id),
            Some(5)
        );
    }
}

/// An episode's TMDB rating (when enough people voted), directors, writers and guest stars.
fn episode_extras(info: &crate::tmdb::EpisodeInfo) -> Value {
    let mut set = Map::new();
    if let (Some(r), Some(n)) = (info.vote_average, info.vote_count) {
        if r > 0.0 && n >= 3 {
            set.insert("rating".into(), json!((r * 10.0).round() / 10.0));
            set.insert("ratingVotes".into(), json!(n));
        }
    }
    let jobs = |want: &[&str]| -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for c in info
            .crew
            .iter()
            .filter(|c| c.job.as_deref().is_some_and(|j| want.contains(&j)))
        {
            if !c.name.is_empty() && !out.contains(&c.name) {
                out.push(c.name.clone());
            }
        }
        out
    };
    let directors = jobs(&["Director"]);
    let writers = jobs(&["Writer", "Teleplay", "Story", "Screenplay"]);
    if !directors.is_empty() {
        set.insert("directors".into(), json!(directors));
    }
    if !writers.is_empty() {
        set.insert("writers".into(), json!(writers));
    }
    let guests: Vec<Value> = info
        .guest_stars
        .iter()
        .filter(|g| !g.name.is_empty())
        .take(12)
        .map(|g| json!({"name": g.name, "character": g.character.as_deref().unwrap_or("")}))
        .collect();
    if !guests.is_empty() {
        set.insert("guestStars".into(), json!(guests));
    }
    Value::Object(set)
}

#[cfg(test)]
mod episode_extras_tests {
    use super::*;

    #[test]
    fn episodes_keep_their_rating_crew_and_guests() {
        let info: crate::tmdb::EpisodeInfo = serde_json::from_value(json!({
            "episode_number": 4, "vote_average": 8.36, "vote_count": 41,
            "crew": [{"name": "Ben Stiller", "job": "Director"}, {"name": "Dan Erickson", "job": "Writer"}, {"name": "Someone", "job": "Editor"}],
            "guest_stars": [{"name": "Christopher Walken", "character": "Burt"}]
        }))
        .unwrap();
        let v = episode_extras(&info);
        assert_eq!(v["rating"], 8.4);
        assert_eq!(v["directors"], json!(["Ben Stiller"]));
        assert_eq!(v["writers"], json!(["Dan Erickson"]));
        assert_eq!(v["guestStars"][0]["character"], "Burt");
        let few: crate::tmdb::EpisodeInfo = serde_json::from_value(
            json!({"episode_number": 1, "vote_average": 10.0, "vote_count": 1}),
        )
        .unwrap();
        assert_eq!(episode_extras(&few), json!({}), "one vote isn't a rating");
    }
}
