//! The deeper metadata passes of the worker: credits and people, TMDB collections, and the
//! optional OMDb, fanart.tv and AniList sources. Everything here is best effort and runs after a
//! title is already playable; none of it is on a playback path.

use std::collections::HashSet;
use std::future::Future;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

use serde_json::{json, Value};

use crate::anilist::{self, AniListClient};
use crate::art;
use crate::enrich::{EnrichError, Enricher};
use crate::fanart::{self, FanartClient};
use crate::omdb::{self, OmdbClient, OmdbError};
use crate::tmdb::{self, CollectionRef, Details, PersonDetails};

/// Cast kept per title (billing order).
const CAST_LIMIT: usize = 30;
/// A TMDB collection is refreshed when older than this.
const COLLECTION_TTL_DAYS: i64 = 14;
/// How long an OMDb / fanart.tv / AniList answer is reused.
const OMDB_TTL_DAYS: i64 = 7;
const FANART_TTL_DAYS: i64 = 30;
const ANILIST_TTL_DAYS: i64 = 30;
/// OMDb's free key allows 1000 requests a day; once it says so, leave it alone for this long.
const OMDB_PAUSE_SECS: i64 = 6 * 3600;
/// Filmography entries kept per person.
const FILMOGRAPHY_LIMIT: usize = 400;

/// The optional sources; each is off unless its client is set.
#[derive(Clone, Default)]
pub struct Extras {
    pub omdb: Option<OmdbClient>,
    pub fanart: Option<FanartClient>,
    pub anilist: Option<AniListClient>,
    /// Fetch people's own pages (biography, filmography) from TMDB.
    pub people: bool,
}

impl Extras {
    pub fn any(&self) -> bool {
        self.omdb.is_some() || self.fanart.is_some() || self.anilist.is_some() || self.people
    }
}

/// Shared in-memory state of the passes.
#[derive(Default)]
pub struct State {
    /// `source:id` pairs that failed this session, so a bad one is not retried every round.
    failed: Mutex<HashSet<String>>,
    omdb_paused_until: AtomicI64,
}

