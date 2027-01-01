//! SQL behind the v1 routes. Browsing reads `titles` (plus small per-card aggregates);
//! `files` is only touched for the titles on screen.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Timelike, Utc};
use serde_json::Value;
use sqlx::{FromRow, PgPool};
use tachyon_catalog::{ProfileId, TitleId};

use crate::art;
use crate::dto::*;
use crate::error::ApiError;
use crate::MediaHooks;

type TagRow = (
    String,
    Option<String>,
    Option<i32>,
    Option<i32>,
    Option<String>,
);
pub(crate) type TrackRow = (
    i32,
    String,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<i32>,
    Option<i32>,
    bool,
    Option<i32>,
    Option<String>,
    Option<String>,
);

pub(crate) struct Q<'a> {
    pub pool: &'a PgPool,
    pub hooks: &'a dyn MediaHooks,
    /// Libraries the caller may see; `None` = all (see `admin::allowed_libraries`).
    pub allowed: Option<Vec<i64>>,
    /// Badge and stream-tag rules (`badges.rs`).
    pub badges: std::sync::Arc<crate::badges::BadgeConfig>,
    /// Parental limit as a minimum age (`parental.rs`); None = no limit.
    pub max_age: Option<i32>,
    /// Titles in the categories this profile hid (Settings > Hide categories); `None` = none.
    pub hidden: Option<std::sync::Arc<crate::categories::Hidden>>,
    /// Friends' Plex servers, for versions that live on one.
    pub friends: Option<std::sync::Arc<tachyon_plexfriends::PlexFriends>>,
    /// An admin reviewing titles hidden for their language (`X-Tachyon-Show-Hidden: 1`).
    pub show_hidden: bool,
    /// For the file tokens in direct-play URLs.
    pub tokens: &'a crate::auth::Tokens,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Filter {
    All,
    Unwatched,
    InProgress,
    BingeReady,
    Returning,
}

impl Filter {
    pub fn parse(s: Option<&str>) -> Result<Self, ApiError> {
        Ok(match s.unwrap_or("all") {
            "all" | "" => Self::All,
            "unwatched" => Self::Unwatched,
            "in-progress" => Self::InProgress,
            "binge-ready" => Self::BingeReady,
            "returning" => Self::Returning,
            _ => return Err(ApiError::bad_request("unknown filter")),
        })
    }

    pub(crate) fn sql(self) -> &'static str {
        // $2 is the profile id. `sub` is every title in t's tree (itself, seasons, episodes).
        const SUB: &str = "(SELECT t.id UNION ALL SELECT s.id FROM titles s WHERE s.parent_id = t.id
                            UNION ALL SELECT e.id FROM titles s JOIN titles e ON e.parent_id = s.id WHERE s.parent_id = t.id)";
        match self {
            Self::All => "",
            Self::Unwatched => {
                "AND CASE WHEN t.kind = 'movie'
                     THEN NOT EXISTS (SELECT 1 FROM watch_state w WHERE w.profile_id = $2 AND w.title_id = t.id AND w.played)
                     ELSE EXISTS (SELECT 1 FROM titles s JOIN titles e ON e.parent_id = s.id
                                  LEFT JOIN watch_state w ON w.profile_id = $2 AND w.title_id = e.id
                                  WHERE s.parent_id = t.id AND (w.played IS NULL OR NOT w.played)) END"
            }
            Self::InProgress => const_format(&[
                "AND EXISTS (SELECT 1 FROM watch_state w WHERE w.profile_id = $2 AND w.title_id IN ",
                SUB,
                " AND (NOT w.played AND w.position_ms > 0 OR t.kind = 'show'))
                 AND (t.kind = 'movie' OR EXISTS (SELECT 1 FROM titles s JOIN titles e ON e.parent_id = s.id
                      LEFT JOIN watch_state w ON w.profile_id = $2 AND w.title_id = e.id
                      WHERE s.parent_id = t.id AND (w.played IS NULL OR NOT w.played)))",
            ]),
            // The same rules as the badges (badges::ShowFacts): every episode here; still on the air.
            Self::BingeReady => {
                "AND t.metadata->>'status' IN ('Ended', 'Canceled') AND (t.metadata->>'tmdbEpisodes')::int > 0
                 AND (SELECT count(*) FROM titles s JOIN titles e ON e.parent_id = s.id
                      WHERE s.parent_id = t.id AND s.season_number > 0 AND e.playable) >= (t.metadata->>'tmdbEpisodes')::int"
            }
            Self::Returning => {
                "AND t.metadata->>'status' IN ('Returning Series', 'Continuing')
                 AND (coalesce(t.metadata->>'nextAirDate', '') <> ''
                      OR CASE WHEN t.metadata->>'lastAirDate' ~ '^\\d{4}-\\d{2}-\\d{2}$'
                              THEN (t.metadata->>'lastAirDate')::date > current_date - 548 ELSE false END)"
            }
        }
    }
}

/// Joins static SQL pieces once; leaks are bounded (one per filter kind, cached).
fn const_format(parts: &[&str]) -> &'static str {
    use std::sync::OnceLock;
    static CACHE: OnceLock<std::sync::Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let joined = parts.concat();
    let mut cache = CACHE
        .get_or_init(Default::default)
        .lock()
        .expect("sql cache");
    if let Some(s) = cache.get(&joined) {
        return s;
    }
    let leaked: &'static str = Box::leak(joined.clone().into_boxed_str());
    cache.insert(joined, leaked);
    leaked
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sort {
    Added,
    Title,
    Year,
    /// TMDB's score, highest first (titles without one last).
    Rating,
    /// How many profiles on this server have played it, then the score.
    Watched,
}

impl Sort {
    pub fn parse(s: Option<&str>) -> Result<Self, ApiError> {
        Ok(match s.unwrap_or("added") {
            "added" | "" => Self::Added,
            "title" => Self::Title,
            "year" | "released" => Self::Year,
            "rating" => Self::Rating,
            "watched" => Self::Watched,
            _ => return Err(ApiError::bad_request("unknown sort")),
        })
    }

    fn sql(self) -> &'static str {
        match self {
            Self::Added => "t.added_at DESC, t.id DESC",
            Self::Title => "t.sort_name, t.id",
            Self::Year => "t.year DESC NULLS LAST, t.sort_name, t.id",
            Self::Rating => "(CASE WHEN jsonb_typeof(t.metadata->'rating') = 'number' THEN (t.metadata->>'rating')::float8 END) DESC NULLS LAST, t.sort_name, t.id",
            Self::Watched => "coalesce(pop.n, 0) DESC, (CASE WHEN jsonb_typeof(t.metadata->'rating') = 'number' THEN (t.metadata->>'rating')::float8 END) DESC NULLS LAST, t.sort_name, t.id",
        }
    }

    /// A `WITH` clause the order needs (empty for the others): per title, how many different
    /// profiles started or finished it, counting a show's episodes towards the show.
    fn with(self) -> &'static str {
        match self {
            Self::Watched => {
                "WITH pop AS (
                    SELECT CASE x.kind WHEN 'episode' THEN se.parent_id WHEN 'season' THEN x.parent_id ELSE x.id END AS tid,
                           count(DISTINCT w.profile_id) AS n
                    FROM watch_state w
                    JOIN titles x ON x.id = w.title_id
                    LEFT JOIN titles se ON x.kind = 'episode' AND se.id = x.parent_id
                    WHERE w.played OR w.position_ms > 0
                    GROUP BY 1)"
            }
            _ => "",
        }
    }

    fn join(self) -> &'static str {
        match self {
            Self::Watched => "LEFT JOIN pop ON pop.tid = t.id",
            _ => "",
        }
    }
}

/// Kept current by triggers on `files` (migration 0600).
/// Playable and not hidden for its language (`titles.lang_hidden`, migration 1200).
pub(crate) const PLAYABLE: &str = "(t.playable AND NOT t.lang_hidden)";

#[derive(Debug, Clone, FromRow)]
struct CardRow {
    id: i64,
    kind: String,
    name: String,
    year: Option<i32>,
    metadata: Value,
    season_number: Option<i32>,
    episode_number: Option<i32>,
    absolute_number: Option<i32>,
    overview: Option<String>,
    air_date: Option<NaiveDate>,
    episode_count: Option<i64>,
    /// Playable regular episodes (specials aside): Binge ready needs all of TMDB's.
    ready_episodes: Option<i64>,
    season_count: Option<i64>,
    latest_added: Option<DateTime<Utc>>,
    first_aired: Option<NaiveDate>,
    playable: bool,
    duration_ms: Option<i64>,
    position_ms: Option<i64>,
    played: Option<bool>,
    show_id: Option<i64>,
    show_name: Option<String>,
    ep_season: Option<i32>,
}

#[derive(Debug, Clone, FromRow)]
struct BestFile {
    title_id: i64,
    file_id: i64,
    path: String,
    source: String,
    duration_ms: Option<i64>,
    container: Option<String>,
}

fn kind_of(s: &str) -> Kind {
    match s {
        "movie" => Kind::Movie,
        "show" => Kind::Show,
        "season" => Kind::Season,
        _ => Kind::Episode,
    }
}

