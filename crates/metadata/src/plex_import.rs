//! Plex → Tachyon migration: metadata, external ids, artwork and watch state.
//!
//! Items are matched to Tachyon titles by file path (through the configured [`PathRule`]s),
//! falling back to TMDB id and then normalised name + year. Each page of Plex results is applied
//! with a handful of set-based statements, so a 420k-file library is thousands of statements, not
//! hundreds of thousands. Re-running is idempotent: rows that already carry the data are not
//! rewritten, downloaded images are remembered by source URL, and newer Tachyon watch state is
//! never overwritten.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use futures::stream::{self, StreamExt};
use serde::Serialize;
use serde_json::{json, Map, Value};
use sqlx::PgPool;
use tachyon_release_parser::normalize_title;

use crate::art::{self, ArtStore};
use crate::config::{map_path, PathRule};
use crate::plex::{self, Item, PlexClient, PAGE_SIZE};

const ART_CONCURRENCY: usize = 8;

#[derive(Debug, Clone, Default)]
pub struct ImportOptions {
    /// Profile (by name) that receives watch state; default: the first profile.
    pub profile: Option<String>,
    /// Match and count, but write nothing and download nothing.
    pub dry_run: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportStats {
    pub items: u64,
    pub matched_by_path: u64,
    pub matched_by_id: u64,
    pub matched_by_name: u64,
    pub unmatched: u64,
    pub updated: u64,
    pub tmdb_conflicts: u64,
    pub art_stored: u64,
    pub art_failed: u64,
    pub watch_states: u64,
}

impl ImportStats {
    pub fn matched(&self) -> u64 {
        self.matched_by_path + self.matched_by_id + self.matched_by_name
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error(transparent)]
    Plex(#[from] plex::PlexError),
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
    #[error("{0}")]
    Other(String),
}

/// How an item was matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum How {
    Path,
    Id,
    Name,
}

#[derive(Debug, Clone)]
struct Target {
    id: i64,
    how: How,
    season_id: Option<i64>,
    show_id: Option<i64>,
}

/// Which art slot each Plex image fills.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Poster,
    Backdrop,
    Thumb,
}

impl Role {
    fn key(self) -> &'static str {
        match self {
            Role::Poster => "poster",
            Role::Backdrop => "backdrop",
            Role::Thumb => "thumb",
        }
    }
}

/// Metadata keys a Plex item contributes (artwork added separately).
pub fn item_patch(item: &Item) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("plexKey".into(), json!(item.rating_key));
    m.insert("plexUpdatedAt".into(), json!(item.updated_at.unwrap_or(0)));
    let genres = item.genre_names();
    if !genres.is_empty() {
        m.insert("genres".into(), json!(genres));
    }
    let put = |m: &mut Map<String, Value>, k: &str, v: &Option<String>| {
        if let Some(s) = v.as_deref().filter(|s| !s.is_empty()) {
            m.insert(k.into(), json!(s));
        }
    };
    put(&mut m, "contentRating", &item.content_rating);
    put(&mut m, "studio", &item.studio);
    put(&mut m, "network", &item.network);
    put(&mut m, "status", &item.status);
    if let Some(r) = item.rating.or(item.audience_rating) {
        m.insert("rating".into(), json!(r));
    }
    if let Some(d) = item.duration.filter(|&d| d > 0) {
        m.insert("runtimeMs".into(), json!(d));
    }
    m
}

/// A watch-state row derived from a Plex item, or `None` when it was never watched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watch {
    pub position_ms: i64,
    pub played: bool,
    pub play_count: i32,
    pub last_played: Option<DateTime<Utc>>,
}

pub fn watch_of(item: &Item) -> Option<Watch> {
    let count = item.view_count.unwrap_or(0).max(0);
    let offset = item.view_offset.unwrap_or(0).max(0);
    if count == 0 && offset == 0 {
        return None;
    }
    Some(Watch {
        // A resume point means it is in progress, even if it was finished once before.
        position_ms: if offset > 0 { offset } else { 0 },
        played: offset == 0,
        play_count: count,
        last_played: item
            .last_viewed_at
            .and_then(|s| DateTime::from_timestamp(s, 0)),
    })
}

/// The `(source id, path)` candidates for an item's files (with and without a leading slash).
fn candidates(
    item: &Item,
    rules: &[PathRule],
    sources: &HashMap<String, i64>,
) -> Vec<(i64, String)> {
    let mut out: Vec<(i64, String)> = Vec::new();
    for file in item.files() {
        let Some((source, path)) = map_path(rules, file) else {
            continue;
        };
        let Some(&sid) = sources.get(&source) else {
            continue;
        };
        let bare = path.trim_start_matches('/').to_owned();
        for p in [path.clone(), bare.clone(), format!("/{bare}")] {
            if !out.iter().any(|(s, q)| *s == sid && *q == p) {
                out.push((sid, p));
            }
        }
    }
    out
}

#[derive(Serialize, Default)]
struct Row {
    id: i64,
    name: Option<String>,
    overview: Option<String>,
    air_date: Option<String>,
    tmdb_id: Option<i64>,
    tvdb_id: Option<i64>,
    imdb_id: Option<String>,
    patch: Value,
}