impl State {
    fn failed_ids(&self, source: &str) -> Vec<i64> {
        let prefix = format!("{source}:");
        self.failed
            .lock()
            .map(|f| {
                f.iter()
                    .filter_map(|k| k.strip_prefix(&prefix)?.parse().ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn fail(&self, source: &str, id: i64) {
        if let Ok(mut f) = self.failed.lock() {
            f.insert(format!("{source}:{id}"));
        }
    }
}

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

fn photo_url(tmdb: &tmdb::TmdbClient, size: &str, path: Option<&str>) -> Option<String> {
    path.filter(|p| !p.is_empty())
        .map(|p| tmdb.image_url(size, p))
}

fn date_of(s: Option<&str>) -> Option<chrono::NaiveDate> {
    s.and_then(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
}

/// A person's filmography as stored: newest first, one entry per (title, department, role).
pub fn build_filmography(tmdb: &tmdb::TmdbClient, p: &PersonDetails) -> Vec<Value> {
    let Some(cc) = &p.combined_credits else {
        return Vec::new();
    };
    let entry = |c: &tmdb::PersonCredit, dept: &str| {
        let kind = match c.media_type.as_str() {
            "movie" => "movie",
            "tv" => "show",
            _ => return None,
        };
        if c.display_name().is_empty() {
            return None;
        }
        Some((
            c.year().unwrap_or(0),
            json!({
                "tmdbId": c.id, "kind": kind, "title": c.display_name(), "year": c.year(),
                "poster": photo_url(tmdb, "w342", c.poster_path.as_deref()),
                "department": dept,
                "character": c.character.as_deref().filter(|s| !s.is_empty()),
                "job": c.job.as_deref().filter(|s| !s.is_empty()),
            }),
        ))
    };
    let mut out: Vec<(i32, Value)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for (c, dept) in cc
        .cast
        .iter()
        .map(|c| (c, "cast"))
        .chain(cc.crew.iter().map(|c| (c, "crew")))
    {
        let Some((year, v)) = entry(c, dept) else {
            continue;
        };
        let key = format!(
            "{}:{}:{dept}:{}",
            v["kind"],
            c.id,
            c.character.as_deref().or(c.job.as_deref()).unwrap_or("")
        );
        if seen.insert(key) {
            out.push((year, v));
        }
    }
    // Unreleased titles (no year) first, then newest.
    out.sort_by_key(|(y, _)| if *y == 0 { i32::MIN } else { *y });
    out.reverse();
    out.truncate(FILMOGRAPHY_LIMIT);
    out.into_iter().map(|(_, v)| v).collect()
}

/// The eight best known titles of a person, by popularity.
pub fn build_known_for(tmdb: &tmdb::TmdbClient, p: &PersonDetails) -> Vec<Value> {
    let Some(cc) = &p.combined_credits else {
        return Vec::new();
    };
    let mut all: Vec<&tmdb::PersonCredit> = cc
        .cast
        .iter()
        .chain(cc.crew.iter())
        .filter(|c| matches!(c.media_type.as_str(), "movie" | "tv") && !c.display_name().is_empty())
        .collect();
    all.sort_by(|a, b| b.popularity.total_cmp(&a.popularity));
    let mut seen = HashSet::new();
    all.into_iter()
        .filter(|c| seen.insert((c.media_type.clone(), c.id)))
        .take(8)
        .map(|c| json!({"tmdbId": c.id, "kind": if c.media_type == "tv" { "show" } else { "movie" }, "title": c.display_name(), "year": c.year(), "poster": photo_url(tmdb, "w342", c.poster_path.as_deref())}))
        .collect()
}

impl Enricher {
    /// Forget the failures of this session (the worker calls it when it goes idle).
    pub fn reset_failures(&self) {
        if let Ok(mut f) = self.state.failed.lock() {
            f.clear();
        }
    }

    // ---- credits -----------------------------------------------------------------------

    /// Replace a title's credits (cast, directors, writers, creators) and create the people.
    pub(crate) async fn apply_credits(
        &self,
        title_id: i64,
        d: &Details,
    ) -> Result<(), EnrichError> {
        // (tmdb person id, name, photo, role, character, job, position)
        let mut rows: Vec<Value> = Vec::new();
        let mut seen: HashSet<(i64, &str, String)> = HashSet::new();
        let mut push = |id: Option<i64>,
                        name: &str,
                        photo: Option<String>,
                        role: &'static str,
                        character: Option<&str>,
                        job: Option<&str>,
                        pos: usize| {
            let Some(id) = id.filter(|&i| i > 0) else {
                return;
            };
            if name.is_empty() || !seen.insert((id, role, job.unwrap_or("").to_owned())) {
                return;
            }
            rows.push(json!({"tmdb": id, "name": name, "photo": photo, "role": role, "character": character.filter(|s| !s.is_empty()), "job": job, "pos": pos}));
        };
        for c in d.top_cast(CAST_LIMIT) {
            push(
                c.id,
                &c.name,
                photo_url(&self.tmdb, "w185", c.profile_path.as_deref()),
                "cast",
                c.character.as_deref(),
                None,
                c.order.unwrap_or(0).max(0) as usize,
            );
        }
        if let Some(cr) = &d.credits {
            for (i, c) in cr.crew.iter().enumerate() {
                let Some(job) = c.job.as_deref() else {
                    continue;
                };
                if let Some(role) = tmdb::crew_role(job) {
                    push(
                        c.id,
                        &c.name,
                        photo_url(&self.tmdb, "w185", c.profile_path.as_deref()),
                        role,
                        None,
                        Some(job),
                        i,
                    );
                }
            }
        }
        for (i, c) in d.created_by.iter().enumerate() {
            push(
                c.id,
                &c.name,
                photo_url(&self.tmdb, "w185", c.profile_path.as_deref()),
                "creator",
                None,
                Some("Creator"),
                i,
            );
        }
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM credits WHERE title_id = $1")
            .bind(title_id)
            .execute(&mut *tx)
            .await?;
        if !rows.is_empty() {
            sqlx::query(
                "WITH r AS (SELECT * FROM jsonb_to_recordset($2::jsonb) AS x(tmdb bigint, name text, photo text, role text, character text, job text, pos int)),
                      p AS (INSERT INTO people (tmdb_id, name, photo)
                            SELECT DISTINCT ON (tmdb) tmdb, name, photo FROM r
                            ON CONFLICT (tmdb_id) DO UPDATE SET photo = COALESCE(people.photo, EXCLUDED.photo)
                            RETURNING id, tmdb_id)
                 INSERT INTO credits (title_id, person_id, role, character, job, position)
                 SELECT $1, p.id, r.role, r.character, r.job, r.pos FROM r JOIN p ON p.tmdb_id = r.tmdb
                 ON CONFLICT DO NOTHING",
            )
            .bind(title_id)
            .bind(Value::Array(rows))
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    // ---- collections -------------------------------------------------------------------

    /// Make sure the TMDB collection is known (with its missing films) and, the first time, that a
    /// Tachyon collection of kind `tmdb` exists for it.
    pub(crate) async fn ensure_collection(&self, c: &CollectionRef) -> Result<(), EnrichError> {
        let known: Option<bool> = sqlx::query_scalar("SELECT fetched_at > now() - make_interval(days => $2) FROM tmdb_collections WHERE tmdb_id = $1")
            .bind(c.id)
            .bind(COLLECTION_TTL_DAYS as i32)
            .fetch_optional(&self.pool)
            .await?;
        if known == Some(true) {
            return Ok(());
        }
        let det = self.tmdb.collection(c.id).await?;
        let parts: Vec<Value> = det
            .parts
            .iter()
            .map(|p| {
                json!({"tmdbId": p.id, "title": p.title, "year": tmdb::year_of(p.release_date.as_deref()), "releaseDate": p.release_date.as_deref().filter(|s| !s.is_empty()),
                       "poster": photo_url(&self.tmdb, "w342", p.poster_path.as_deref()), "overview": p.overview.as_deref().filter(|s| !s.is_empty())})
            })
            .collect();
        let name = if det.name.is_empty() {
            c.name.clone()
        } else {
            det.name.clone()
        };
        sqlx::query(
            "INSERT INTO tmdb_collections (tmdb_id, name, overview, poster, backdrop, parts, fetched_at)
             VALUES ($1, $2, $3, $4, $5, $6, now())
             ON CONFLICT (tmdb_id) DO UPDATE SET name = $2, overview = $3, poster = $4, backdrop = $5, parts = $6, fetched_at = now()",
        )
        .bind(c.id)
        .bind(&name)
        .bind(det.overview.as_deref().filter(|s| !s.is_empty()))
        .bind(photo_url(&self.tmdb, "w500", det.poster_path.as_deref().or(c.poster_path.as_deref())))
        .bind(photo_url(&self.tmdb, "w1280", det.backdrop_path.as_deref().or(c.backdrop_path.as_deref())))
        .bind(Value::Array(parts.clone()))
        .execute(&self.pool)
        .await?;
        if known.is_some() || parts.len() < 2 {
            return Ok(());
        }
        // First sight of this collection: link an existing Tachyon collection of the same name,
        // else create one. (Never recreated if an admin deletes it later.)
        let existing: Option<i64> = sqlx::query_scalar("SELECT id FROM collections WHERE kind = 'tmdb' AND rules->>'tmdbCollection' = $1 ORDER BY id LIMIT 1").bind(&name).fetch_optional(&self.pool).await?;
        let id = match existing {
            Some(id) => id,
            None => {
                sqlx::query_scalar(
                    "INSERT INTO collections (name, description, kind, rules, home_position)
                     VALUES ($1, $2, 'tmdb', jsonb_build_object('tmdbCollection', $1::text, 'tmdbCollectionId', $3::bigint, 'kind', 'movie', 'sort', 'year-asc'),
                             coalesce((SELECT max(home_position) + 1 FROM collections), 0))
                     RETURNING id",
                )
                .bind(&name)
                .bind(det.overview.as_deref().filter(|s| !s.is_empty()))
                .bind(c.id)
                .fetch_one(&self.pool)
                .await?
            }
        };
        sqlx::query("UPDATE tmdb_collections SET collection_id = $2 WHERE tmdb_id = $1")
            .bind(c.id)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    // ---- the worker's extra passes --------------------------------------------------------

    /// One round of every enabled pass; returns how many items were handled (0 = nothing to do).
    pub async fn run_extras(&self, batch: i64) -> Result<usize, sqlx::Error> {
        let mut n = 0;
        if self.extras.people {
            n += self.people_pass(batch).await?;
        }
        if self.extras.omdb.is_some() {
            n += self.omdb_pass(batch).await?;
        }
        if self.extras.fanart.is_some() {
            n += self.fanart_pass(batch).await?;
        }
        if self.extras.anilist.is_some() {
            n += self.anilist_pass(batch).await?;
        }
        Ok(n)
    }

    /// Run `f` through the response cache (`external_cache`): a fresh answer is reused, anything
    /// else is fetched and kept. `None` ("the source has nothing") is cached too.
    async fn cached<F, Fut, E>(
        &self,
        source: &str,
        key: &str,
        ttl_days: i64,
        f: F,
    ) -> Result<Option<Value>, E>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Option<Value>, E>>,
    {
        let hit: Option<Value> = sqlx::query_scalar("SELECT body FROM external_cache WHERE source = $1 AND key = $2 AND fetched_at > now() - make_interval(days => $3)")
            .bind(source)
            .bind(key)
            .bind(ttl_days as i32)
            .fetch_optional(&self.pool)
            .await
            .ok()
            .flatten();
        if let Some(v) = hit {
            return Ok(if v.is_null() { None } else { Some(v) });
        }
        let v = f().await?;
        let body = v.clone().unwrap_or(Value::Null);
        if let Err(e) = sqlx::query("INSERT INTO external_cache (source, key, body, fetched_at) VALUES ($1, $2, $3, now()) ON CONFLICT (source, key) DO UPDATE SET body = $3, fetched_at = now()")
            .bind(source)
            .bind(key)
            .bind(body)
            .execute(&self.pool)
            .await
        {
            tracing::debug!("external cache write: {e}");
        }
        Ok(v)
    }

    // people: biography, dates and filmography from the person's own TMDB page
    async fn people_pass(&self, batch: i64) -> Result<usize, sqlx::Error> {
        let skip = self.state.failed_ids("person");
        let rows: Vec<(i64, i64)> = sqlx::query_as("SELECT id, tmdb_id FROM people WHERE detail_at IS NULL AND id <> ALL($2) ORDER BY id DESC LIMIT $1").bind(batch).bind(&skip).fetch_all(&self.pool).await?;
        for &(id, tmdb_id) in &rows {
            match self.tmdb.person(tmdb_id).await {
                Ok(p) => {
                    sqlx::query(
                        "UPDATE people SET name = COALESCE(NULLIF($2, ''), name), biography = NULLIF($3, ''), birthday = $4, deathday = $5, place_of_birth = NULLIF($6, ''),
                                photo = COALESCE($7, photo), known_for_department = NULLIF($8, ''), known_for = $9, filmography = $10, detail_at = now()
                         WHERE id = $1",
                    )
                    .bind(id)
                    .bind(&p.name)
                    .bind(p.biography.as_deref().unwrap_or(""))
                    .bind(date_of(p.birthday.as_deref()))
                    .bind(date_of(p.deathday.as_deref()))
                    .bind(p.place_of_birth.as_deref().unwrap_or(""))
                    .bind(photo_url(&self.tmdb, "w342", p.profile_path.as_deref()))
                    .bind(p.known_for_department.as_deref().unwrap_or(""))
                    .bind(Value::Array(build_known_for(&self.tmdb, &p)))
                    .bind(Value::Array(build_filmography(&self.tmdb, &p)))
                    .execute(&self.pool)
                    .await?;
                }
                Err(e) if e.is_not_found() => {
                    sqlx::query("UPDATE people SET detail_at = now() WHERE id = $1")
                        .bind(id)
                        .execute(&self.pool)
                        .await?;
                }
                Err(e) => {
                    tracing::warn!("tmdb person {tmdb_id}: {e}");
                    self.state.fail("person", id);
                }
            }
        }
        Ok(rows.len())
    }

    // OMDb: IMDb / Rotten Tomatoes / Metacritic ratings
    async fn omdb_pass(&self, batch: i64) -> Result<usize, sqlx::Error> {
        let Some(client) = &self.extras.omdb else {
            return Ok(0);
        };
        if self.state.omdb_paused_until.load(Ordering::Relaxed) > now_secs() {
            return Ok(0);
        }
        let skip = self.state.failed_ids("omdb");
        let rows: Vec<(i64, String)> = sqlx::query_as(
            "SELECT id, imdb_id FROM titles
             WHERE kind IN ('movie', 'show') AND imdb_id IS NOT NULL AND id <> ALL($2)
               AND (NOT (metadata ? 'ratingsAt') OR (metadata->>'ratingsAt')::timestamptz < now() - interval '30 days')
             ORDER BY added_at DESC, id DESC LIMIT $1",
        )
        .bind(batch)
        .bind(&skip)
        .fetch_all(&self.pool)
        .await?;
        for (id, imdb) in &rows {
            let got = self
                .cached("omdb", imdb, OMDB_TTL_DAYS, || async {
                    match client.fetch(imdb).await {
                        Ok(v) => Ok(Some(v)),
                        Err(OmdbError::Limit) => Err(OmdbError::Limit),
                        Err(e) => Err(e),
                    }
                })
                .await;
            let ratings = match got {
                Ok(Some(v)) => omdb::parse_ratings(&serde_json::to_vec(&v).unwrap_or_default())
                    .ok()
                    .flatten()
                    .filter(|r| !r.is_empty()),
                Ok(None) => None,
                Err(OmdbError::Limit) => {
                    tracing::info!("OMDb request limit reached; pausing OMDb for a few hours");
                    self.state
                        .omdb_paused_until
                        .store(now_secs() + OMDB_PAUSE_SECS, Ordering::Relaxed);
                    break;
                }
                Err(e) => {
                    tracing::warn!("omdb {imdb}: {e}");
                    self.state.fail("omdb", *id);
                    continue;
                }
            };
            let mut set = json!({});
            if let Some(r) = ratings {
                set["ratings"] = r.to_json();
            }
            sqlx::query("UPDATE titles SET metadata = metadata || $2::jsonb || jsonb_build_object('ratingsAt', now()), updated_at = now() WHERE id = $1").bind(id).bind(set).execute(&self.pool).await?;
        }
        Ok(rows.len())
    }

    // fanart.tv: clear logo, clear art, banner
    async fn fanart_pass(&self, batch: i64) -> Result<usize, sqlx::Error> {
        let Some(client) = &self.extras.fanart else {
            return Ok(0);
        };
        let skip = self.state.failed_ids("fanart");
        let rows: Vec<(i64, String, Option<i64>, Option<i64>)> = sqlx::query_as(
            "SELECT id, kind, tmdb_id, tvdb_id FROM titles
             WHERE kind IN ('movie', 'show') AND id <> ALL($2)
               AND ((kind = 'movie' AND tmdb_id IS NOT NULL) OR (kind = 'show' AND tvdb_id IS NOT NULL))
               AND (NOT (metadata ? 'fanartAt') OR (metadata->>'fanartAt')::timestamptz < now() - interval '90 days')
             ORDER BY added_at DESC, id DESC LIMIT $1",
        )
        .bind(batch)
        .bind(&skip)
        .fetch_all(&self.pool)
        .await?;
        let lang = self.tmdb.language_code();
        for (id, kind, tmdb_id, tvdb_id) in &rows {
            let movie = kind == "movie";
            let Some(ext) = (if movie { *tmdb_id } else { *tvdb_id }) else {
                continue;
            };
            let key = format!("{}:{ext}", if movie { "movie" } else { "tv" });
            let got = self
                .cached("fanart", &key, FANART_TTL_DAYS, || async {
                    match client.fetch(movie, ext).await? {
                        Some(b) => Ok(serde_json::from_slice::<Value>(&b).ok()),
                        None => Ok(None),
                    }
                })
                .await;
            let artwork = match got {
                Ok(Some(v)) => {
                    fanart::parse_artwork(&serde_json::to_vec(&v).unwrap_or_default(), &lang)
                        .unwrap_or_default()
                }
                Ok(None) => fanart::Artwork::default(),
                Err(e @ fanart::FanartError::Http(_)) | Err(e @ fanart::FanartError::Status(_)) => {
                    tracing::warn!("fanart.tv {key}: {e}");
                    self.state.fail("fanart", *id);
                    continue;
                }
                Err(e) => {
                    tracing::warn!("fanart.tv {key}: {e}");
                    self.state.fail("fanart", *id);
                    continue;
                }
            };
            let mut set = serde_json::Map::new();
            for (name, url) in [
                ("clearlogo", &artwork.clearlogo),
                ("clearart", &artwork.clearart),
                ("banner", &artwork.banner),
            ] {
                let Some(url) = url else { continue };
                match self.art.fetch(&format!("fanart:{url}"), url, &[]).await {
                    Ok(k) => {
                        set.insert(name.into(), json!(art::url_for(&k)));
                    }
                    Err(e) => tracing::debug!("fanart image {url}: {e}"),
                }
            }
            let locked: Vec<String> =
                sqlx::query_scalar("SELECT locked_fields FROM titles WHERE id = $1")
                    .bind(id)
                    .fetch_optional(&self.pool)
                    .await?
                    .unwrap_or_default();
            crate::locks::strip_locked(&mut set, &locked);
            sqlx::query("UPDATE titles SET metadata = metadata || $2::jsonb || jsonb_build_object('fanartAt', now()), updated_at = now() WHERE id = $1").bind(id).bind(Value::Object(set)).execute(&self.pool).await?;
        }
        Ok(rows.len())
    }

    // AniList: romaji/English titles and absolute numbering of anime shows
    async fn anilist_pass(&self, batch: i64) -> Result<usize, sqlx::Error> {
        let Some(client) = &self.extras.anilist else {
            return Ok(0);
        };
        let skip = self.state.failed_ids("anilist");
        let rows: Vec<(i64, String, Option<i32>)> = sqlx::query_as(
            "SELECT id, name, year FROM titles
             WHERE kind = 'show' AND id <> ALL($2) AND NOT (metadata ? 'anilistAt')
               AND ((metadata->'genres' ? 'Animation' AND metadata->>'originalLanguage' = 'ja') OR metadata->'keywords' ? 'anime')
             ORDER BY added_at DESC, id DESC LIMIT $1",
        )
        .bind(batch)
        .bind(&skip)
        .fetch_all(&self.pool)
        .await?;
        for (id, name, year) in &rows {
            let key = format!(
                "{}:{}",
                tachyon_release_parser::normalize_title(name),
                year.unwrap_or(0)
            );
            let got = self
                .cached("anilist", &key, ANILIST_TTL_DAYS, || async {
                    Ok::<_, anilist::AniListError>(
                        client
                            .lookup(name, *year)
                            .await?
                            .map(|a| serde_json::to_value(a).unwrap_or(Value::Null)),
                    )
                })
                .await;
            let anime: Option<anilist::Anime> = match got {
                Ok(v) => v.and_then(|v| serde_json::from_value(v).ok()),
                Err(e) => {
                    tracing::warn!("anilist {name}: {e}");
                    self.state.fail("anilist", *id);
                    continue;
                }
            };
            let mut set = json!({});
            if let Some(a) = &anime {
                let mut offset = 0;
                let seasons: Vec<Value> = a
                    .seasons
                    .iter()
                    .map(|s| {
                        let v = json!({"id": s.id, "episodes": s.episodes, "offset": offset});
                        offset += s.episodes.unwrap_or(0);
                        v
                    })
                    .collect();
                set["anime"] = json!({"anilistId": a.id, "titles": a.titles, "seasons": seasons});
                self.apply_absolute(*id, a).await?;
            }
            sqlx::query("UPDATE titles SET metadata = metadata || $2::jsonb || jsonb_build_object('anilistAt', now()), updated_at = now() WHERE id = $1").bind(id).bind(set).execute(&self.pool).await?;
        }
        Ok(rows.len())
    }

    /// Give a show's episodes their absolute numbers from the AniList chain (only where unset,
    /// and only when the chain covers every season the library has).
    async fn apply_absolute(&self, show: i64, a: &anilist::Anime) -> Result<(), sqlx::Error> {
        let eps: Vec<(i64, i32, i32)> = sqlx::query_as(
            "SELECT e.id, s.season_number, e.episode_number FROM titles s JOIN titles e ON e.parent_id = s.id AND e.kind = 'episode'
             WHERE s.parent_id = $1 AND s.kind = 'season' AND e.absolute_number IS NULL AND s.season_number >= 1 AND e.episode_number IS NOT NULL",
        )
        .bind(show)
        .fetch_all(&self.pool)
        .await?;
        let max_season = eps.iter().map(|e| e.1).max().unwrap_or(0);
        if max_season as usize > a.seasons.len() {
            return Ok(());
        }
        let (mut ids, mut nums): (Vec<i64>, Vec<i32>) = (Vec::new(), Vec::new());
        for (id, season, ep) in eps {
            if let Some(n) = anilist::absolute_number(&a.seasons, season, ep) {
                ids.push(id);
                nums.push(n);
            }
        }
        if !ids.is_empty() {
            sqlx::query("UPDATE titles t SET absolute_number = x.n FROM unnest($1::bigint[], $2::int[]) AS x(id, n) WHERE t.id = x.id AND t.absolute_number IS NULL").bind(&ids).bind(&nums).execute(&self.pool).await?;
        }
        Ok(())
    }
}