fn thousands(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

pub(crate) fn compact(n: i64) -> String {
    match n {
        n if n >= 1_000_000 => format!("{:.1}M", n as f64 / 1e6).replace(".0M", "M"),
        n if n >= 100_000 => format!("{}k", n / 1000),
        n => thousands(n),
    }
}

fn runtime(ms: i64) -> String {
    let m = (ms + 30_000) / 60_000;
    if m >= 60 {
        format!("{}h {}m", m / 60, m % 60)
    } else {
        format!("{m} min")
    }
}

pub(crate) fn episode_code(
    season: Option<i32>,
    episode: Option<i32>,
    absolute: Option<i32>,
) -> String {
    match (season, episode, absolute) {
        (Some(s), Some(e), _) if s > 0 || absolute.is_none() => format!("S{s:02} E{e:02}"),
        (_, _, Some(a)) => format!("E{a}"),
        (None, Some(e), None) => format!("E{e}"),
        _ => String::new(),
    }
}

/// The default badge rules (what `BadgeConfig::default()` does); kept for the tests.
#[cfg(test)]
pub(crate) fn badge_for(
    kind: Kind,
    added: DateTime<Utc>,
    latest: Option<DateTime<Utc>>,
    status: Option<&str>,
    now: DateTime<Utc>,
) -> Option<Badge> {
    crate::badges::BadgeConfig::default().badge(kind, added, latest, status, now)
}

pub(crate) fn art_for(name: &str, meta: &Value) -> Art {
    // Colours picked from the artwork win over the stand-in hashed from the title.
    let picked = |k: &str| {
        meta.get(k)
            .and_then(Value::as_str)
            .filter(|c| tachyon_metadata::palette::parse_hex(c).is_some())
            .map(str::to_owned)
    };
    let (bg, ink) = match (picked("bg"), picked("ink")) {
        (Some(bg), Some(ink)) => (bg, ink),
        _ => {
            let (bg, ink) = art::colours(name);
            (bg.to_owned(), ink.to_owned())
        }
    };
    let s = |k: &str| meta.get(k).and_then(Value::as_str).map(str::to_owned);
    Art {
        poster: s("poster"),
        backdrop: s("backdrop"),
        thumb: s("thumb"),
        bg,
        ink,
        backdrop_focus: backdrop_focus(meta),
    }
}

/// The stored focus of a title's backdrop, when it was worked out for the backdrop the title has
/// now (a replaced backdrop is looked at again; until then it is centred).
pub(crate) fn backdrop_focus(meta: &Value) -> Option<crate::dto::Focus> {
    let f = meta.get("backdropFocus")?;
    if f.get("for")?.as_str()? != meta.get("backdrop")?.as_str()? {
        return None;
    }
    let at = |k: &str| {
        f.get(k)
            .and_then(Value::as_f64)
            .filter(|v| (0.0..=1.0).contains(v))
    };
    Some(crate::dto::Focus {
        x: at("x")? as f32,
        y: at("y")? as f32,
    })
}

impl CardRow {
    fn card(&self, now: DateTime<Utc>, cfg: &crate::badges::BadgeConfig) -> TitleCard {
        let kind = kind_of(&self.kind);
        let art_name = self.show_name.as_deref().unwrap_or(&self.name);
        let meta = match kind {
            Kind::Movie => match (self.year, self.duration_ms) {
                (Some(y), Some(d)) => format!("{y} · {}", runtime(d)),
                (Some(y), None) => y.to_string(),
                (None, Some(d)) => runtime(d),
                _ => String::new(),
            },
            Kind::Show => {
                let n = self.episode_count.unwrap_or(0);
                format!("{} ep{}", thousands(n), if n == 1 { "" } else { "s" })
            }
            Kind::Season => format!("{} episodes", thousands(self.episode_count.unwrap_or(0))),
            Kind::Episode => {
                episode_code(self.ep_season, self.episode_number, self.absolute_number)
            }
        };
        let progress = match (self.position_ms, self.played, self.duration_ms) {
            (Some(p), Some(false), Some(d)) if p > 0 && d > 0 => {
                Some((p as f64 / d as f64).min(1.0))
            }
            _ => None,
        };
        TitleCard {
            id: self.id.to_string(),
            kind,
            title: self.name.clone(),
            year: self.year,
            // Air dates, not when files arrived: "new" means new to the world, not to this server.
            badge: cfg.badge_with(
                kind,
                self.first_aired
                    .and_then(|d| d.and_hms_opt(0, 0, 0))
                    .map(|d| d.and_utc())
                    .unwrap_or(DateTime::<Utc>::MIN_UTC),
                self.latest_added,
                self.metadata.get("status").and_then(Value::as_str),
                crate::badges::ShowFacts::of(&self.metadata, self.ready_episodes.unwrap_or(0), now),
                now,
            ),
            art: art_for(art_name, &self.metadata),
            meta,
            progress,
            playable: self.playable,
            number: if kind == Kind::Season {
                self.season_number
            } else {
                None
            },
        }
    }
}

impl Q<'_> {
    // ---- library access ---------------------------------------------------------------

    fn lib_ok(&self, library: i64) -> bool {
        self.allowed.as_ref().is_none_or(|a| a.contains(&library))
    }

    /// The playable test for titles (`t`); admins reviewing hidden languages see those too.
    pub(crate) fn playable(&self) -> &'static str {
        if self.show_hidden {
            "t.playable"
        } else {
            PLAYABLE
        }
    }

    /// The same for children (`alias`): hidden episodes and seasons are not listed.
    pub(crate) fn not_hidden(&self, alias: &str) -> String {
        if self.show_hidden {
            String::new()
        } else {
            format!(" AND NOT {alias}.lang_hidden")
        }
    }

    /// SQL for top-level titles (`t`) allowed by the parental limit ("" without one).
    pub(crate) fn rating_sql(&self) -> String {
        let mut sql = match self.max_age {
            Some(age) => format!(
                " AND coalesce(tachyon_rating_age(t.metadata->>'contentRating'), 99) <= {age}"
            ),
            None => String::new(),
        };
        if let Some(h) = &self.hidden {
            sql.push_str(&h.sql);
        }
        sql
    }

    /// 404 unless the title belongs to a library the caller may see and fits their rating limit.
    pub async fn check_title(&self, id: TitleId) -> Result<(), ApiError> {
        if !self.show_hidden
            && sqlx::query_scalar::<_, bool>("SELECT lang_hidden FROM titles WHERE id = $1")
                .bind(id.0)
                .fetch_optional(self.pool)
                .await?
                .unwrap_or(false)
        {
            return Err(ApiError::not_found("no such title"));
        }
        if let Some(age) = self.max_age {
            if crate::parental::filter_ids(self.pool, &[id.0], age)
                .await?
                .is_empty()
            {
                return Err(ApiError::not_found("no such title"));
            }
        }
        let Some(allowed) = &self.allowed else {
            return Ok(());
        };
        match crate::admin_queries::title_library(self.pool, id.0).await? {
            Some(Some(lib)) if allowed.contains(&lib) => Ok(()),
            _ => Err(ApiError::not_found("no such title")),
        }
    }

    /// The ids the caller may see, in the given order; titles in a category they hid are left out.
    pub async fn visible(&self, ids: Vec<i64>) -> Result<Vec<i64>, ApiError> {
        let mut ids = ids;
        if let Some(h) = &self.hidden {
            ids.retain(|i| !h.ids.contains(i));
        }
        self.visible_unhidden(ids).await
    }

    /// The ids the caller may see, in the given order, and apart from them the ones left out only
    /// because they sit in a category the profile hid (what a parental or library limit drops is in
    /// neither list).
    pub async fn visible_and_hidden(
        &self,
        ids: Vec<i64>,
    ) -> Result<(Vec<i64>, Vec<i64>), ApiError> {
        let ids = self.visible_unhidden(ids).await?;
        Ok(match &self.hidden {
            Some(h) => ids.into_iter().partition(|i| !h.ids.contains(i)),
            None => (ids, Vec::new()),
        })
    }

    /// The same as `visible`, but titles in hidden categories stay: for a title the person asked for by name
    /// (reporting a problem with it, a request they made).
    pub async fn visible_unhidden(&self, ids: Vec<i64>) -> Result<Vec<i64>, ApiError> {
        let ids = if self.show_hidden || ids.is_empty() {
            ids
        } else {
            let hidden: std::collections::HashSet<i64> =
                sqlx::query_scalar("SELECT id FROM titles WHERE id = ANY($1) AND lang_hidden")
                    .bind(&ids)
                    .fetch_all(self.pool)
                    .await?
                    .into_iter()
                    .collect();
            ids.into_iter().filter(|i| !hidden.contains(i)).collect()
        };
        let ids = match &self.allowed {
            None => ids,
            Some(a) => crate::admin_queries::ids_in_libraries(self.pool, &ids, a).await?,
        };
        match self.max_age {
            Some(age) => crate::parental::filter_ids(self.pool, &ids, age).await,
            None => Ok(ids),
        }
    }

    async fn rows(
        &self,
        ids: &[i64],
        profile: ProfileId,
    ) -> Result<HashMap<i64, CardRow>, ApiError> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let sql = format!(
            "SELECT t.id, t.kind, t.name, t.year, t.metadata, t.added_at, t.season_number, t.episode_number,
                    t.absolute_number, t.overview, t.air_date,
                    CASE WHEN t.kind = 'show' THEN (SELECT count(*) FROM titles s JOIN titles e ON e.parent_id = s.id WHERE s.parent_id = t.id)
                         WHEN t.kind = 'season' THEN (SELECT count(*) FROM titles e WHERE e.parent_id = t.id) END AS episode_count,
                    CASE WHEN t.kind = 'show' THEN (SELECT count(*) FROM titles s JOIN titles e ON e.parent_id = s.id WHERE s.parent_id = t.id AND s.season_number > 0 AND e.playable) END AS ready_episodes,
                    CASE WHEN t.kind = 'show' THEN (SELECT count(*) FROM titles s WHERE s.parent_id = t.id AND s.season_number > 0) END AS season_count,
                    CASE WHEN t.kind = 'show' THEN (SELECT max(e.air_date)::timestamptz FROM titles s JOIN titles e ON e.parent_id = s.id
                         WHERE s.parent_id = t.id AND s.season_number > 0 AND e.air_date <= current_date
                           AND EXISTS (SELECT 1 FROM files f WHERE f.title_id = e.id AND f.state = 'available')) END AS latest_added,
                    CASE WHEN t.kind = 'show' THEN coalesce(t.air_date,
                         CASE WHEN t.metadata->>'firstAirDate' ~ '^[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]$' THEN (t.metadata->>'firstAirDate')::date END,
                         (SELECT min(e.air_date) FROM titles s JOIN titles e ON e.parent_id = s.id WHERE s.parent_id = t.id AND s.season_number > 0)) END AS first_aired,
                    {PLAYABLE} AS playable,
                    coalesce((SELECT max(f.duration_ms) FROM files f WHERE f.title_id = t.id AND f.state = 'available'),
                             (t.metadata->>'runtimeMs')::bigint) AS duration_ms,
                    w.position_ms, w.played,
                    sh.id AS show_id, sh.name AS show_name, se.season_number AS ep_season
             FROM titles t
             LEFT JOIN watch_state w ON w.profile_id = $2 AND w.title_id = t.id
             LEFT JOIN titles se ON t.kind = 'episode' AND se.id = t.parent_id
             LEFT JOIN titles sh ON t.kind = 'episode' AND sh.id = se.parent_id
             WHERE t.id = ANY($1)"
        );
        let rows: Vec<CardRow> = sqlx::query_as(&sql)
            .bind(ids)
            .bind(profile.0)
            .fetch_all(self.pool)
            .await?;
        Ok(rows.into_iter().map(|r| (r.id, r)).collect())
    }

    async fn best_files(&self, ids: &[i64]) -> Result<HashMap<i64, BestFile>, ApiError> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        // Healthy source, then quality score, then size (see tachyon_catalog::quality)
        let rows: Vec<BestFile> = sqlx::query_as(&format!(
            "SELECT DISTINCT ON (q.title_id) q.title_id, q.file_id, q.path, s.name AS source, q.duration_ms, q.container
             FROM file_quality q JOIN sources s ON s.id = q.source_id
             WHERE q.title_id = ANY($1) AND q.state = 'available'
             ORDER BY {}",
            tachyon_catalog::PICK_ORDER
        ))
        .bind(ids)
        .fetch_all(self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| (r.title_id, r)).collect())
    }

    fn episode_from(
        &self,
        r: &CardRow,
        best: Option<&BestFile>,
        now: DateTime<Utc>,
    ) -> EpisodeCard {
        let ready = best.is_some_and(|b| self.hooks.is_ready(&b.source, &b.path));
        let overview = r
            .overview
            .as_deref()
            .map(tachyon_media::richtext::describe)
            .unwrap_or_default();
        EpisodeCard {
            note: None,
            card: r.card(now, &self.badges),
            show_id: r.show_id.map(|i| i.to_string()).unwrap_or_default(),
            show_title: r.show_name.clone().unwrap_or_default(),
            season_number: r.ep_season,
            episode_number: r.episode_number,
            absolute_number: r.absolute_number,
            code: episode_code(r.ep_season, r.episode_number, r.absolute_number),
            duration_ms: r.duration_ms,
            position_ms: r.position_ms.filter(|_| r.played == Some(false)),
            watched: r.played == Some(true),
            ready,
            overview: overview.plain,
            overview_rich: overview.rich,
            rating: r
                .metadata
                .get("rating")
                .and_then(Value::as_f64)
                .filter(|v| *v > 0.0),
            credits: {
                let names = |k: &str| -> Vec<String> {
                    r.metadata
                        .get(k)
                        .and_then(|v| serde_json::from_value(v.clone()).ok())
                        .unwrap_or_default()
                };
                let c = crate::dto::EpisodeCredits {
                    directors: names("directors"),
                    writers: names("writers"),
                    guest_stars: r
                        .metadata
                        .get("guestStars")
                        .and_then(|v| serde_json::from_value(v.clone()).ok())
                        .unwrap_or_default(),
                };
                (!c.directors.is_empty() || !c.writers.is_empty() || !c.guest_stars.is_empty())
                    .then_some(c)
            },
        }
    }

    /// Cards for ids, in the given order (episodes as episode cards).
    pub async fn cards(&self, ids: &[i64], profile: ProfileId) -> Result<Vec<Card>, ApiError> {
        let rows = self.rows(ids, profile).await?;
        let eps: Vec<i64> = rows
            .values()
            .filter(|r| r.kind == "episode")
            .map(|r| r.id)
            .collect();
        let best = self.best_files(&eps).await?;
        let now = Utc::now();
        Ok(ids
            .iter()
            .filter_map(|id| rows.get(id))
            .map(|r| {
                if r.kind == "episode" {
                    Card::Episode(Box::new(self.episode_from(r, best.get(&r.id), now)))
                } else {
                    Card::Title(r.card(now, &self.badges))
                }
            })
            .collect())
    }

    pub(crate) async fn title_cards(
        &self,
        ids: &[i64],
        profile: ProfileId,
    ) -> Result<Vec<TitleCard>, ApiError> {
        let rows = self.rows(ids, profile).await?;
        let now = Utc::now();
        Ok(ids
            .iter()
            .filter_map(|id| rows.get(id))
            .map(|r| r.card(now, &self.badges))
            .collect())
    }

    pub async fn episode_card(
        &self,
        id: TitleId,
        profile: ProfileId,
    ) -> Result<Option<EpisodeCard>, ApiError> {
        Ok(self
            .cards(&[id.0], profile)
            .await?
            .into_iter()
            .find_map(|c| match c {
                Card::Episode(e) => Some(*e),
                Card::Title(_) => None,
            }))
    }

    // ---- users ------------------------------------------------------------------------

    pub async fn user_count(&self) -> Result<i64, ApiError> {
        Ok(sqlx::query_scalar("SELECT count(*) FROM users")
            .fetch_one(self.pool)
            .await?)
    }

    pub async fn user_by_name(&self, name: &str) -> Result<Option<(i64, String)>, ApiError> {
        Ok(
            sqlx::query_as("SELECT id, password_hash FROM users WHERE lower(name) = lower($1)")
                .bind(name.trim())
                .fetch_optional(self.pool)
                .await?,
        )
    }

    pub async fn user_with_profiles(
        &self,
        user: i64,
    ) -> Result<(UserDto, Vec<ProfileDto>), ApiError> {
        let (name, perms): (String, Value) =
            sqlx::query_as("SELECT name, permissions FROM users WHERE id = $1")
                .bind(user)
                .fetch_optional(self.pool)
                .await?
                .ok_or_else(|| ApiError::unauthorized("user no longer exists"))?;
        type ProfileRow = (
            i64,
            String,
            bool,
            Option<String>,
            bool,
            Option<String>,
            Option<String>,
        );
        let profiles: Vec<ProfileRow> =
            sqlx::query_as("SELECT p.id, p.name, p.pin_hash IS NOT NULL, p.max_rating, u.default_profile_id IS NOT DISTINCT FROM p.id, p.color, p.icon
                            FROM profiles p JOIN users u ON u.id = p.user_id WHERE p.user_id = $1 ORDER BY p.id")
                .bind(user)
                .fetch_all(self.pool)
                .await?;
        Ok((
            UserDto {
                id: user.to_string(),
                name,
                admin: perms.get("admin").and_then(Value::as_bool).unwrap_or(false),
            },
            profiles
                .into_iter()
                .map(
                    |(id, name, has_pin, max_rating, is_default, color, icon)| ProfileDto {
                        id: id.to_string(),
                        name,
                        has_pin,
                        max_rating,
                        is_default,
                        color: Some(color.unwrap_or_else(|| crate::parental::default_color(id))),
                        icon,
                    },
                )
                .collect(),
        ))
    }

    pub async fn profile_belongs(&self, profile: i64, user: i64) -> Result<bool, ApiError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM profiles WHERE id = $1 AND user_id = $2)",
        )
        .bind(profile)
        .bind(user)
        .fetch_one(self.pool)
        .await?)
    }

    // ---- browsing ---------------------------------------------------------------------

    pub async fn libraries(&self) -> Result<Vec<Library>, ApiError> {
        let rows: Vec<(i64, String, String, i64)> = sqlx::query_as(
            "SELECT l.id, l.name, l.kind,
                    CASE l.kind
                        WHEN 'music' THEN (SELECT count(*) FROM music_albums a WHERE a.library_id = l.id)
                        WHEN 'photos' THEN (SELECT count(*) FROM photos p WHERE p.library_id = l.id)
                        WHEN 'books' THEN (SELECT count(*) FROM books b WHERE b.library_id = l.id)
                        ELSE (SELECT count(*) FROM titles t WHERE t.library_id = l.id AND t.kind IN ('movie', 'show'))
                    END AS n
             FROM libraries l ORDER BY l.id",
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .filter(|r| self.lib_ok(r.0))
            .map(|(id, name, kind, n)| Library {
                id: id.to_string(),
                name,
                kind,
                count: n,
                count_label: compact(n),
            })
            .collect())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn library_titles(
        &self,
        lib: i64,
        profile: ProfileId,
        filter: Filter,
        sort: Sort,
        limit: i64,
        offset: i64,
        only: Option<&[i64]>,
    ) -> Result<(Vec<TitleCard>, bool), ApiError> {
        if !self.lib_ok(lib) {
            return Err(ApiError::not_found("no such library"));
        }
        let playable = self.playable();
        let sql = format!(
            "{} SELECT t.id FROM titles t {}
             WHERE t.library_id = $1 AND t.kind IN ('movie', 'show') AND ($2::bigint IS NOT NULL) AND ($5::bigint[] IS NULL OR t.id = ANY($5)) AND {playable} {}{}
             ORDER BY {} LIMIT $3 OFFSET $4",
            sort.with(),
            sort.join(),
            filter.sql(),
            self.rating_sql(),
            sort.sql()
        );
        let mut ids: Vec<i64> = sqlx::query_scalar(&sql)
            .bind(lib)
            .bind(profile.0)
            .bind(limit + 1)
            .bind(offset)
            .bind(only)
            .fetch_all(self.pool)
            .await?;
        let more = ids.len() as i64 > limit;
        ids.truncate(limit as usize);
        Ok((self.title_cards(&ids, profile).await?, more))
    }

    pub async fn children(&self, id: TitleId, profile: ProfileId) -> Result<Vec<Card>, ApiError> {
        self.check_title(id).await?;
        let ids: Vec<i64> = sqlx::query_scalar(&format!(
            "SELECT t.id FROM titles t WHERE t.parent_id = $1{}
             ORDER BY (t.season_number = 0), t.season_number NULLS LAST, t.episode_number NULLS LAST, t.id",
            self.not_hidden("t")
        ))
        .bind(id.0)
        .fetch_all(self.pool)
        .await?;
        if ids.is_empty() && !self.exists(id).await? {
            return Err(ApiError::not_found("no such title"));
        }
        self.cards(&ids, profile).await
    }

    async fn exists(&self, id: TitleId) -> Result<bool, ApiError> {
        Ok(
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM titles WHERE id = $1)")
                .bind(id.0)
                .fetch_one(self.pool)
                .await?,
        )
    }

    /// The episode Play/Resume should start for a show or season: the most recent one in
    /// progress, else the first unwatched one after the last watched one, else the first.
    pub async fn next_episode(
        &self,
        id: TitleId,
        profile: ProfileId,
    ) -> Result<Option<TitleId>, ApiError> {
        let kind: Option<String> = sqlx::query_scalar("SELECT kind FROM titles WHERE id = $1")
            .bind(id.0)
            .fetch_optional(self.pool)
            .await?;
        let scope = match kind.as_deref() {
            None => return Err(ApiError::not_found("no such title")),
            Some("show") => "se.parent_id = $1",
            Some("season") => "se.id = $1",
            Some(_) => return Ok(None),
        };
        let eps: Vec<EpRow> = sqlx::query_as(&format!(
            "SELECT e.id, w.position_ms, w.played, w.last_played
             FROM titles se JOIN titles e ON e.parent_id = se.id
             LEFT JOIN watch_state w ON w.profile_id = $2 AND w.title_id = e.id
             WHERE {scope} AND EXISTS (SELECT 1 FROM files f WHERE f.title_id = e.id AND f.state = 'available') AND NOT e.lang_hidden
             ORDER BY (se.season_number = 0), se.season_number, e.episode_number"
        ))
        .bind(id.0)
        .bind(profile.0)
        .fetch_all(self.pool)
        .await?;
        Ok(pick_next(&eps).map(TitleId))
    }

    /// The clear logo of a title (fanart.tv's, else TMDB's), if it has one.
    async fn logo_of(&self, id: &str) -> Option<String> {
        let id: i64 = id.parse().ok()?;
        sqlx::query_scalar("SELECT coalesce(nullif(metadata->>'clearlogo', ''), nullif(metadata->>'logo', '')) FROM titles WHERE id = $1").bind(id).fetch_optional(self.pool).await.ok().flatten().flatten()
    }

    pub async fn detail(&self, id: TitleId, profile: ProfileId) -> Result<TitleDetail, ApiError> {
        self.check_title(id).await?;
        let rows = self.rows(&[id.0], profile).await?;
        let r = rows
            .get(&id.0)
            .ok_or_else(|| ApiError::not_found("no such title"))?;
        let now = Utc::now();
        let card = r.card(now, &self.badges);
        let meta = &r.metadata;
        let strings = |k: &str| -> Vec<String> {
            meta.get(k)
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default()
        };
        let (seasons, next, ready_count, tags, first, last) = match card.kind {
            Kind::Show | Kind::Season => {
                let season_ids: Vec<i64> = if card.kind == Kind::Show {
                    sqlx::query_scalar("SELECT id FROM titles WHERE parent_id = $1 AND kind = 'season' ORDER BY (season_number = 0), season_number")
                        .bind(id.0)
                        .fetch_all(self.pool)
                        .await?
                } else {
                    Vec::new()
                };
                let next = match self.next_episode(id, profile).await? {
                    Some(e) => self.episode_card(e, profile).await?,
                    None => None,
                };
                let scope = if card.kind == Kind::Show {
                    "se.parent_id = $1"
                } else {
                    "se.id = $1"
                };
                let files: Vec<(String, String, Option<NaiveDate>)> = sqlx::query_as(&format!(
                    "SELECT DISTINCT ON (e.id) s.name, f.path, e.air_date
                     FROM titles se JOIN titles e ON e.parent_id = se.id
                     JOIN files f ON f.title_id = e.id AND f.state = 'available'
                     JOIN sources s ON s.id = f.source_id
                     WHERE {scope} ORDER BY e.id, f.size DESC"
                ))
                .bind(id.0)
                .fetch_all(self.pool)
                .await?;
                let ready = files
                    .iter()
                    .filter(|(s, p, _)| self.hooks.is_ready(s, p))
                    .count() as i64;
                let dates: Vec<NaiveDate> = files.iter().filter_map(|f| f.2).collect();
                let first = dates.iter().min().map(|d| d.to_string());
                let last = dates.iter().max().map(|d| d.to_string());
                (
                    self.title_cards(&season_ids, profile).await?,
                    next,
                    Some(ready),
                    Vec::new(),
                    first,
                    last,
                )
            }
            Kind::Movie | Kind::Episode => {
                let best = self.best_files(&[id.0]).await?;
                let b = best.get(&id.0);
                let ready = b.map(|b| i64::from(self.hooks.is_ready(&b.source, &b.path)));
                let mut tags = Vec::new();
                if let Some(b) = b {
                    let streams: Vec<TagRow> = sqlx::query_as(
                        "SELECT kind, codec, height, channels, hdr FROM streams WHERE file_id = $1 AND is_default ORDER BY idx",
                    )
                    .bind(b.file_id)
                    .fetch_all(self.pool)
                    .await?;
                    tags = self.badges.stream_tags(&streams);
                }
                (
                    Vec::new(),
                    None,
                    ready,
                    tags,
                    r.air_date.map(|d| d.to_string()),
                    None,
                )
            }
        };
        let (in_watchlist, favorite, user_rating) = self.user_state(id, profile).await?;
        let watched = match card.kind {
            Kind::Show | Kind::Season => {
                // Every episode in the tree is played (and there is at least one).
                let (total, played): (i64, i64) = sqlx::query_as(
                    "WITH RECURSIVE d AS (SELECT id, kind FROM titles WHERE id = $1
                                          UNION ALL SELECT t.id, t.kind FROM titles t JOIN d ON t.parent_id = d.id)
                     SELECT count(*), count(*) FILTER (WHERE w.played)
                     FROM d LEFT JOIN watch_state w ON w.profile_id = $2 AND w.title_id = d.id
                     WHERE d.kind = 'episode'",
                )
                .bind(id.0)
                .bind(profile.0)
                .fetch_one(self.pool)
                .await?;
                total > 0 && played == total
            }
            _ => r.played == Some(true),
        };
        let (versions, more_versions) = if matches!(card.kind, Kind::Movie | Kind::Episode) {
            let all = tachyon_catalog::versions_with_hidden(self.pool, &[id.0])
                .await?
                .remove(&id.0)
                .unwrap_or_default();
            let tidy: Option<serde_json::Value> =
                sqlx::query_scalar("SELECT value FROM settings WHERE key = 'tidy_versions'")
                    .fetch_optional(self.pool)
                    .await?;
            VersionDto::split(&all, tidy != Some(serde_json::Value::Bool(false)))
        } else {
            (Vec::new(), Vec::new())
        };
        let x = self
            .detail_extras(id.0, r.kind.as_str(), meta, profile)
            .await?;
        let overview = r
            .overview
            .as_deref()
            .map(tachyon_media::richtext::describe)
            .unwrap_or_default();
        Ok(TitleDetail {
            cast: x.cast,
            crew: x.crew,
            keywords: x.keywords,
            trailers: x.trailers,
            ratings: x.ratings,
            collection: x.collection,
            more_like_this: x.more_like_this,
            logo: x.logo,
            clear_art: x.clearart,
            banner: x.banner,
            certifications: x.certifications,
            original_title: x.original_title,
            localized_title: x.localized_title,
            facts: x.facts,
            versions,
            more_versions,
            in_watchlist,
            watched,
            favorite,
            user_rating,
            rating: meta.get("rating").and_then(Value::as_f64),
            overview: overview.plain,
            overview_rich: overview.rich,
            genres: strings("genres"),
            runtime_ms: r.duration_ms,
            first_aired: first,
            last_aired: last,
            season_count: r.season_count,
            episode_count: r.episode_count,
            ready_count,
            tags,
            next,
            seasons,
            card,
        })
    }

    /// Home, with Continue watching in the order they're most likely to pick up now (see
    /// `resume_score`), given the app's time zone (minutes east of UTC).
    pub async fn home_at(
        &self,
        profile: ProfileId,
        tz_offset: Option<i32>,
    ) -> Result<Home, ApiError> {
        // In progress: movies and episodes with a position.
        let in_progress: Vec<(i64, Option<i64>, Option<DateTime<Utc>>)> = sqlx::query_as(
            "SELECT w.title_id, sh.id, w.last_played FROM watch_state w
             JOIN titles t ON t.id = w.title_id
             LEFT JOIN titles se ON t.kind = 'episode' AND se.id = t.parent_id
             LEFT JOIN titles sh ON sh.id = se.parent_id
             WHERE w.profile_id = $1 AND NOT w.played AND w.position_ms > 0 AND t.kind IN ('movie', 'episode')
               -- an episode left half-watched is dropped once a later one in the same show was finished:
               -- the show is then up next (below), not back at the old place
               AND NOT (t.kind = 'episode' AND EXISTS (
                   SELECT 1 FROM watch_state w2 JOIN titles e2 ON e2.id = w2.title_id
                   JOIN titles se2 ON se2.id = e2.parent_id
                   WHERE w2.profile_id = $1 AND w2.played AND se2.parent_id = sh.id
                     AND w2.last_played > coalesce(w.last_played, '-infinity')))
             ORDER BY w.last_played DESC NULLS LAST LIMIT 40",
        )
        .bind(profile.0)
        .fetch_all(self.pool)
        .await?;
        // Up next: shows whose most recent activity was a finished episode. An episode opened and
        // left at 0 is not activity: the show stays up next.
        let finished: Vec<(i64, DateTime<Utc>)> = sqlx::query_as(
            "SELECT show_id, last_played FROM (
                 SELECT DISTINCT ON (sh.id) sh.id AS show_id, w.last_played, w.played
                 FROM watch_state w JOIN titles e ON e.id = w.title_id AND e.kind = 'episode'
                 JOIN titles se ON se.id = e.parent_id JOIN titles sh ON sh.id = se.parent_id
                 WHERE w.profile_id = $1 AND w.last_played IS NOT NULL AND (w.played OR w.position_ms > 0)
                 ORDER BY sh.id, w.last_played DESC) x
             WHERE played ORDER BY last_played DESC LIMIT 20",
        )
        .bind(profile.0)
        .fetch_all(self.pool)
        .await?;

        let in_progress = {
            let ok: std::collections::HashSet<i64> = self
                .visible(in_progress.iter().map(|r| r.0).collect())
                .await?
                .into_iter()
                .collect();
            in_progress
                .into_iter()
                .filter(|r| ok.contains(&r.0))
                .collect::<Vec<_>>()
        };
        let finished = {
            let ok: std::collections::HashSet<i64> = self
                .visible(finished.iter().map(|r| r.0).collect())
                .await?
                .into_iter()
                .collect();
            finished
                .into_iter()
                .filter(|r| ok.contains(&r.0))
                .collect::<Vec<_>>()
        };
        // (what to play, its show or movie, last watched)
        let mut entries: Vec<(i64, i64, DateTime<Utc>)> = Vec::new();
        let mut shows_seen = std::collections::HashSet::new();
        for (title, show, at) in &in_progress {
            if show.is_none_or(|s| shows_seen.insert(s)) {
                entries.push((*title, show.unwrap_or(*title), at.unwrap_or_else(Utc::now)));
            }
        }
        for (show, at) in finished {
            if shows_seen.insert(show) {
                if let Some(next) = self.next_episode(TitleId(show), profile).await? {
                    // Nothing left to watch (every episode is played, e.g. after "Mark watched"):
                    // `next_episode` then offers the first episode to start over, which is for the
                    // Play button, not for Continue watching.
                    let played: Option<bool> = sqlx::query_scalar(
                        "SELECT played FROM watch_state WHERE profile_id = $1 AND title_id = $2",
                    )
                    .bind(profile.0)
                    .bind(next.0)
                    .fetch_optional(self.pool)
                    .await?;
                    if played == Some(true) {
                        continue;
                    }
                    entries.push((next.0, show, at));
                }
            }
        }
        // how they've been watching each: plays in the last week, and at what local hours
        let roots: Vec<i64> = entries.iter().map(|e| e.1).collect();
        let habits: HashMap<i64, (i64, Vec<i32>)> = sqlx::query_as::<_, (i64, i64, Vec<i32>)>(
            "SELECT coalesce(sh.id, t.id),
                    count(*) FILTER (WHERE w.last_played > now() - interval '7 days'),
                    array_agg(extract(hour FROM w.last_played + make_interval(mins => $3))::int)
             FROM watch_state w JOIN titles t ON t.id = w.title_id
             LEFT JOIN titles se ON t.kind = 'episode' AND se.id = t.parent_id
             LEFT JOIN titles sh ON sh.id = se.parent_id
             WHERE w.profile_id = $1 AND w.last_played IS NOT NULL AND coalesce(sh.id, t.id) = ANY($2)
             GROUP BY 1",
        )
        .bind(profile.0)
        .bind(&roots)
        .bind(tz_offset.unwrap_or(0))
        .fetch_all(self.pool)
        .await?
        .into_iter()
        .map(|(id, week, hours)| (id, (week, hours)))
        .collect();
        let now = Utc::now();
        let now_part = tz_offset.map(|tz| {
            crate::discover::daypart((now + chrono::Duration::minutes(i64::from(tz))).hour())
        });
        let score = |e: &(i64, i64, DateTime<Utc>)| {
            let (week, hours) = habits.get(&e.1).cloned().unwrap_or_default();
            let share = now_part.map_or(0.0, |p| {
                let n = hours.len().max(1) as f32;
                hours
                    .iter()
                    .filter(|h| crate::discover::daypart(h.rem_euclid(24) as u32) == p)
                    .count() as f32
                    / n
            });
            resume_score((now - e.2).num_minutes() as f32 / 60.0, week, share)
        };
        entries.sort_by(|a, b| score(b).total_cmp(&score(a)).then(b.2.cmp(&a.2)));
        entries.truncate(20);
        let ids: Vec<i64> = entries.iter().map(|e| e.0).collect();
        let mut continue_items = self.cards(&ids, profile).await?;
        self.add_resume_frames(&mut continue_items, profile).await?;

        let hero = match continue_items.first() {
            Some(Card::Episode(e)) => {
                let show = self
                    .title_cards(&[e.show_id.parse().unwrap_or(0)], profile)
                    .await?
                    .into_iter()
                    .next();
                let logo = match &show {
                    Some(c) => self.logo_of(&c.id).await,
                    None => None,
                };
                show.map(|card| Hero {
                    logo,
                    label: if card.badge == Some(Badge::NewEpisode) {
                        "New episode".into()
                    } else {
                        "Continue watching".into()
                    },
                    overview: None,
                    next: Some((**e).clone()),
                    card,
                })
            }
            Some(Card::Title(t)) => Some(Hero {
                logo: self.logo_of(&t.id).await,
                card: t.clone(),
                overview: None,
                label: "Continue watching".into(),
                next: None,
            }),
            None => None,
        };

        let mut rows = Vec::new();
        if !continue_items.is_empty() {
            rows.push(Row {
                id: "continue".into(),
                title: "Continue watching".into(),
                style: "landscape".into(),
                items: continue_items,
            });
        }
        rows.extend(self.watchlist_row(profile).await?);
        rows.extend(self.collection_rows(profile).await?);
        let libs: Vec<(i64, String)> = sqlx::query_as("SELECT id, name FROM libraries ORDER BY id")
            .fetch_all(self.pool)
            .await?;
        let mut recent_hero: Option<i64> = None;
        let playable = self.playable();
        for (lib, name) in libs.into_iter().filter(|(id, _)| self.lib_ok(*id)) {
            // Home is the first thing anyone sees: only titles with a poster (a real one or a
            // generated one) go on it. Titles still waiting for art stay in their library.
            let ids: Vec<i64> = sqlx::query_scalar(&format!(
                "SELECT t.id FROM titles t WHERE t.library_id = $1 AND t.kind IN ('movie', 'show') AND {playable}{}
                   AND coalesce(t.metadata->>'poster', '') <> ''
                 ORDER BY t.added_at DESC, t.id DESC LIMIT 24",
                self.rating_sql()
            ))
            .bind(lib)
            .fetch_all(self.pool)
            .await?;
            if ids.is_empty() {
                continue;
            }
            // The billboard needs a real backdrop and a real poster; the newest such title.
            if recent_hero.is_none() {
                recent_hero = sqlx::query_scalar(
                    "SELECT id FROM titles WHERE id = ANY($1) AND coalesce(metadata->>'backdrop', '') <> ''
                       AND coalesce(metadata->>'posterGenerated', 'false') <> 'true' ORDER BY added_at DESC, id DESC LIMIT 1",
                )
                .bind(&ids)
                .fetch_optional(self.pool)
                .await?;
            }
            let items = self.cards(&ids, profile).await?;
            rows.push(Row {
                id: format!("recently-added:{lib}"),
                title: format!("Recently added in {name}"),
                style: "poster".into(),
                items,
            });
        }
        let hero = match (hero, recent_hero) {
            (Some(h), _) => Some(h),
            (None, Some(id)) => {
                let d = self.detail(TitleId(id), profile).await?;
                Some(Hero {
                    label: "Recently added".into(),
                    overview: d.overview,
                    next: d.next,
                    logo: d.logo,
                    card: d.card,
                })
            }
            (None, None) => None,
        };
        let hero = match hero {
            Some(mut h) if h.overview.is_none() => {
                h.overview = sqlx::query_scalar::<_, Option<String>>(
                    "SELECT overview FROM titles WHERE id = $1",
                )
                .bind(h.card.id.parse::<i64>().unwrap_or(0))
                .fetch_optional(self.pool)
                .await?
                .flatten()
                .and_then(|o| tachyon_media::richtext::describe_plain(&o));
                Some(h)
            }
            other => other,
        };
        Ok(Home {
            hero,
            rows,
            charts: vec![],
            about: Default::default(),
            moods: None,
            band: None,
        })
    }

    pub async fn status(&self) -> Result<ServerStatus, ApiError> {
        let (files, bytes): (i64, i64) = sqlx::query_as(
            "SELECT count(*), coalesce(sum(size), 0)::bigint FROM files WHERE state = 'available'",
        )
        .fetch_one(self.pool)
        .await?;
        let sources: Vec<(String, String, Option<i32>)> =
            sqlx::query_as("SELECT name, health, latency_p50_ms FROM sources ORDER BY id")
                .fetch_all(self.pool)
                .await?;
        let indexed = self.hooks.indexed();
        Ok(ServerStatus {
            version: env!("CARGO_PKG_VERSION").into(),
            indexed_files: indexed.map(|i| i.0),
            total_files: files,
            indexed_bytes: indexed.map(|i| i.1),
            total_bytes: bytes,
            sources: sources
                .into_iter()
                .map(|(name, health, latency)| SourceStatus {
                    name,
                    online: health != "down",
                    latency_ms: latency,
                })
                .collect(),
            cast_app_id: None,
            median_start_ms: self.hooks.median_start_ms(),
            metadata_done: self.hooks.metadata_progress().map(|p| p.0),
            metadata_total: self.hooks.metadata_progress().map(|p| p.1),
        })
    }

    // ---- playback ---------------------------------------------------------------------

    /// A movie or episode to play for any title id.
    pub async fn playable_target(
        &self,
        id: TitleId,
        profile: ProfileId,
    ) -> Result<Option<TitleId>, ApiError> {
        self.check_title(id).await?;
        let kind: Option<String> = sqlx::query_scalar("SELECT kind FROM titles WHERE id = $1")
            .bind(id.0)
            .fetch_optional(self.pool)
            .await?;
        match kind.as_deref() {
            None => Err(ApiError::not_found("no such title")),
            Some("movie") | Some("episode") => Ok(Some(id)),
            Some(_) => self.next_episode(id, profile).await,
        }
    }

    /// The episode after `id` in its show, for autoplay.
    async fn following(&self, id: TitleId) -> Result<Option<i64>, ApiError> {
        Ok(sqlx::query_scalar(
            "WITH me AS (SELECT e.id, se.parent_id AS show, se.season_number AS s, e.episode_number AS n
                         FROM titles e JOIN titles se ON se.id = e.parent_id WHERE e.id = $1 AND e.kind = 'episode')
             SELECT e.id FROM me, titles se JOIN titles e ON e.parent_id = se.id
             WHERE se.parent_id = me.show AND se.season_number > 0
               AND (se.season_number, e.episode_number) > (me.s, me.n)
               AND EXISTS (SELECT 1 FROM files f WHERE f.title_id = e.id AND f.state = 'available') AND NOT e.lang_hidden
             ORDER BY se.season_number, e.episode_number LIMIT 1",
        )
        .bind(id.0)
        .fetch_optional(self.pool)
        .await?)
    }

    /// What to tell the viewer when the episode after `cur` isn't the next one in numbering
    /// (an episode or a whole season isn't in the library) or starts a new season.
    async fn skip_note(
        &self,
        cur: TitleId,
        next: &EpisodeCard,
    ) -> Result<Option<String>, ApiError> {
        let row: Option<(Option<i32>, Option<i32>)> = sqlx::query_as(
            "SELECT se.season_number, e.episode_number FROM titles e JOIN titles se ON se.id = e.parent_id
             WHERE e.id = $1 AND e.kind = 'episode'",
        )
        .bind(cur.0)
        .fetch_optional(self.pool)
        .await?;
        Ok(match (row, next.season_number, next.episode_number) {
            (Some((Some(cs), Some(ce))), Some(ns), Some(ne)) => {
                skip_text(cs, ce, ns, ne, &next.code)
            }
            _ => None,
        })
    }

    /// Up to `n` playable episodes after `id` in watch order.
    pub async fn following_n(&self, id: TitleId, n: i64) -> Result<Vec<i64>, ApiError> {
        Ok(sqlx::query_scalar(
            "WITH me AS (SELECT se.parent_id AS show, se.season_number AS s, e.episode_number AS n
                         FROM titles e JOIN titles se ON se.id = e.parent_id WHERE e.id = $1 AND e.kind = 'episode')
             SELECT e.id FROM me, titles se JOIN titles e ON e.parent_id = se.id
             WHERE se.parent_id = me.show AND se.season_number > 0
               AND (se.season_number, e.episode_number) > (me.s, me.n)
               AND EXISTS (SELECT 1 FROM files f WHERE f.title_id = e.id AND f.state = 'available') AND NOT e.lang_hidden
             ORDER BY se.season_number, e.episode_number LIMIT $2",
        )
        .bind(id.0)
        .bind(n)
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn play_session(
        &self,
        target: TitleId,
        profile: ProfileId,
        token: &str,
        session_id: &str,
        req: Option<tachyon_playback::PlayRequest>,
    ) -> Result<PlaySession, ApiError> {
        use tachyon_playback::Method;
        let mut versions = tachyon_catalog::versions(self.pool, &[target.0])
            .await?
            .remove(&target.0)
            .unwrap_or_default();
        // "More ways to watch": a remote copy hidden behind a local one can still be asked for by id.
        if let Some(id) = req
            .as_ref()
            .and_then(|r| r.file_id)
            .filter(|id| !versions.iter().any(|v| v.file_id == *id))
        {
            if let Some(h) = tachyon_catalog::versions_with_hidden(self.pool, &[target.0])
                .await?
                .remove(&target.0)
                .and_then(|l| l.into_iter().find(|v| v.file_id == id))
            {
                versions.push(h);
            }
        }
        let every_version = versions.clone();
        // A version on a friend's server needs the server to answer and a free stream slot; when it
        // does not, the next version is played (unless that exact one was asked for).
        let mut friend_server: Option<String> = None;
        let chosen = loop {
            let c = self
                .choose_version(&versions, req.as_ref(), profile, target)
                .await?
                .clone();
            if !c.on_friend {
                break c;
            }
            match self.friend_slot(&c, session_id).await {
                Ok(name) => {
                    friend_server = Some(name);
                    break c;
                }
                Err(e) => {
                    let asked = req.as_ref().and_then(|r| r.file_id) == Some(c.file_id);
                    tracing::info!(
                        file = c.file_id,
                        "not playing from a friend's server: {}",
                        e.message
                    );
                    versions.retain(|v| v.file_id != c.file_id);
                    if asked || versions.is_empty() {
                        return Err(e);
                    }
                }
            }
        };
        let chosen = &chosen;
        let file = &BestFile {
            title_id: target.0,
            file_id: chosen.file_id,
            path: chosen.path.clone(),
            source: chosen.source.clone(),
            duration_ms: chosen.duration_ms,
            container: chosen.container.clone(),
        };
        let mut cards = self.cards(&[target.0], profile).await?;
        let title = cards
            .pop()
            .ok_or_else(|| ApiError::not_found("no such title"))?;
        let (position, played) = match &title {
            Card::Episode(e) => (e.position_ms.unwrap_or(0), e.watched),
            Card::Title(_) => {
                let w: Option<(i64, bool)> = sqlx::query_as("SELECT position_ms, played FROM watch_state WHERE profile_id = $1 AND title_id = $2")
                    .bind(profile.0)
                    .bind(target.0)
                    .fetch_optional(self.pool)
                    .await?;
                w.unwrap_or((0, false))
            }
        };
        let mut duration = file.duration_ms;
        let mut container_name = file.container.clone();
        let mut start_ms = if played || duration.is_some_and(|d| position > d - 30_000) {
            0
        } else {
            position.max(0)
        };
        if let Some(s) = req.as_ref().and_then(|r| r.start_ms) {
            start_ms = s.max(0);
        }
        let playback = self.hooks.playback();
        let mut streams = self.track_rows(file.file_id).await?;
        // Not probed yet: look at the file now, and keep the result for next time
        if streams.is_empty() && req.as_ref().is_some_and(|r| r.profile.is_some()) {
            if let Some(pb) = &playback {
                // the folder listing (subtitle files) is a round trip of its own: alongside the probe
                {
                    let (pb, source, path) = (pb.clone(), file.source.clone(), file.path.clone());
                    tokio::spawn(async move { pb.warm_sidecars(&source, &path).await });
                }
                match pb.probe(&file.source, &file.path).await {
                    Ok(p) => {
                        let infos: Vec<tachyon_catalog::StreamInfo> =
                            p.streams.iter().map(probed_to_info).collect();
                        let dur = p.duration_ms.unwrap_or(duration.unwrap_or(0));
                        match tachyon_catalog::Catalog::from_pool(self.pool.clone())
                            .record_probe(
                                tachyon_catalog::FileId(file.file_id),
                                dur,
                                &p.container,
                                &infos,
                            )
                            .await
                        {
                            Ok(()) => {
                                let _ = tachyon_catalog::Catalog::from_pool(self.pool.clone())
                                    .record_chapters(
                                        tachyon_catalog::FileId(file.file_id),
                                        &crate::chapter_rows(&p),
                                    )
                                    .await;
                                duration = Some(dur).filter(|d| *d > 0).or(duration);
                                container_name = Some(p.container.clone());
                                streams = self.track_rows(file.file_id).await?;
                            }
                            Err(e) => {
                                tracing::warn!(file = file.file_id, "storing probe failed: {e}")
                            }
                        }
                    }
                    Err(e) => {
                        tracing::warn!(path = %file.path, "probe failed: {e}");
                        // The source no longer has this file (a debrid copy that was removed or
                        // moved): stop offering it, and play another copy if there is one.
                        let msg = e.to_string();
                        if msg.contains("404") || msg.contains("not found") {
                            sqlx::query("UPDATE files SET state = 'missing' WHERE id = $1")
                                .bind(file.file_id)
                                .execute(self.pool)
                                .await?;
                            tracing::warn!(source = %file.source, path = %file.path, "file is gone from its source; marked missing");
                            // Another copy (a remote one that a missing local copy was hiding, too)?
                            let others = tachyon_catalog::versions(self.pool, &[target.0])
                                .await?
                                .remove(&target.0)
                                .map_or(0, |l| l.len());
                            if others > 0 {
                                // a request for the file that is gone must not stick
                                let req = req.map(|mut r| {
                                    r.file_id = None;
                                    r
                                });
                                return Box::pin(
                                    self.play_session(target, profile, token, session_id, req),
                                )
                                .await;
                            }
                            return Err(ApiError::not_found(&format!(
                                "This file is no longer on {}. The next scan of that source will pick up where it went.",
                                file.source
                            )));
                        }
                    }
                }
            }
        }
        let video = streams.iter().find(|s| s.1 == "video").map(|s| VideoInfo {
            codec: s.2.clone().unwrap_or_default(),
            width: s.5,
            height: s.6,
            bitrate_kbps: s.4.map(|b| b / 1000),
        });
        let tracks: Vec<Track> = streams
            .iter()
            .map(|s| Track {
                index: s.0,
                kind: s.1.clone(),
                codec: s.2.clone().unwrap_or_default(),
                language: s.3.clone(),
                title: None,
                default: s.7,
                generated: None,
                state: None,
            })
            .collect();
        let ext = file
            .path
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let (container, mime) = match container_name.as_deref().unwrap_or(&ext) {
            "mkv" | "matroska" | "webm" => (
                "mkv",
                if ext == "webm" {
                    "video/webm"
                } else {
                    "video/x-matroska"
                },
            ),
            "mp4" | "m4v" | "mov" => ("mp4", "video/mp4"),
            _ => ("other", "application/octet-stream"),
        };
        let ready = self.hooks.is_ready(&file.source, &file.path);
        let next = match self.following(target).await? {
            Some(n) => self.episode_card(TitleId(n), profile).await?,
            None => None,
        };
        let next = match next {
            Some(mut n) => {
                n.note = self.skip_note(target, &n).await?;
                Some(n)
            }
            None => None,
        };
        let direct_url = self.hooks.stream_url(
            &file.source,
            &file.path,
            &self.tokens.issue_file_for(
                token,
                &file.source,
                &file.path,
                chrono::Utc::now().timestamp(),
            ),
        );
        let mut out = PlaySession {
            id: session_id.to_owned(),
            title,
            url: direct_url,
            mime: mime.into(),
            container: container.into(),
            start_ms,
            duration_ms: duration,
            ready,
            tracks,
            video,
            source_label: match &friend_server {
                Some(name) => format!("Playing from {name}"),
                None => format!(
                    "{} · {}",
                    file.source,
                    if ready { "indexed" } else { "cold" }
                ),
            },
            file_id: file.file_id.to_string(),
            versions: if every_version.len() > 1 {
                VersionDto::list(&every_version)
            } else {
                Vec::new()
            },
            next,
            method: "direct".into(),
            hls_url: None,
            reasons: vec![],
            note: None,
            subtitles: vec![],
            markers: self.markers_of(target, file.duration_ms).await?,
            trickplay: self.trickplay_of(target).await?,
            chapters: Vec::new(),
            loudness: None,
            quality: None,
        };
        let loud: Option<(Option<f32>, Option<f32>)> = sqlx::query_as(
            "SELECT integrated_lufs, true_peak_db FROM file_loudness WHERE file_id = $1",
        )
        .bind(file.file_id)
        .fetch_optional(self.pool)
        .await?;
        if let Some((Some(i), Some(p))) = loud {
            out.loudness = Some(LoudnessDto::after_gain(i as f64, p as f64, 0.0));
        }
        out.chapters = sqlx::query_as::<_, (i64, i64, Option<String>)>(
            "SELECT start_ms, end_ms, title FROM file_chapters WHERE file_id = $1 ORDER BY idx",
        )
        .bind(file.file_id)
        .fetch_all(self.pool)
        .await?
        .into_iter()
        .map(|(start_ms, end_ms, title)| ChapterDto {
            start_ms,
            end_ms,
            title,
        })
        .collect();
        out.markers = crate::dto::merge_markers(
            out.markers,
            crate::dto::markers_from_chapters(&out.chapters),
        )
        .and_then(|m| m.sane_for(file.duration_ms));
        // Files probed before chapters were recorded: read them once, in the background.
        if out.chapters.is_empty() {
            if let Some(pb) = playback.clone() {
                let checked: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM chapter_checks WHERE file_id = $1)",
                )
                .bind(file.file_id)
                .fetch_one(self.pool)
                .await?;
                if !checked {
                    let (pool, fid, source, path) = (
                        self.pool.clone(),
                        file.file_id,
                        file.source.clone(),
                        file.path.clone(),
                    );
                    tokio::spawn(async move {
                        if let Ok(p) = pb.probe(&source, &path).await {
                            let _ = tachyon_catalog::Catalog::from_pool(pool)
                                .record_chapters(
                                    tachyon_catalog::FileId(fid),
                                    &crate::chapter_rows(&p),
                                )
                                .await;
                        }
                    });
                }
            }
        }
        let Some(pb) = playback else {
            if req.as_ref().is_some_and(|r| r.profile.is_some()) {
                out.reasons.push(
                    "transcoding is not set up on this server, so the file is sent as it is".into(),
                );
            }
            return Ok(out);
        };
        // Describe the file to the decision engine
        let info = media_info(
            container_name.as_deref().unwrap_or(&ext),
            duration,
            &streams,
        );
        // MKV rarely records bitrates: the file's size over its length is the real figure, and it
        // is what the HLS master playlist states (8 Mbit/s was made up before, for a 70 Mbit/s film).
        let mut info = info;
        if info.bitrate_kbps.is_none() && info.video.as_ref().and_then(|v| v.bitrate_kbps).is_none()
        {
            if let (Some(ms), size) = (chosen.duration_ms.filter(|d| *d > 0), chosen.size) {
                if size > 0 {
                    info.bitrate_kbps = Some(size * 8 / ms);
                }
            }
        }
        let mut request = req.unwrap_or_default();
        // No track asked for: the server's audio language when the default isn't in it and another
        // track is (a German-default release with an English track).
        if request.audio_index.is_none() && info.audio.len() > 1 {
            let wanted = crate::languages::audio_language_names(self.pool)
                .await
                .unwrap_or_default();
            request.audio_index = info.preferred_audio(&wanted);
            // the players show the track that plays as the default one
            if let Some(i) = request.audio_index {
                for t in out.tracks.iter_mut().filter(|t| t.kind == "audio") {
                    t.default = t.index == i;
                }
            }
        }
        let client_containers: Option<Vec<String>> =
            request.profile.as_ref().map(|p| p.containers.clone());
        // A friend's file the device can't play as it is: let the friend's server convert it (less of
        // your bandwidth than reading the whole file), and fall back to converting here if it can't.
        if let (Some(name), Some(f), Some(profile)) =
            (&friend_server, &self.friends, request.profile.as_ref())
        {
            let wanted = f
                .options()
                .await
                .is_ok_and(|o| o.transcode == tachyon_plexfriends::Transcode::Auto);
            if wanted
                && tachyon_playback::decide(&info, profile, &tachyon_playback::Selection::default())
                    .method
                    != Method::Direct
            {
                let params = tachyon_plexfriends::TranscodeParams {
                    offset_ms: start_ms,
                    max_kbps: profile.max_bitrate_kbps,
                    max_height: profile.max_height.map(i64::from),
                    direct_play: false,
                    direct_stream: true,
                };
                match self
                    .friend_transcode(f, file.file_id, session_id, &params)
                    .await
                {
                    Ok(url) => {
                        out.url = url.clone();
                        out.hls_url = Some(url);
                        out.mime = "application/vnd.apple.mpegurl".into();
                        out.container = "other".into();
                        out.method = "transcode".into();
                        out.reasons = vec![format!("{name} converts this for your device")];
                        out.note = Some(format!("{name} is converting this for your device."));
                        return Ok(out);
                    }
                    Err(e) => {
                        tracing::info!(server = %name, "friend transcode: {e}");
                        out.reasons.push(format!(
                            "{name} could not convert this ({e}), so Tachyon does"
                        ));
                    }
                }
            }
        }
        let (described, asked) = (info.clone(), request.profile.clone());
        let started = pb
            .start(tachyon_playback::StartRequest {
                id: session_id.to_owned(),
                source: file.source.clone(),
                path: file.path.clone(),
                media: info,
                request,
                start_ms,
                loudness_lufs: out.loudness.as_ref().map(|l| l.integrated_lufs),
            })
            .await;
        let started = match started {
            Ok(s) => s,
            Err(tachyon_playback::StartError::Busy(n)) => {
                return Err(ApiError::unavailable(&format!(
                    "{n} transcodes are already running; try again shortly"
                )))
            }
            Err(e) => {
                tracing::warn!("playback session: {e}");
                // Sending the file as it is only helps a client that can open it.
                if let Some(cs) = client_containers.as_ref() {
                    if !cs.iter().any(|c| c == container) {
                        return Err(ApiError::unavailable(&format!("This file can't be played here: the server couldn't prepare a stream ({e}) and this device can't open {container} files directly.")));
                    }
                }
                out.reasons.push(format!(
                    "could not prepare a stream ({e}), so the file is sent as it is"
                ));
                return Ok(out);
            }
        };
        out.subtitles = started
            .subtitles
            .iter()
            .map(|s| SubtitleDto {
                index: s.index,
                language: s.language.clone(),
                title: s.title.clone(),
                codec: s.codec.clone(),
                url: format!("/api/v1/subtitles/{session_id}/{}.vtt", s.index),
                external: s.external,
                forced: s.forced,
                default: s.default,
                generated: None,
                state: None,
            })
            .collect();
        out.quality = Some(QualityDto::from(&started.quality));
        // The server turned converted audio up (quiet Blu-ray mixes): the loudness the player is
        // told is what comes out, so it does not turn it up (or down) a second time.
        if started.audio_gain_db > 0.0 {
            out.loudness = out.loudness.take().map(|l| {
                LoudnessDto::after_gain(
                    l.integrated_lufs,
                    l.true_peak_db,
                    started.audio_gain_db as f64,
                )
            });
        }
        out.reasons = started.decision.reasons.clone();
        out.note = tachyon_playback::conversion_note(&described, asked.as_ref(), &started.decision);
        out.method = match started.decision.method {
            Method::Direct => "direct",
            Method::Remux => "remux",
            Method::Transcode => "transcode",
        }
        .into();
        if started.decision.method != Method::Direct {
            let hls = format!("/api/v1/hls/{session_id}/master.m3u8");
            out.url = hls.clone();
            out.hls_url = Some(hls);
            out.mime = "application/vnd.apple.mpegurl".into();
            out.container = "other".into();
        }
        Ok(out)
    }

    /// Takes a stream slot on the friend's server a version lives on, after checking it answers.
    /// Returns the server's name.
    async fn friend_slot(
        &self,
        v: &tachyon_catalog::Version,
        session_id: &str,
    ) -> Result<String, ApiError> {
        let f = self.friends.as_ref().ok_or_else(|| {
            ApiError::unavailable("streaming from friends' Plex servers is not set up")
        })?;
        let server = f
            .server_of_source(&v.source)
            .await
            .map_err(crate::plexfriends::friend_err)?
            .ok_or_else(|| ApiError::not_found("that friend's server is no longer known"))?;
        f.reachable(&server.machine_id)
            .await
            .map_err(crate::plexfriends::friend_err)?;
        f.reserve(&server.machine_id, session_id)
            .await
            .map_err(crate::plexfriends::friend_err)?;
        Ok(server.name)
    }

    async fn friend_transcode(
        &self,
        f: &tachyon_plexfriends::PlexFriends,
        file_id: i64,
        session_id: &str,
        params: &tachyon_plexfriends::TranscodeParams,
    ) -> Result<String, String> {
        let (machine, rating_key) = f
            .item_of_file(file_id)
            .await
            .map_err(|e| e.to_string())?
            .ok_or("this file is not one of its imported items")?;
        f.start_hls(&machine, &rating_key, session_id, params)
            .await
            .map_err(|e| e.to_string())
    }

    /// The version to play: the one asked for (`fileId`), else healthy source, then one the
    /// client's profile direct-plays, then score, then size.
    pub(crate) async fn choose_version<'v>(
        &self,
        all: &'v [tachyon_catalog::Version],
        req: Option<&tachyon_playback::PlayRequest>,
        who: ProfileId,
        title: TitleId,
    ) -> Result<&'v tachyon_catalog::Version, ApiError> {
        if all.is_empty() {
            return Err(ApiError::not_found("no available file"));
        }
        let edition_of = |v: &tachyon_catalog::Version| v.edition.clone().unwrap_or_default();
        let several_editions = all.iter().any(|v| edition_of(v) != edition_of(&all[0]));
        if let Some(id) = req.and_then(|r| r.file_id) {
            let v = all
                .iter()
                .find(|v| v.file_id == id)
                .ok_or_else(|| ApiError::not_found("no such version of this title"))?;
            // Remember the edition for next time (only meaningful when there is a choice).
            if several_editions {
                sqlx::query(
                    "INSERT INTO profile_editions (profile_id, title_id, edition) VALUES ($1, $2, $3)
                     ON CONFLICT (profile_id, title_id) DO UPDATE SET edition = $3, chosen_at = now()",
                )
                .bind(who.0)
                .bind(title.0)
                .bind(edition_of(v))
                .execute(self.pool)
                .await?;
            }
            return Ok(v);
        }
        // The profile's remembered edition, when this title still has it.
        let mut pool_of: Vec<&tachyon_catalog::Version> = all.iter().collect();
        if several_editions {
            let pref: Option<String> = sqlx::query_scalar(
                "SELECT edition FROM profile_editions WHERE profile_id = $1 AND title_id = $2",
            )
            .bind(who.0)
            .bind(title.0)
            .fetch_optional(self.pool)
            .await?;
            if let Some(e) = pref {
                let same: Vec<&tachyon_catalog::Version> =
                    all.iter().filter(|v| edition_of(v) == e).collect();
                // ...unless every copy of it is on a source that is down.
                if same.iter().any(|v| !v.source_down) {
                    pool_of = same;
                }
            }
        }
        let owned: Vec<tachyon_catalog::Version> = pool_of.iter().map(|v| (*v).clone()).collect();
        let versions = &owned[..];
        let profile = req.and_then(|r| r.profile.as_ref());
        let mut direct: HashMap<i64, bool> = HashMap::new();
        if let (Some(profile), true) = (profile, versions.len() > 1) {
            let mut methods: Vec<(i64, i32, Option<tachyon_playback::Method>)> = Vec::new();
            for v in versions {
                let streams = self.track_rows(v.file_id).await?;
                // not probed yet: nothing known against it
                let method = (!streams.is_empty()).then(|| {
                    let ext = v.path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                    let info = media_info(
                        v.container.as_deref().unwrap_or(&ext),
                        v.duration_ms,
                        &streams,
                    );
                    tachyon_playback::decide(
                        &info,
                        profile,
                        &tachyon_playback::Selection::default(),
                    )
                    .method
                });
                methods.push((v.file_id, v.score, method));
            }
            direct = as_is_flags(&methods);
        }
        // A limit the app sent (older apps send none, and nothing changes for them).
        let (cap_kbps, cap_height) =
            profile.map_or((None, None), |p| (p.max_bitrate_kbps, p.max_height));
        // A copy the source it lives on cannot deliver in real time (measured) counts as not
        // fitting, like one over the client's limit: another copy it can carry wins, and with
        // none the best copy plays as before.
        let carried = self.source_carries(versions);
        let picked = tachyon_catalog::pick_within(
            versions,
            |v| direct.get(&v.file_id).copied().unwrap_or(true),
            |v| {
                tachyon_catalog::within_limits(v, cap_kbps, cap_height)
                    && carried.get(&v.file_id).copied().unwrap_or(true)
            },
        )
        .expect("not empty");
        Ok(all
            .iter()
            .find(|v| v.file_id == picked.file_id)
            .expect("picked from these"))
    }

    /// Which copies the source they live on can carry (file id -> carries). Only when there is
    /// a choice, and only for sources with a measured speed; the answer for a copy is kept for as
    /// long as the source's own numbers say (see [`tachyon_playback::source_fit::Memo`]), so the pick does not move around.
    fn source_carries(&self, versions: &[tachyon_catalog::Version]) -> HashMap<i64, bool> {
        use tachyon_playback::source_fit;
        static MEMO: std::sync::OnceLock<std::sync::Mutex<source_fit::Memo>> =
            std::sync::OnceLock::new();
        let mut out = HashMap::new();
        if versions.len() < 2 {
            return out;
        }
        let memo = MEMO.get_or_init(Default::default);
        let now = std::time::Instant::now();
        for v in versions {
            let stats = self.hooks.source_stats(&v.source);
            let verdict =
                memo.lock()
                    .unwrap()
                    .carries(&v.source, v.file_id, v.kbps, stats.as_ref(), now);
            if verdict.changed && !verdict.carries {
                tracing::info!(
                    source = %v.source, file_id = v.file_id, file_kbps = v.kbps, source_kbps = stats.map(|s| s.capacity_kbps()),
                    "this source cannot carry this copy in real time: a copy it can carry is preferred"
                );
            }
            out.insert(v.file_id, verdict.carries);
        }
        out
    }

    pub(crate) async fn track_rows(&self, file_id: i64) -> Result<Vec<TrackRow>, ApiError> {
        Ok(sqlx::query_as(
            // A file probed before the pixel format was recorded: its name says when it is 10-bit.
            "SELECT idx, kind, codec, language, bitrate, width, height, is_default, channels, hdr,
                    COALESCE(pix_fmt, CASE WHEN kind = 'video' AND codec = 'h264'
                        AND EXISTS (SELECT 1 FROM files f WHERE f.id = file_id AND f.path ~* '(\\mhi10p?\\M|\\m10[ ._-]?bit)')
                        THEN 'yuv420p10le' END)
             FROM streams WHERE file_id = $1 ORDER BY idx",
        )
        .bind(file_id)
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn set_watched_tree(
        &self,
        id: TitleId,
        profile: ProfileId,
        watched: bool,
    ) -> Result<(), ApiError> {
        self.check_title(id).await?;
        if !self.exists(id).await? {
            return Err(ApiError::not_found("no such title"));
        }
        const TREE: &str = "WITH RECURSIVE d AS (SELECT id, kind FROM titles WHERE id = $1
                            UNION ALL SELECT t.id, t.kind FROM titles t JOIN d ON t.parent_id = d.id)";
        let sql = if watched {
            format!(
                "{TREE}
                 INSERT INTO watch_state (profile_id, title_id, position_ms, played, play_count, last_played)
                 SELECT $2, id, 0, true, 1, now() FROM d WHERE kind IN ('movie', 'episode')
                 ON CONFLICT (profile_id, title_id) DO UPDATE SET position_ms = 0, played = true,
                     play_count = watch_state.play_count + CASE WHEN watch_state.played THEN 0 ELSE 1 END,
                     last_played = now(), updated_at = now()"
            )
        } else {
            format!("{TREE} DELETE FROM watch_state WHERE profile_id = $2 AND title_id IN (SELECT id FROM d)")
        };
        sqlx::query(&sql)
            .bind(id.0)
            .bind(profile.0)
            .execute(self.pool)
            .await?;
        Ok(())
    }
}