pub struct PlexImporter {
    pool: PgPool,
    plex: PlexClient,
    art: ArtStore,
    rules: Vec<PathRule>,
    opts: ImportOptions,
}

impl PlexImporter {
    pub fn new(
        pool: PgPool,
        plex: PlexClient,
        art: ArtStore,
        rules: Vec<PathRule>,
        opts: ImportOptions,
    ) -> Self {
        Self {
            pool,
            plex,
            art,
            rules,
            opts,
        }
    }

    pub async fn run(&self) -> Result<ImportStats, ImportError> {
        let profile = self.resolve_profile().await?;
        let sources: HashMap<String, i64> =
            sqlx::query_as::<_, (String, i64)>("SELECT name, id FROM sources")
                .fetch_all(&self.pool)
                .await?
                .into_iter()
                .collect();
        let mut stats = ImportStats::default();
        for section in self.plex.sections().await? {
            match section.kind.as_str() {
                "movie" => {
                    tracing::info!(
                        "plex: importing movie section {} ({})",
                        section.title,
                        section.key
                    );
                    self.movies(&section.key, profile, &sources, &mut stats)
                        .await?;
                }
                "show" => {
                    tracing::info!(
                        "plex: importing show section {} ({})",
                        section.title,
                        section.key
                    );
                    self.shows(&section.key, profile, &sources, &mut stats)
                        .await?;
                }
                other => tracing::info!("plex: skipping {other} section {}", section.title),
            }
        }
        Ok(stats)
    }

    async fn resolve_profile(&self) -> Result<Option<i64>, ImportError> {
        let id: Option<i64> = match &self.opts.profile {
            Some(name) => {
                sqlx::query_scalar("SELECT id FROM profiles WHERE name = $1 ORDER BY id LIMIT 1")
                    .bind(name)
                    .fetch_optional(&self.pool)
                    .await?
            }
            None => {
                sqlx::query_scalar("SELECT id FROM profiles ORDER BY id LIMIT 1")
                    .fetch_optional(&self.pool)
                    .await?
            }
        };
        match (id, &self.opts.profile) {
            (Some(id), _) => Ok(Some(id)),
            (None, Some(name)) => Err(ImportError::Other(format!("no profile named {name}"))),
            (None, None) => {
                tracing::warn!("no profile exists yet: watch state will not be imported");
                Ok(None)
            }
        }
    }

    /// Every page of a section's items of one Plex type.
    async fn pages<F, Fut>(&self, section: &str, kind: u8, mut each: F) -> Result<(), ImportError>
    where
        F: FnMut(Vec<Item>) -> Fut,
        Fut: std::future::Future<Output = Result<(), ImportError>>,
    {
        let mut start = 0;
        loop {
            let page = self.plex.page(section, kind, start, PAGE_SIZE).await?;
            let n = page.items.len();
            if n == 0 {
                break;
            }
            each(page.items).await?;
            start += n;
            if start >= page.total {
                break;
            }
        }
        Ok(())
    }

    async fn movies(
        &self,
        section: &str,
        profile: Option<i64>,
        sources: &HashMap<String, i64>,
        stats: &mut ImportStats,
    ) -> Result<(), ImportError> {
        let stats_cell = std::sync::Mutex::new(std::mem::take(stats));
        let res = self
            .pages(section, plex::TYPE_MOVIE, |items| {
                let stats_cell = &stats_cell;
                async move {
                    let mut local = ImportStats::default();
                    self.apply_page(
                        &items,
                        "movie",
                        Role::Poster,
                        profile,
                        sources,
                        &mut local,
                        None,
                    )
                    .await?;
                    add(&mut stats_cell.lock().unwrap(), &local);
                    Ok(())
                }
            })
            .await;
        *stats = stats_cell.into_inner().unwrap();
        res
    }

    async fn shows(
        &self,
        section: &str,
        profile: Option<i64>,
        sources: &HashMap<String, i64>,
        stats: &mut ImportStats,
    ) -> Result<(), ImportError> {
        let maps = std::sync::Mutex::new(ShowMaps::default());
        let stats_cell = std::sync::Mutex::new(std::mem::take(stats));
        // 1. episodes: matched by path, they also tell us which Tachyon show/season each Plex
        //    show/season is.
        let r1 = self
            .pages(section, plex::TYPE_EPISODE, |items| {
                let (stats_cell, maps) = (&stats_cell, &maps);
                async move {
                    let mut local = ImportStats::default();
                    let mut m = ShowMaps::default();
                    self.apply_page(
                        &items,
                        "episode",
                        Role::Thumb,
                        profile,
                        sources,
                        &mut local,
                        Some(&mut m),
                    )
                    .await?;
                    add(&mut stats_cell.lock().unwrap(), &local);
                    maps.lock().unwrap().merge(m);
                    Ok(())
                }
            })
            .await;
        let r = match r1 {
            Ok(()) => {
                // 2. shows, 3. seasons
                let show_ids = maps.lock().unwrap().show_ids();
                let shows = std::sync::Mutex::new(show_ids);
                let r2 = self
                    .pages(section, plex::TYPE_SHOW, |items| {
                        let (stats_cell, shows) = (&stats_cell, &shows);
                        async move {
                            let known = shows.lock().unwrap().clone();
                            let mut local = ImportStats::default();
                            let found = self.apply_show_page(&items, &known, &mut local).await?;
                            shows.lock().unwrap().extend(found);
                            add(&mut stats_cell.lock().unwrap(), &local);
                            Ok(())
                        }
                    })
                    .await;
                match r2 {
                    Ok(()) => {
                        let shows = shows.into_inner().unwrap();
                        let seasons = maps.lock().unwrap().season_ids();
                        self.pages(section, plex::TYPE_SEASON, |items| {
                            let (stats_cell, shows, seasons) = (&stats_cell, &shows, &seasons);
                            async move {
                                let mut local = ImportStats::default();
                                self.apply_season_page(&items, shows, seasons, &mut local)
                                    .await?;
                                add(&mut stats_cell.lock().unwrap(), &local);
                                Ok(())
                            }
                        })
                        .await
                    }
                    e => e,
                }
            }
            e => e,
        };
        *stats = stats_cell.into_inner().unwrap();
        r
    }