/// See [`Q::next_episode`]. Rows are in watch order.
pub(crate) type EpRow = (i64, Option<i64>, Option<bool>, Option<DateTime<Utc>>);

pub(crate) fn pick_next(eps: &[EpRow]) -> Option<i64> {
    // What the viewer did last decides, not any old half-watched episode: an episode left at 3
    // minutes in season 6 must not beat the one after the season 7 episode finished since.
    let latest = eps
        .iter()
        .enumerate()
        .filter(|(_, e)| e.2 == Some(true) || (e.2 == Some(false) && e.1.unwrap_or(0) > 0))
        .max_by_key(|(_, e)| e.3);
    if let Some((i, e)) = latest {
        if e.2 == Some(false) {
            return Some(e.0);
        }
        if let Some(n) = eps[i + 1..].iter().find(|e| e.2 != Some(true)) {
            return Some(n.0);
        }
    }
    eps.iter()
        .find(|e| e.2 != Some(true))
        .or(eps.first())
        .map(|e| e.0)
}

/// The line for going from season `cs` episode `ce` to `ns` `ne`: None when it is simply the
/// next episode of the same season.
pub(crate) fn skip_text(cs: i32, ce: i32, ns: i32, ne: i32, code: &str) -> Option<String> {
    if ns == cs {
        return match ne - ce - 1 {
            n if n <= 0 => None,
            1 => Some(format!(
                "Episode {} isn't available, so it was skipped. Now on {code}.",
                ce + 1
            )),
            _ => Some(format!(
                "Episodes {} to {} aren't available, so they were skipped. Now on {code}.",
                ce + 1,
                ne - 1
            )),
        };
    }
    let mut text = format!("Now on season {ns}");
    match ns - cs - 1 {
        0 => {}
        1 => text += &format!(" (season {} isn't available)", cs + 1),
        _ => text += &format!(" (seasons {} to {} aren't available)", cs + 1, ns - 1),
    }
    if ne > 1 {
        text += &format!(", starting at episode {ne} since earlier ones aren't available");
    }
    Some(text + ".")
}