    // ---- movies and episodes (matched by file) --------------------------------------------

    #[allow(clippy::too_many_arguments)]
    async fn apply_page(
        &self,
        items: &[Item],
        kind: &str,
        art_role: Role,
        profile: Option<i64>,
        sources: &HashMap<String, i64>,
        stats: &mut ImportStats,
        mut maps: Option<&mut ShowMaps>,
    ) -> Result<(), ImportError> {
        stats.items += items.len() as u64;
        let targets = self.match_items(items, kind, sources, stats).await?;
        // One Tachyon title gets one Plex item per page (a second version of a movie is a dupe).
        let mut seen = HashSet::new();
        let matched: Vec<(&Item, &Target)> = items
            .iter()
            .zip(targets.iter())
            .filter_map(|(i, t)| t.as_ref().map(|t| (i, t)))
            .filter(|(_, t)| seen.insert(t.id))
            .collect();
        if let Some(m) = maps.as_mut() {
            for (i, t) in &matched {
                if let Some(k) = &i.grandparent_rating_key {
                    m.vote_show(k, t.show_id);
                }
                if let (Some(season), Some(k)) = (t.season_id, &i.parent_rating_key) {
                    m.vote_season(k, season);
                }
            }
        }
        if self.opts.dry_run || matched.is_empty() {
            return Ok(());
        }

        // Artwork (bounded concurrency) and palette.
        let ids: Vec<i64> = matched.iter().map(|(_, t)| t.id).collect();
        let existing = self.existing_art(&ids).await?;
        let jobs: Vec<(usize, Role, String)> = matched
            .iter()
            .enumerate()
            .flat_map(|(n, (i, _))| {
                let mut v = Vec::new();
                if let Some(p) = i.thumb.as_deref().filter(|p| !p.is_empty()) {
                    v.push((n, art_role, p.to_owned()));
                }
                if kind == "movie" {
                    if let Some(p) = i.art.as_deref().filter(|p| !p.is_empty()) {
                        v.push((n, Role::Backdrop, p.to_owned()));
                    }
                }
                v
            })
            .collect();
        let arts = self.download(jobs, stats).await;

        let mut rows = Vec::new();
        let mut tmdb_wanted: Vec<(usize, i64)> = Vec::new();
        for (n, (item, t)) in matched.iter().enumerate() {
            let ids = item.external_ids();
            let mut patch = item_patch(item);
            let mut have_poster_key = None;
            for (role, key) in arts
                .iter()
                .filter(|(m, _, _)| *m == n)
                .map(|(_, r, k)| (*r, k))
            {
                patch.insert(role.key().into(), json!(art::url_for(key)));
                if role == Role::Poster {
                    have_poster_key = Some(key.clone());
                }
            }
            if let Some(key) = have_poster_key {
                // Colours from the poster, only when the poster changed or there are none yet.
                let unchanged = existing.get(&t.id).is_some_and(|(p, bg)| {
                    p.as_deref() == Some(art::url_for(&key).as_str()) && *bg
                });
                if !unchanged {
                    if let Ok((bg, ink)) = self.art.palette(&key).await {
                        patch.insert("bg".into(), json!(bg));
                        patch.insert("ink".into(), json!(ink));
                    }
                }
            }
            if kind == "movie" {
                if let Some(tm) = ids.tmdb {
                    tmdb_wanted.push((rows.len(), tm));
                }
            }
            rows.push(Row {
                id: t.id,
                name: (kind == "episode" && !item.title.is_empty()).then(|| item.title.clone()),
                overview: Some(item.summary.clone()).filter(|s| !s.is_empty()),
                air_date: item.aired().map(|d| d.to_string()),
                tmdb_id: ids.tmdb.filter(|_| kind == "movie"),
                tvdb_id: ids.tvdb.filter(|_| kind == "movie"),
                imdb_id: ids.imdb.clone().filter(|_| kind == "movie"),
                patch: Value::Object(patch),
            });
        }
        if kind == "movie" {
            self.resolve_tmdb_conflicts("movie", &mut rows, &tmdb_wanted, stats)
                .await?;
        }
        stats.updated += self.write_rows(&rows).await?;

        // Watch state.
        if let Some(profile) = profile {
            let mut w: Vec<(i64, Watch)> = matched
                .iter()
                .filter_map(|(i, t)| watch_of(i).map(|w| (t.id, w)))
                .collect();
            w.sort_by_key(|(id, _)| *id);
            w.dedup_by_key(|(id, _)| *id);
            stats.watch_states += self.write_watch(profile, &w).await?;
        }
        Ok(())
    }

    /// Match each item to a Tachyon title: by file path, then tmdb id, then name + year.
    async fn match_items(
        &self,
        items: &[Item],
        kind: &str,
        sources: &HashMap<String, i64>,
        stats: &mut ImportStats,
    ) -> Result<Vec<Option<Target>>, ImportError> {
        let mut idx = Vec::new();
        let mut sids = Vec::new();
        let mut paths = Vec::new();
        for (n, item) in items.iter().enumerate() {
            for (s, p) in candidates(item, &self.rules, sources) {
                idx.push(n as i32);
                sids.push(s);
                paths.push(p);
            }
        }
        let mut targets: Vec<Option<Target>> = vec![None; items.len()];
        if !idx.is_empty() {
            let rows: Vec<(i32, i64, Option<i64>, Option<i64>)> = sqlx::query_as(
                "SELECT u.i, e.id, e.parent_id, s.parent_id
                 FROM unnest($1::int4[], $2::int8[], $3::text[]) AS u(i, s, p)
                 JOIN files f ON f.source_id = u.s AND f.path = u.p
                 JOIN titles e ON e.id = f.title_id
                 LEFT JOIN titles s ON s.id = e.parent_id
                 WHERE e.kind = $4",
            )
            .bind(&idx)
            .bind(&sids)
            .bind(&paths)
            .bind(kind)
            .fetch_all(&self.pool)
            .await?;
            for (i, id, season, show) in rows {
                let slot = &mut targets[i as usize];
                if slot.is_none() {
                    *slot = Some(Target {
                        id,
                        how: How::Path,
                        season_id: season,
                        show_id: show,
                    });
                }
            }
        }
        if kind == "movie" {
            for (n, item) in items.iter().enumerate() {
                if targets[n].is_some() {
                    continue;
                }
                targets[n] = self.match_movie_by_id_or_name(item).await?;
            }
        }
        for t in targets.iter().flatten() {
            match t.how {
                How::Path => stats.matched_by_path += 1,
                How::Id => stats.matched_by_id += 1,
                How::Name => stats.matched_by_name += 1,
            }
        }
        stats.unmatched += targets.iter().filter(|t| t.is_none()).count() as u64;
        Ok(targets)
    }

    async fn match_movie_by_id_or_name(&self, item: &Item) -> Result<Option<Target>, ImportError> {
        let t = |id: i64, how| Target {
            id,
            how,
            season_id: None,
            show_id: None,
        };
        if let Some(tmdb) = item.external_ids().tmdb {
            let id: Option<i64> =
                sqlx::query_scalar("SELECT id FROM titles WHERE kind = 'movie' AND tmdb_id = $1")
                    .bind(tmdb)
                    .fetch_optional(&self.pool)
                    .await?;
            if let Some(id) = id {
                return Ok(Some(t(id, How::Id)));
            }
        }
        Ok(self
            .match_by_name("movie", &item.title, item.year)
            .await?
            .map(|id| t(id, How::Name)))
    }

    async fn match_by_name(
        &self,
        kind: &str,
        name: &str,
        year: Option<i32>,
    ) -> Result<Option<i64>, ImportError> {
        let key = normalize_title(name);
        if key.is_empty() {
            return Ok(None);
        }
        Ok(sqlx::query_scalar(
            "SELECT id FROM titles
             WHERE kind = $1 AND (match_key = $2 OR lower(name) = lower($3))
               AND ($4::int IS NULL OR year IS NULL OR year = $4)
             ORDER BY (year = $4) DESC NULLS LAST, id LIMIT 1",
        )
        .bind(kind)
        .bind(&key)
        .bind(name)
        .bind(year)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// `(poster url, has bg)` per title, to skip palette work on re-runs.
    async fn existing_art(
        &self,
        ids: &[i64],
    ) -> Result<HashMap<i64, (Option<String>, bool)>, ImportError> {
        let rows: Vec<(i64, Option<String>, bool)> = sqlx::query_as(
            "SELECT id, metadata->>'poster', metadata ? 'bg' FROM titles WHERE id = ANY($1)",
        )
        .bind(ids)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|(i, p, b)| (i, (p, b))).collect())
    }