/// Describes a probed file to the decision engine.
pub(crate) fn media_info(
    container: &str,
    duration_ms: Option<i64>,
    streams: &[TrackRow],
) -> tachyon_playback::media::MediaInfo {
    use tachyon_playback::media;
    let mut info = media::MediaInfo {
        container: tachyon_playback::profile::norm_container(container),
        duration_ms,
        ..Default::default()
    };
    for s in streams {
        let codec = s.2.clone().unwrap_or_default();
        match s.1.as_str() {
            "video" if info.video.is_none() => {
                info.video = Some(media::VideoStream {
                    index: s.0,
                    codec,
                    width: s.5,
                    height: s.6,
                    bitrate_kbps: s.4.map(|b| b / 1000),
                    hdr: s.9.clone(),
                    pix_fmt: s.10.clone(),
                })
            }
            "audio" => info.audio.push(media::AudioStream {
                index: s.0,
                codec,
                language: s.3.clone(),
                title: None,
                channels: s.8,
                bitrate_kbps: s.4.map(|b| b / 1000),
                default: s.7,
            }),
            "subtitle" => info.subs.push(media::SubStream {
                index: s.0,
                codec,
                language: s.3.clone(),
                title: None,
                default: s.7,
                forced: false,
            }),
            _ => {}
        }
    }
    info
}