    /// Download Plex images, at most [`ART_CONCURRENCY`] at a time. Failures are counted, not fatal.
    async fn download(
        &self,
        jobs: Vec<(usize, Role, String)>,
        stats: &mut ImportStats,
    ) -> Vec<(usize, Role, String)> {
        let results: Vec<_> = stream::iter(jobs)
            .map(|(n, role, path)| async move {
                let r = self
                    .art
                    .fetch(
                        &self.plex.image_cache_id(&path),
                        &self.plex.image_url(&path),
                        &[],
                    )
                    .await;
                (n, role, path, r)
            })
            .buffer_unordered(ART_CONCURRENCY)
            .collect()
            .await;
        let mut out = Vec::new();
        for (n, role, path, r) in results {
            match r {
                Ok(key) => {
                    stats.art_stored += 1;
                    out.push((n, role, key));
                }
                Err(e) => {
                    stats.art_failed += 1;
                    tracing::debug!("plex art {path}: {e}");
                }
            }
        }
        out
    }

    /// If another Tachyon title already owns a tmdb id, leave the id off this one and log it.
    async fn resolve_tmdb_conflicts(
        &self,
        kind: &str,
        rows: &mut [Row],
        wanted: &[(usize, i64)],
        stats: &mut ImportStats,
    ) -> Result<(), ImportError> {
        if wanted.is_empty() {
            return Ok(());
        }
        let ids: Vec<i64> = wanted.iter().map(|w| w.1).collect();
        let owners: HashMap<i64, i64> = sqlx::query_as::<_, (i64, i64)>(
            "SELECT tmdb_id, id FROM titles WHERE kind = $1 AND tmdb_id = ANY($2)",
        )
        .bind(kind)
        .bind(&ids)
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .collect();
        let mut claimed: HashMap<i64, i64> = HashMap::new();
        for &(r, tmdb) in wanted {
            let me = rows[r].id;
            let clash = match owners.get(&tmdb) {
                Some(&o) if o != me => Some(o),
                _ => claimed.get(&tmdb).copied().filter(|&o| o != me),
            };
            if let Some(other) = clash {
                tracing::warn!("tmdb {tmdb} already belongs to {kind} {other}; not setting it on {kind} {me} (candidate to merge)");
                rows[r].tmdb_id = None;
                stats.tmdb_conflicts += 1;
            } else {
                claimed.insert(tmdb, me);
            }
        }
        Ok(())
    }

    /// One statement per page. Rows that already carry the data are not touched.
    async fn write_rows(&self, rows: &[Row]) -> Result<u64, ImportError> {
        if rows.is_empty() {
            return Ok(0);
        }
        match self.write_rows_batch(rows).await {
            Ok(n) => Ok(n),
            Err(sqlx::Error::Database(e)) if e.code().as_deref() == Some("23505") => {
                // A unique id collided with a concurrent writer: go row by row without the ids.
                let mut n = 0;
                for r in rows {
                    let mut r = Row {
                        id: r.id,
                        name: r.name.clone(),
                        overview: r.overview.clone(),
                        air_date: r.air_date.clone(),
                        patch: r.patch.clone(),
                        ..Default::default()
                    };
                    r.tmdb_id = None;
                    n += self.write_rows_batch(std::slice::from_ref(&r)).await?;
                }
                Ok(n)
            }
            Err(e) => Err(e.into()),
        }
    }

    async fn write_rows_batch(&self, rows: &[Row]) -> Result<u64, sqlx::Error> {
        let res = sqlx::query(UPDATE_ROWS)
            .bind(serde_json::to_value(rows).expect("rows serialise"))
            .execute(&self.pool)
            .await?;
        Ok(res.rows_affected())
    }

    async fn write_watch(&self, profile: i64, w: &[(i64, Watch)]) -> Result<u64, ImportError> {
        if w.is_empty() {
            return Ok(0);
        }
        let ids: Vec<i64> = w.iter().map(|x| x.0).collect();
        let pos: Vec<i64> = w.iter().map(|x| x.1.position_ms).collect();
        let played: Vec<bool> = w.iter().map(|x| x.1.played).collect();
        let count: Vec<i32> = w.iter().map(|x| x.1.play_count).collect();
        let last: Vec<Option<DateTime<Utc>>> = w.iter().map(|x| x.1.last_played).collect();
        let res = sqlx::query(
            "INSERT INTO watch_state (profile_id, title_id, position_ms, played, play_count, last_played)
             SELECT $1, u.t, u.p, u.pl, u.c, u.lp
             FROM unnest($2::int8[], $3::int8[], $4::bool[], $5::int4[], $6::timestamptz[]) AS u(t, p, pl, c, lp)
             ON CONFLICT (profile_id, title_id) DO UPDATE SET
                 position_ms = EXCLUDED.position_ms, played = EXCLUDED.played,
                 play_count = GREATEST(watch_state.play_count, EXCLUDED.play_count),
                 last_played = EXCLUDED.last_played, updated_at = now()
             WHERE watch_state.last_played IS NULL OR EXCLUDED.last_played > watch_state.last_played",
        )
        .bind(profile)
        .bind(&ids)
        .bind(&pos)
        .bind(&played)
        .bind(&count)
        .bind(&last)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected())
    }

    // ---- shows -----------------------------------------------------------------------------

    /// Returns plex show key → tachyon show id for the shows matched on this page.
    async fn apply_show_page(
        &self,
        items: &[Item],
        known: &HashMap<String, i64>,
        stats: &mut ImportStats,
    ) -> Result<HashMap<String, i64>, ImportError> {
        stats.items += items.len() as u64;
        let mut found = HashMap::new();
        let mut targets: Vec<Option<i64>> = Vec::new();
        for item in items {
            let mut how = How::Path;
            let mut id = known.get(&item.rating_key).copied();
            if id.is_none() {
                how = How::Id;
                if let Some(tmdb) = item.external_ids().tmdb {
                    id = sqlx::query_scalar(
                        "SELECT id FROM titles WHERE kind = 'show' AND tmdb_id = $1",
                    )
                    .bind(tmdb)
                    .fetch_optional(&self.pool)
                    .await?;
                }
            }
            if id.is_none() {
                how = How::Name;
                id = self.match_by_name("show", &item.title, item.year).await?;
            }
            match (id, how) {
                (Some(_), How::Path) => stats.matched_by_path += 1,
                (Some(_), How::Id) => stats.matched_by_id += 1,
                (Some(_), How::Name) => stats.matched_by_name += 1,
                (None, _) => stats.unmatched += 1,
            }
            if let Some(id) = id {
                found.insert(item.rating_key.clone(), id);
            }
            targets.push(id);
        }
        let mut seen = HashSet::new();
        let matched: Vec<(&Item, i64)> = items
            .iter()
            .zip(targets)
            .filter_map(|(i, t)| t.map(|t| (i, t)))
            .filter(|(_, t)| seen.insert(*t))
            .collect();
        if self.opts.dry_run || matched.is_empty() {
            return Ok(found);
        }
        let ids: Vec<i64> = matched.iter().map(|m| m.1).collect();
        let existing = self.existing_art(&ids).await?;
        let mut jobs = Vec::new();
        for (n, (i, _)) in matched.iter().enumerate() {
            if let Some(p) = i.thumb.as_deref().filter(|p| !p.is_empty()) {
                jobs.push((n, Role::Poster, p.to_owned()));
            }
            if let Some(p) = i.art.as_deref().filter(|p| !p.is_empty()) {
                jobs.push((n, Role::Backdrop, p.to_owned()));
            }
        }
        let arts = self.download(jobs, stats).await;
        let mut rows = Vec::new();
        let mut wanted = Vec::new();
        for (n, (item, id)) in matched.iter().enumerate() {
            let ext = item.external_ids();
            let mut patch = item_patch(item);
            let mut poster = None;
            for (_, role, key) in arts.iter().filter(|(m, _, _)| *m == n) {
                patch.insert(role.key().into(), json!(art::url_for(key)));
                if *role == Role::Poster {
                    poster = Some(key.clone());
                }
            }
            if let Some(key) = poster {
                let unchanged = existing.get(id).is_some_and(|(p, bg)| {
                    p.as_deref() == Some(art::url_for(&key).as_str()) && *bg
                });
                if !unchanged {
                    if let Ok((bg, ink)) = self.art.palette(&key).await {
                        patch.insert("bg".into(), json!(bg));
                        patch.insert("ink".into(), json!(ink));
                    }
                }
            }
            if let Some(tm) = ext.tmdb {
                wanted.push((rows.len(), tm));
            }
            rows.push(Row {
                id: *id,
                name: None,
                overview: Some(item.summary.clone()).filter(|s| !s.is_empty()),
                air_date: item.aired().map(|d| d.to_string()),
                tmdb_id: ext.tmdb,
                tvdb_id: ext.tvdb,
                imdb_id: ext.imdb,
                patch: Value::Object(patch),
            });
        }
        self.resolve_tmdb_conflicts("show", &mut rows, &wanted, stats)
            .await?;
        stats.updated += self.write_rows(&rows).await?;
        Ok(found)
    }

    async fn apply_season_page(
        &self,
        items: &[Item],
        shows: &HashMap<String, i64>,
        seasons: &HashMap<String, i64>,
        stats: &mut ImportStats,
    ) -> Result<(), ImportError> {
        stats.items += items.len() as u64;
        let mut targets: Vec<(&Item, i64)> = Vec::new();
        for item in items {
            let mut id = seasons.get(&item.rating_key).copied();
            if id.is_none() {
                if let (Some(show), Some(n)) = (
                    item.parent_rating_key.as_ref().and_then(|k| shows.get(k)),
                    item.index,
                ) {
                    id = sqlx::query_scalar("SELECT id FROM titles WHERE kind = 'season' AND parent_id = $1 AND season_number = $2")
                        .bind(show)
                        .bind(n)
                        .fetch_optional(&self.pool)
                        .await?;
                }
            }
            match id {
                Some(id) => {
                    stats.matched_by_path += 1;
                    targets.push((item, id));
                }
                None => stats.unmatched += 1,
            }
        }
        if self.opts.dry_run || targets.is_empty() {
            return Ok(());
        }
        let jobs: Vec<(usize, Role, String)> = targets
            .iter()
            .enumerate()
            .filter_map(|(n, (i, _))| {
                i.thumb
                    .clone()
                    .filter(|p| !p.is_empty())
                    .map(|p| (n, Role::Poster, p))
            })
            .collect();
        let arts = self.download(jobs, stats).await;
        let rows: Vec<Row> = targets
            .iter()
            .enumerate()
            .map(|(n, (item, id))| {
                let mut patch = item_patch(item);
                for (_, role, key) in arts.iter().filter(|(m, _, _)| *m == n) {
                    patch.insert(role.key().into(), json!(art::url_for(key)));
                }
                Row {
                    id: *id,
                    // Plex says "Season 1" for unnamed seasons; only a real name is worth keeping.
                    name: Some(item.title.clone()).filter(|t| !t.is_empty()),
                    overview: Some(item.summary.clone()).filter(|s| !s.is_empty()),
                    air_date: item.aired().map(|d| d.to_string()),
                    patch: Value::Object(patch),
                    ..Default::default()
                }
            })
            .collect();
        stats.updated += self.write_rows(&rows).await?;
        Ok(())
    }
}