pub fn probed_to_info(p: &tachyon_playback::probe::ProbedStream) -> tachyon_catalog::StreamInfo {
    use tachyon_catalog::StreamKind;
    tachyon_catalog::StreamInfo {
        idx: p.index,
        kind: match p.kind.as_str() {
            "video" => StreamKind::Video,
            "audio" => StreamKind::Audio,
            _ => StreamKind::Subtitle,
        },
        codec: Some(p.codec.clone()),
        language: p.language.clone(),
        channels: p.channels,
        bitrate: p.bitrate,
        width: p.width,
        height: p.height,
        hdr: p.hdr.clone(),
        is_default: p.default,
        pix_fmt: p.pix_fmt.clone(),
    }
}

/// Which versions count as "plays as it is" when the best one is picked. `versions` is
/// (file id, score, what the decision engine says for this client; None while the file has not
/// been probed).
///
/// A copy that plays as it is beats a better-scored one that has to be converted, and one nobody
/// has probed yet counts as playing as it is. A copy that only needs repackaging (its picture is
/// untouched; often just DTS or TrueHD sound turned into AC-3) counts the same as long as no
/// copy that plays as it is scores as high: before, it counted only while no other copy was
/// *known* to play as it is, so the choice changed by itself once a second copy had been probed
/// (a 27 Mbit/s Blu-ray remux was replaced by a 4 Mbit/s encode of the same episode in the middle of
/// an evening).
fn as_is_flags(versions: &[(i64, i32, Option<tachyon_playback::Method>)]) -> HashMap<i64, bool> {
    use tachyon_playback::Method;
    let best_as_is = versions
        .iter()
        .filter(|(_, _, m)| *m == Some(Method::Direct))
        .map(|(_, score, _)| *score)
        .max();
    versions
        .iter()
        .map(|(id, score, m)| {
            let ok = match m {
                None | Some(Method::Direct) => true,
                Some(Method::Remux) => best_as_is.is_none_or(|b| *score > b),
                Some(Method::Transcode) => false,
            };
            (*id, ok)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remux_is_not_passed_over_for_a_worse_copy_that_was_probed_later() {
        use tachyon_playback::Method::{Direct, Remux, Transcode};
        // the best copy only needs its DTS sound converted; a smaller encode plays as it is
        let best = (1, 512, Some(Remux));
        let encode_unprobed = (2, 464, None);
        let encode = (2, 464, Some(Direct));
        // before and after the second copy was probed: the same copy is picked
        for rows in [[best, encode_unprobed], [best, encode]] {
            let flags = as_is_flags(&rows);
            assert!(flags[&1] && flags[&2], "{rows:?}");
        }
        // a copy that plays as it is and scores as high still wins over a remux
        let flags = as_is_flags(&[(1, 464, Some(Remux)), (2, 464, Some(Direct))]);
        assert!(!flags[&1] && flags[&2]);
        // a transcode never counts
        let flags = as_is_flags(&[(1, 900, Some(Transcode)), (2, 100, Some(Direct))]);
        assert!(!flags[&1] && flags[&2]);
    }

    #[test]
    fn skips_and_new_seasons_are_told() {
        assert_eq!(skip_text(1, 5, 1, 6, "S1E6"), None);
        assert_eq!(
            skip_text(1, 5, 1, 7, "S1E7").as_deref(),
            Some("Episode 6 isn't available, so it was skipped. Now on S1E7.")
        );
        assert_eq!(
            skip_text(1, 5, 1, 9, "S1E9").as_deref(),
            Some("Episodes 6 to 8 aren't available, so they were skipped. Now on S1E9.")
        );
        assert_eq!(
            skip_text(1, 10, 2, 1, "S2E1").as_deref(),
            Some("Now on season 2.")
        );
        assert_eq!(
            skip_text(1, 10, 3, 3, "S3E3").as_deref(),
            Some("Now on season 3 (season 2 isn't available), starting at episode 3 since earlier ones aren't available.")
        );
    }
    use chrono::Duration;

    #[test]
    fn a_backdrop_focus_counts_only_for_the_backdrop_it_was_made_for() {
        use serde_json::json;
        let at = |m: serde_json::Value| art_for("Heat", &m).backdrop_focus;
        let f = at(
            json!({"backdrop": "/api/v1/art/aa", "backdropFocus": {"for": "/api/v1/art/aa", "x": 0.7, "y": 0.3}}),
        );
        assert_eq!(f.map(|f| (f.x, f.y)), Some((0.7, 0.3)));
        // the backdrop was replaced since
        assert!(at(json!({"backdrop": "/api/v1/art/bb", "backdropFocus": {"for": "/api/v1/art/aa", "x": 0.7, "y": 0.3}})).is_none());
        // looked at and nothing found; out of range; never looked at
        assert!(at(
            json!({"backdrop": "/api/v1/art/aa", "backdropFocus": {"for": "/api/v1/art/aa"}})
        )
        .is_none());
        assert!(at(json!({"backdrop": "/api/v1/art/aa", "backdropFocus": {"for": "/api/v1/art/aa", "x": 1.5, "y": 0.3}})).is_none());
        assert!(at(json!({"backdrop": "/api/v1/art/aa"})).is_none());
    }

    #[test]
    fn codes() {
        assert_eq!(episode_code(Some(2), Some(5), None), "S02 E05");
        assert_eq!(episode_code(None, Some(1092), Some(1092)), "E1092");
        assert_eq!(episode_code(Some(1), Some(3), Some(1092)), "S01 E03");
        assert_eq!(episode_code(Some(0), Some(3), None), "S00 E03");
    }

    #[test]
    fn numbers() {
        assert_eq!(thousands(1092), "1,092");
        assert_eq!(thousands(412880), "412,880");
        assert_eq!(compact(2_100_000), "2.1M");
        assert_eq!(compact(88_000), "88,000");
        assert_eq!(compact(412_880), "412k");
        assert_eq!(runtime(7_860_000), "2h 11m");
        assert_eq!(runtime(1_320_000), "22 min");
    }

    #[test]
    fn badges() {
        let now = Utc::now();
        let old = now - Duration::days(200);
        assert_eq!(
            badge_for(Kind::Show, old, Some(now - Duration::days(2)), None, now),
            Some(Badge::NewEpisode)
        );
        assert_eq!(
            badge_for(
                Kind::Show,
                now - Duration::days(3),
                Some(now - Duration::days(3)),
                None,
                now
            ),
            Some(Badge::NewSeries)
        );
        assert_eq!(
            badge_for(Kind::Show, old, Some(old), Some("Ended"), now),
            Some(Badge::BingeReady)
        );
        assert_eq!(
            badge_for(Kind::Show, old, Some(old), Some("Returning Series"), now),
            Some(Badge::Returning)
        );
        assert_eq!(badge_for(Kind::Movie, now, None, None, now), None);
    }

    #[test]
    fn next_episode_rules() {
        let t = |m: i64| Some(Utc::now() - Duration::minutes(m));
        // Nothing watched: the first.
        assert_eq!(
            pick_next(&[(1, None, None, None), (2, None, None, None)]),
            Some(1)
        );
        // 1 and 2 watched: 3.
        assert_eq!(
            pick_next(&[
                (1, Some(0), Some(true), t(30)),
                (2, Some(0), Some(true), t(5)),
                (3, None, None, None)
            ]),
            Some(3)
        );
        // In progress wins over next.
        assert_eq!(
            pick_next(&[
                (1, Some(0), Some(true), t(90)),
                (2, Some(600), Some(false), t(60)),
                (3, None, None, None)
            ]),
            Some(2)
        );
        // An old half-watched episode does not beat what was finished after it.
        assert_eq!(
            pick_next(&[
                (1, Some(0), Some(true), t(90)),
                (2, Some(600), Some(false), t(60)),
                (3, Some(0), Some(true), t(5)),
                (4, None, None, None)
            ]),
            Some(4)
        );
        // Rewatched an old one: continue after the most recent.
        assert_eq!(
            pick_next(&[
                (1, Some(0), Some(true), t(1)),
                (2, Some(0), Some(true), t(100)),
                (3, None, None, None)
            ]),
            Some(3)
        );
        // Everything watched: start over.
        assert_eq!(
            pick_next(&[
                (1, Some(0), Some(true), t(3)),
                (2, Some(0), Some(true), t(2))
            ]),
            Some(1)
        );
        assert_eq!(pick_next(&[]), None);
    }
}

/// How likely something in Continue watching is to be picked up now: recent beats old (log of
/// days), a show they're working through this week beats one they dipped into, and something
/// they usually watch at this time of day gets a nudge. Ties keep the most recent first.
pub fn resume_score(hours_since: f32, plays_this_week: i64, same_time_of_day: f32) -> f32 {
    -(1.0 + hours_since.max(0.0) / 24.0).ln()
        + 0.3 * (plays_this_week.min(8) as f32)
        + 0.8 * same_time_of_day
}

#[cfg(test)]
mod resume_tests {
    use super::resume_score;

    #[test]
    fn a_binge_and_the_usual_time_beat_a_slightly_more_recent_dip() {
        // a film left half-watched two hours ago vs a show watched five times this week, last
        // night, usually at this time of day
        assert!(resume_score(20.0, 5, 0.9) > resume_score(2.0, 1, 0.0));
        // but weeks-old stays below anything from today
        assert!(resume_score(24.0 * 30.0, 2, 0.5) < resume_score(3.0, 1, 0.0));
        // nothing else to go on: most recent first
        assert!(resume_score(1.0, 0, 0.0) > resume_score(5.0, 0, 0.0));
    }
}