const UPDATE_ROWS: &str = "
UPDATE titles t SET
    -- Plex names a bare Blu-ray stream after its file (00000): keep a real name over one with no letters.
    name = CASE WHEN r.name IS NULL OR (r.name !~ '[[:alpha:]]' AND t.name ~ '[[:alpha:]]') THEN t.name ELSE r.name END,
    overview = COALESCE(NULLIF(r.overview, ''), t.overview),
    air_date = COALESCE(r.air_date, t.air_date),
    tmdb_id = COALESCE(t.tmdb_id, r.tmdb_id),
    tvdb_id = COALESCE(t.tvdb_id, r.tvdb_id),
    imdb_id = COALESCE(t.imdb_id, r.imdb_id),
    metadata = t.metadata || r.patch,
    updated_at = now()
FROM jsonb_to_recordset($1::jsonb) AS r(id bigint, name text, overview text, air_date date, tmdb_id bigint, tvdb_id bigint, imdb_id text, patch jsonb)
WHERE t.id = r.id
  AND (NOT (t.metadata @> r.patch)
       OR (t.tmdb_id IS NULL AND r.tmdb_id IS NOT NULL)
       OR (t.tvdb_id IS NULL AND r.tvdb_id IS NOT NULL)
       OR (t.imdb_id IS NULL AND r.imdb_id IS NOT NULL)
       OR (r.overview IS NOT NULL AND r.overview <> '' AND t.overview IS DISTINCT FROM r.overview)
       OR (r.name IS NOT NULL AND t.name <> r.name)
       OR (r.air_date IS NOT NULL AND t.air_date IS DISTINCT FROM r.air_date))";

/// Votes for which Tachyon show/season a Plex show/season is, from its matched episodes.
#[derive(Default)]
struct ShowMaps {
    shows: HashMap<String, HashMap<i64, u32>>,
    seasons: HashMap<String, HashMap<i64, u32>>,
}

impl ShowMaps {
    fn vote_show(&mut self, plex_key: &str, tachyon: Option<i64>) {
        if let Some(id) = tachyon {
            *self
                .shows
                .entry(plex_key.to_owned())
                .or_default()
                .entry(id)
                .or_default() += 1;
        }
    }

    fn vote_season(&mut self, plex_key: &str, tachyon: i64) {
        *self
            .seasons
            .entry(plex_key.to_owned())
            .or_default()
            .entry(tachyon)
            .or_default() += 1;
    }

    fn merge(&mut self, other: ShowMaps) {
        for (k, v) in other.shows {
            for (id, n) in v {
                *self
                    .shows
                    .entry(k.clone())
                    .or_default()
                    .entry(id)
                    .or_default() += n;
            }
        }
        for (k, v) in other.seasons {
            for (id, n) in v {
                *self
                    .seasons
                    .entry(k.clone())
                    .or_default()
                    .entry(id)
                    .or_default() += n;
            }
        }
    }

    fn winner(m: &HashMap<String, HashMap<i64, u32>>) -> HashMap<String, i64> {
        m.iter()
            .filter_map(|(k, v)| {
                v.iter()
                    .max_by_key(|(id, n)| (**n, std::cmp::Reverse(**id)))
                    .map(|(id, _)| (k.clone(), *id))
            })
            .collect()
    }

    fn show_ids(&self) -> HashMap<String, i64> {
        Self::winner(&self.shows)
    }

    fn season_ids(&self) -> HashMap<String, i64> {
        Self::winner(&self.seasons)
    }
}

fn add(total: &mut ImportStats, s: &ImportStats) {
    total.items += s.items;
    total.matched_by_path += s.matched_by_path;
    total.matched_by_id += s.matched_by_id;
    total.matched_by_name += s.matched_by_name;
    total.unmatched += s.unmatched;
    total.updated += s.updated;
    total.tmdb_conflicts += s.tmdb_conflicts;
    total.art_stored += s.art_stored;
    total.art_failed += s.art_failed;
    total.watch_states += s.watch_states;
}

#[cfg(test)]
mod tests {
    use super::*;

    const MOVIES: &str = include_str!("../tests/fixtures/plex_movies.json");
    const SHOWS: &str = include_str!("../tests/fixtures/plex_shows.json");
    const EPISODES: &str = include_str!("../tests/fixtures/plex_episodes.json");
    const SECTIONS: &str = include_str!("../tests/fixtures/plex_sections.json");

    #[test]
    fn parses_sections() {
        let s = plex::parse_sections(SECTIONS.as_bytes()).unwrap();
        assert_eq!(
            s.iter()
                .map(|s| (s.key.as_str(), s.kind.as_str()))
                .collect::<Vec<_>>(),
            [("1", "movie"), ("2", "show"), ("3", "artist")]
        );
    }

    #[test]
    fn parses_movies_with_guids_and_files() {
        let page = plex::parse_page(MOVIES.as_bytes()).unwrap();
        assert_eq!(page.total, 3);
        let m = &page.items[0];
        assert_eq!(m.title, "The Matrix");
        assert_eq!(m.year, Some(1999));
        assert_eq!(
            m.external_ids(),
            plex::ExternalIds {
                tmdb: Some(603),
                tvdb: Some(169),
                imdb: Some("tt0133093".into())
            }
        );
        assert_eq!(m.files().collect::<Vec<_>>(), ["/all/home/joseph/schrodrive/webdav/971188/Movies/The Matrix (1999)/The.Matrix.1999.1080p.BluRay.x264.mkv"]);
        assert_eq!(m.genre_names(), ["Action", "Science Fiction"]);
        assert_eq!(m.aired().unwrap().to_string(), "1999-03-31");
        // local:// guid and no external ids
        assert_eq!(page.items[2].external_ids(), plex::ExternalIds::default());
    }

    #[test]
    fn parses_shows_and_episodes() {
        let shows = plex::parse_page(SHOWS.as_bytes()).unwrap();
        assert_eq!(shows.items[0].status.as_deref(), Some("Continuing"));
        assert_eq!(shows.items[0].external_ids().tmdb, Some(37854));
        let eps = plex::parse_page(EPISODES.as_bytes()).unwrap();
        let e = &eps.items[0];
        assert_eq!((e.parent_index, e.index), (Some(1), Some(1)));
        assert_eq!(e.grandparent_rating_key.as_deref(), Some("2001"));
        assert_eq!(e.parent_rating_key.as_deref(), Some("3001"));
    }

    #[test]
    fn page_without_total_size_counts_what_it_has() {
        let p = plex::parse_page(br#"{"MediaContainer":{"size":1,"Metadata":[{"ratingKey":"1","type":"movie","title":"x"}]}}"#).unwrap();
        assert_eq!(p.total, 1);
        assert!(plex::parse_page(b"{}").unwrap().items.is_empty());
        assert!(plex::parse_page(b"nope").is_err());
    }

    #[test]
    fn patch_carries_plex_fields() {
        let page = plex::parse_page(MOVIES.as_bytes()).unwrap();
        let p = item_patch(&page.items[0]);
        assert_eq!(p["plexKey"], "1001");
        assert_eq!(p["genres"], json!(["Action", "Science Fiction"]));
        assert_eq!(p["contentRating"], "R");
        assert_eq!(p["studio"], "Warner Bros. Pictures");
        assert_eq!(p["rating"], json!(8.3));
        assert_eq!(p["runtimeMs"], json!(8_160_000));
    }

    #[test]
    fn watch_state_from_plex() {
        let page = plex::parse_page(MOVIES.as_bytes()).unwrap();
        let w = watch_of(&page.items[0]).unwrap();
        assert!(w.played && w.position_ms == 0 && w.play_count == 2);
        assert_eq!(w.last_played.unwrap().timestamp(), 1_690_000_000);
        let heat = watch_of(&page.items[1]).unwrap();
        assert!(!heat.played);
        assert_eq!(heat.position_ms, 3_600_000);
        assert_eq!(watch_of(&page.items[2]), None);
    }

    #[test]
    fn maps_paths_to_sources_and_ids() {
        let rules = vec![PathRule {
            plex_prefix: "/all/home/joseph/schrodrive/webdav/971188/".into(),
            source: "webdav971188".into(),
            strip: String::new(),
            add: String::new(),
        }];
        let sources: HashMap<String, i64> = [("webdav971188".to_owned(), 7)].into();
        let page = plex::parse_page(MOVIES.as_bytes()).unwrap();
        let c = candidates(&page.items[0], &rules, &sources);
        assert!(c.contains(&(
            7,
            "Movies/The Matrix (1999)/The.Matrix.1999.1080p.BluRay.x264.mkv".to_owned()
        )));
        assert!(
            c.iter().any(|(_, p)| p.starts_with("/Movies/")),
            "slash variant for sources that store it"
        );
        assert!(
            candidates(&page.items[2], &rules, &sources).is_empty(),
            "outside every rule"
        );
    }

    #[test]
    fn show_votes_pick_the_majority() {
        let mut m = ShowMaps::default();
        m.vote_show("2001", Some(10));
        m.vote_show("2001", Some(10));
        m.vote_show("2001", Some(11));
        let mut other = ShowMaps::default();
        other.vote_show("2001", Some(11));
        other.vote_show("2001", Some(11));
        m.merge(other);
        assert_eq!(m.show_ids()["2001"], 11);
    }
}
