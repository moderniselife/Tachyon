//! Collections ("built-in Kometa"): smart collections whose JSON rules are evaluated in SQL,
//! manual collections, and TMDB collections. Pinned ones are rows on the home screen.
//!
//! Rules (`Rules`, all optional, all of them must hold):
//! `library`, `kind` (movie|show), `genres` (any), `yearMin`/`yearMax`, `ratingMin`/`ratingMax`,
//! `addedWithinDays`, `networks` (any network or studio), `keywords` (any, in keywords, genres,
//! name or overview), `status` (any TMDB status), `watched` (watched|unwatched|in-progress, per
//! profile), `titleRegex`, `tmdbCollection`, `sort` and `limit`.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;
use tachyon_catalog::ProfileId;

use crate::admin::AdminAuthed;
use crate::badges::{BadgeConfig, SETTING_KEY};
use crate::dto::{Art, Card, Page, Row, TitleCard};
use crate::queries::{Filter, PLAYABLE, Q};
use crate::{ApiError, ApiState, Authed};

/// Most titles a collection shows.
pub const MAX_ITEMS: i64 = 500;

fn lenient_i64<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    Ok(match Option::<Value>::deserialize(d)? {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) if !s.trim().is_empty() => s.trim().parse().ok(),
        _ => None,
    })
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Rules {
    #[serde(
        deserialize_with = "lenient_i64",
        skip_serializing_if = "Option::is_none"
    )]
    pub library: Option<i64>,
    /// `movie` or `show`; both when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub genres: Vec<String>,
    pub year_min: Option<i32>,
    pub year_max: Option<i32>,
    pub rating_min: Option<f64>,
    pub rating_max: Option<f64>,
    pub added_within_days: Option<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub networks: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub status: Vec<String>,
    /// `watched`, `unwatched` or `in-progress`, for the profile looking.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watched: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_regex: Option<String>,
    /// Name of a TMDB collection (`metadata.collection`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tmdb_collection: Option<String>,
    /// `added` (default), `title`, `year`, `year-asc`, `rating` or `random` (changes daily).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<String>,
    pub limit: Option<i64>,
}

pub const SORTS: [&str; 6] = ["added", "title", "year", "year-asc", "rating", "random"];

impl Rules {
    pub fn validate(&self) -> Result<(), String> {
        if !matches!(
            self.kind.as_deref(),
            None | Some("movie") | Some("show") | Some("")
        ) {
            return Err("kind must be movie or show".into());
        }
        if !matches!(
            self.watched.as_deref(),
            None | Some("") | Some("watched") | Some("unwatched") | Some("in-progress")
        ) {
            return Err("watched must be watched, unwatched or in-progress".into());
        }
        if let Some(s) = self.sort.as_deref().filter(|s| !s.is_empty()) {
            if !SORTS.contains(&s) {
                return Err(format!("sort must be one of {}", SORTS.join(", ")));
            }
        }
        if self.limit.is_some_and(|l| !(1..=MAX_ITEMS).contains(&l)) {
            return Err(format!("limit must be between 1 and {MAX_ITEMS}"));
        }
        if self
            .added_within_days
            .is_some_and(|d| !(0..=36_500).contains(&d))
        {
            return Err("addedWithinDays must be between 0 and 36500".into());
        }
        if let (Some(a), Some(b)) = (self.year_min, self.year_max) {
            if a > b {
                return Err("yearMin is after yearMax".into());
            }
        }
        if let (Some(a), Some(b)) = (self.rating_min, self.rating_max) {
            if a > b {
                return Err("ratingMin is above ratingMax".into());
            }
        }
        if self.title_regex.as_deref().is_some_and(|r| r.len() > 200) {
            return Err("titleRegex is too long (200 characters at most)".into());
        }
        let list_ok = |l: &[String]| l.len() <= 50 && l.iter().all(|s| s.len() <= 100);
        if !(list_ok(&self.genres)
            && list_ok(&self.networks)
            && list_ok(&self.keywords)
            && list_ok(&self.status))
        {
            return Err("lists hold at most 50 entries of 100 characters".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
enum Arg {
    Texts(Vec<String>),
    Text(String),
    Int(i64),
    Float(f64),
}

struct Where {
    conds: String,
    args: Vec<Arg>,
}

impl Where {
    /// `$1` is the allowed libraries, `$2` the profile; extra arguments start at `$3`.
    fn arg(&mut self, a: Arg) -> String {
        self.args.push(a);
        format!("${}", self.args.len() + 2)
    }

    fn and(&mut self, c: &str) {
        self.conds.push_str(" AND ");
        self.conds.push_str(c);
    }
}

fn json_array(key: &str) -> String {
    format!("(CASE WHEN jsonb_typeof(t.metadata->'{key}') = 'array' THEN t.metadata->'{key}' ELSE '[]'::jsonb END)")
}

const RATING: &str = "(CASE WHEN jsonb_typeof(t.metadata->'rating') = 'number' THEN (t.metadata->>'rating')::float8 END)";

fn lower_all(v: &[String]) -> Vec<String> {
    v.iter()
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

fn order_sql(sort: &str) -> String {
    match sort {
        "title" => "t.sort_name, t.id".into(),
        "year" => "t.year DESC NULLS LAST, t.sort_name, t.id".into(),
        "year-asc" => "t.year ASC NULLS LAST, t.sort_name, t.id".into(),
        "rating" => format!("{RATING} DESC NULLS LAST, t.sort_name, t.id"),
        "random" => "md5(t.id::text || to_char(current_date, 'YYYY-MM-DD')), t.id".into(),
        _ => "t.added_at DESC, t.id DESC".into(),
    }
}

/// The SQL of a rule set and its bound arguments.
fn build(rules: &Rules, default_sort: &str) -> (String, Vec<Arg>) {
    let mut w = Where {
        conds: String::new(),
        args: Vec::new(),
    };
    if let Some(l) = rules.library {
        let p = w.arg(Arg::Int(l));
        w.and(&format!("t.library_id = {p}"));
    }
    let genres = lower_all(&rules.genres);
    if !genres.is_empty() {
        let p = w.arg(Arg::Texts(genres));
        w.and(&format!(
            "EXISTS (SELECT 1 FROM jsonb_array_elements_text({}) g WHERE lower(g) = ANY({p}))",
            json_array("genres")
        ));
    }
    if let Some(y) = rules.year_min {
        let p = w.arg(Arg::Int(y as i64));
        w.and(&format!("t.year >= {p}"));
    }
    if let Some(y) = rules.year_max {
        let p = w.arg(Arg::Int(y as i64));
        w.and(&format!("t.year <= {p}"));
    }
    if let Some(r) = rules.rating_min {
        let p = w.arg(Arg::Float(r));
        w.and(&format!("{RATING} >= {p}"));
    }
    if let Some(r) = rules.rating_max {
        let p = w.arg(Arg::Float(r));
        w.and(&format!("{RATING} <= {p}"));
    }
    if let Some(d) = rules.added_within_days {
        let p = w.arg(Arg::Int(d));
        w.and(&format!(
            "t.added_at > now() - make_interval(days => {p}::int)"
        ));
    }
    let networks = lower_all(&rules.networks);
    if !networks.is_empty() {
        let p = w.arg(Arg::Texts(networks));
        w.and(&format!(
            "(EXISTS (SELECT 1 FROM jsonb_array_elements_text({}) n WHERE lower(n) = ANY({p}))
              OR EXISTS (SELECT 1 FROM jsonb_array_elements_text({}) n WHERE lower(n) = ANY({p}))
              OR lower(t.metadata->>'network') = ANY({p}) OR lower(t.metadata->>'studio') = ANY({p}))",
            json_array("networks"),
            json_array("studios")
        ));
    }
    let keywords = lower_all(&rules.keywords);
    if !keywords.is_empty() {
        let p = w.arg(Arg::Texts(keywords));
        w.and(&format!(
            "EXISTS (SELECT 1 FROM unnest({p}::text[]) k WHERE strpos(lower(t.name), k) > 0 OR strpos(lower(coalesce(t.overview, '')), k) > 0
               OR EXISTS (SELECT 1 FROM jsonb_array_elements_text({}) x WHERE strpos(lower(x), k) > 0)
               OR EXISTS (SELECT 1 FROM jsonb_array_elements_text({}) x WHERE strpos(lower(x), k) > 0))",
            json_array("keywords"),
            json_array("genres")
        ));
    }
    if !rules.status.is_empty() {
        let p = w.arg(Arg::Texts(rules.status.clone()));
        w.and(&format!("t.metadata->>'status' = ANY({p})"));
    }
    match rules.watched.as_deref() {
        Some("unwatched") => w.conds.push_str(&format!(" {}", Filter::Unwatched.sql())),
        Some("in-progress") => w.conds.push_str(&format!(" {}", Filter::InProgress.sql())),
        Some("watched") => {
            let un = Filter::Unwatched.sql().trim_start_matches("AND ");
            w.and(&format!("NOT ({un})"));
        }
        _ => {}
    }
    if let Some(r) = rules.title_regex.as_deref().filter(|r| !r.is_empty()) {
        let p = w.arg(Arg::Text(r.to_owned()));
        w.and(&format!("t.name ~* {p}"));
    }
    if let Some(c) = rules.tmdb_collection.as_deref().filter(|c| !c.is_empty()) {
        let p = w.arg(Arg::Text(c.to_owned()));
        w.and(&format!("(t.metadata->'collection'->>'name' = {p} OR (jsonb_typeof(t.metadata->'collection') = 'string' AND t.metadata->>'collection' = {p}))"));
    }
    let kinds = match rules.kind.as_deref() {
        Some("movie") => "'movie'",
        Some("show") => "'show'",
        _ => "'movie', 'show'",
    };
    let sort = rules
        .sort
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(default_sort);
    let limit = rules.limit.unwrap_or(MAX_ITEMS).clamp(1, MAX_ITEMS);
    let sql = format!(
        "SELECT t.id FROM titles t
         WHERE t.kind IN ({kinds}) AND ($2::bigint IS NOT NULL) AND ($1::bigint[] IS NULL OR t.library_id = ANY($1))
           AND {PLAYABLE}{} ORDER BY {} LIMIT {limit}",
        w.conds,
        order_sql(sort)
    );
    (sql, w.args)
}

/// A regex Postgres cannot compile is the author's mistake, not a server error.
fn rule_error(e: sqlx::Error) -> ApiError {
    if let sqlx::Error::Database(d) = &e {
        if d.code().as_deref() == Some("2201B") {
            return ApiError::bad_request("titleRegex is not a valid regular expression");
        }
    }
    e.into()
}

// ---- storage ------------------------------------------------------------------------------

#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct CollectionRow {
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    pub kind: String,
    pub rules: Value,
    pub pinned: bool,
    pub home_position: i32,
}

const COLS: &str = "id, name, description, kind, rules, pinned, home_position";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionDto {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    /// `smart`, `manual` or `tmdb`.
    pub kind: String,
    pub pinned: bool,
    pub count: i64,
    /// Artwork of the first few titles (for the collection tile).
    pub art: Vec<Art>,
    /// TMDB collections: films of the collection the library does not have, oldest first
    /// (`GET /collections/{id}` only): `[{tmdbId, title, year, releaseDate, poster, overview}]`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<Value>,
}

impl Q<'_> {
    /// Ids of the titles in a collection, in its order, as this caller may see them.
    pub(crate) async fn collection_ids(
        &self,
        c: &CollectionRow,
        profile: ProfileId,
    ) -> Result<Vec<i64>, ApiError> {
        if c.kind == "manual" {
            let ids: Vec<i64> = sqlx::query_scalar(&format!(
                "SELECT t.id FROM collection_items ci JOIN titles t ON t.id = ci.title_id
                 WHERE ci.collection_id = $3 AND ($2::bigint IS NOT NULL) AND ($1::bigint[] IS NULL OR t.library_id = ANY($1))
                   AND t.kind IN ('movie', 'show') AND {PLAYABLE}
                 ORDER BY ci.position, ci.added_at, t.id LIMIT {MAX_ITEMS}"
            ))
            .bind(self.allowed.as_deref())
            .bind(profile.0)
            .bind(c.id)
            .fetch_all(self.pool)
            .await?;
            return Ok(ids);
        }
        let rules: Rules = serde_json::from_value(c.rules.clone()).unwrap_or_default();
        self.evaluate(
            &rules,
            if c.kind == "tmdb" {
                "year-asc"
            } else {
                "added"
            },
            profile,
        )
        .await
    }

    /// Evaluate a rule set (also the admin preview).
    pub(crate) async fn evaluate(
        &self,
        rules: &Rules,
        default_sort: &str,
        profile: ProfileId,
    ) -> Result<Vec<i64>, ApiError> {
        let (sql, args) = build(rules, default_sort);
        let mut q = sqlx::query_scalar::<_, i64>(&sql)
            .bind(self.allowed.as_deref())
            .bind(profile.0);
        for a in args {
            q = match a {
                Arg::Texts(v) => q.bind(v),
                Arg::Text(v) => q.bind(v),
                Arg::Int(v) => q.bind(v),
                Arg::Float(v) => q.bind(v),
            };
        }
        q.fetch_all(self.pool).await.map_err(rule_error)
    }

    pub(crate) async fn collection(&self, id: i64) -> Result<CollectionRow, ApiError> {
        sqlx::query_as(&format!("SELECT {COLS} FROM collections WHERE id = $1"))
            .bind(id)
            .fetch_optional(self.pool)
            .await?
            .ok_or_else(|| ApiError::not_found("no such collection"))
    }

    async fn collection_dto(
        &self,
        c: &CollectionRow,
        profile: ProfileId,
    ) -> Result<CollectionDto, ApiError> {
        let ids = self.collection_ids(c, profile).await?;
        let first: Vec<i64> = ids.iter().copied().take(3).collect();
        let art = self
            .title_cards(&first, profile)
            .await?
            .into_iter()
            .map(|t| t.art)
            .collect();
        Ok(CollectionDto {
            id: c.id.to_string(),
            name: c.name.clone(),
            description: c.description.clone(),
            kind: c.kind.clone(),
            pinned: c.pinned,
            count: ids.len() as i64,
            art,
            missing: Vec::new(),
        })
    }

    /// Non-empty collections, pinned ones first.
    pub(crate) async fn collections(
        &self,
        profile: ProfileId,
    ) -> Result<Vec<CollectionDto>, ApiError> {
        let rows: Vec<CollectionRow> = sqlx::query_as(&format!(
            "SELECT {COLS} FROM collections ORDER BY pinned DESC, home_position, lower(name), id"
        ))
        .fetch_all(self.pool)
        .await?;
        // Every collection's rules, a dozen at a time (one by one, a few hundred TMDB collections
        // took 25 s), then the artwork for all of them in one go.
        use futures::StreamExt;
        let rows_ref = &rows;
        let evaluated: Vec<(usize, Result<Vec<i64>, ApiError>)> =
            futures::stream::iter(0..rows.len())
                .map(|i| async move { (i, self.collection_ids(&rows_ref[i], profile).await) })
                .buffered(12)
                .collect()
                .await;
        let mut kept: Vec<(&CollectionRow, Vec<i64>)> = Vec::new();
        for (i, r) in evaluated {
            let c = &rows[i];
            match r {
                Ok(ids) if !ids.is_empty() => kept.push((c, ids)),
                Ok(_) => {}
                Err(e) => {
                    tracing::warn!(collection = c.id, "collection rules failed: {}", e.message)
                }
            }
        }
        let firsts: Vec<i64> = kept
            .iter()
            .flat_map(|(_, ids)| ids.iter().copied().take(3))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        let arts: std::collections::HashMap<String, _> = self
            .title_cards(&firsts, profile)
            .await?
            .into_iter()
            .map(|t| (t.id.clone(), t.art))
            .collect();
        Ok(kept
            .into_iter()
            .map(|(c, ids)| CollectionDto {
                id: c.id.to_string(),
                name: c.name.clone(),
                description: c.description.clone(),
                kind: c.kind.clone(),
                pinned: c.pinned,
                count: ids.len() as i64,
                art: ids
                    .iter()
                    .take(3)
                    .filter_map(|i| arts.get(&i.to_string()).cloned())
                    .collect(),
                missing: Vec::new(),
            })
            .collect())
    }

    /// Pinned collections as home rows, in the admin's order. Empty ones are skipped.
    pub(crate) async fn collection_rows(&self, profile: ProfileId) -> Result<Vec<Row>, ApiError> {
        let rows: Vec<CollectionRow> = sqlx::query_as(&format!(
            "SELECT {COLS} FROM collections WHERE pinned ORDER BY home_position, id"
        ))
        .fetch_all(self.pool)
        .await?;
        let mut out = Vec::new();
        for c in &rows {
            let ids = match self.collection_ids(c, profile).await {
                Ok(ids) => ids,
                Err(e) => {
                    tracing::warn!(collection = c.id, "collection rules failed: {}", e.message);
                    continue;
                }
            };
            let ids: Vec<i64> = ids.into_iter().take(30).collect();
            if ids.is_empty() {
                continue;
            }
            out.push(Row {
                id: format!("collection:{}", c.id),
                title: c.name.clone(),
                style: "poster".into(),
                items: self.cards(&ids, profile).await?,
            });
        }
        Ok(out)
    }
}

// ---- user routes --------------------------------------------------------------------------

fn parse_cid(s: &str) -> Result<i64, ApiError> {
    s.parse()
        .map_err(|_| ApiError::not_found("no such collection"))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ListQ {
    /// Name contains this (any case).
    q: Option<String>,
    /// `titles` (most titles first, the default) or `name`.
    sort: Option<String>,
    /// Also TMDB franchises the library has only one film of.
    all: bool,
}

/// The collections worth browsing: the admin's own first, then franchises with the most titles
/// here. A TMDB franchise the library has one film of isn't a collection to anyone (there are
/// thousands), so those only come with `all` or a search.
fn arrange(mut list: Vec<CollectionDto>, q: &ListQ) -> Vec<CollectionDto> {
    let needle =
        q.q.as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_lowercase);
    list.retain(|c| match &needle {
        Some(n) => c.name.to_lowercase().contains(n),
        None => q.all || c.kind != "tmdb" || c.count >= 2,
    });
    let by_name = q.sort.as_deref() == Some("name");
    list.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| (a.kind == "tmdb").cmp(&(b.kind == "tmdb")))
            .then_with(|| {
                if by_name {
                    std::cmp::Ordering::Equal
                } else {
                    b.count.cmp(&a.count)
                }
            })
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    list
}

async fn list(
    State(state): State<ApiState>,
    a: Authed,
    Query(q): Query<ListQ>,
) -> Result<Json<Vec<CollectionDto>>, ApiError> {
    let all = state.qa(&a).await?.collections(a.profile).await?;
    Ok(Json(arrange(all, &q)))
}

async fn detail(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<CollectionDto>, ApiError> {
    let q = state.qa(&a).await?;
    let c = q.collection(parse_cid(&id)?).await?;
    let mut dto = q.collection_dto(&c, a.profile).await?;
    dto.missing = q.collection_missing(&c).await?;
    Ok(Json(dto))
}

#[derive(Deserialize)]
struct PageQuery {
    limit: Option<i64>,
    cursor: Option<String>,
}

async fn titles(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Query(pq): Query<PageQuery>,
) -> Result<Json<Page<TitleCard>>, ApiError> {
    let q = state.qa(&a).await?;
    let c = q.collection(parse_cid(&id)?).await?;
    let limit = pq.limit.unwrap_or(60).clamp(1, 200) as usize;
    let offset: usize = match pq.cursor.as_deref() {
        None | Some("") => 0,
        Some(c) => c.parse().map_err(|_| ApiError::bad_request("bad cursor"))?,
    };
    let ids = q.collection_ids(&c, a.profile).await?;
    let page: Vec<i64> = ids.iter().copied().skip(offset).take(limit).collect();
    let more = ids.len() > offset + limit;
    Ok(Json(Page {
        items: q.title_cards(&page, a.profile).await?,
        next_cursor: more.then(|| (offset + limit).to_string()),
    }))
}

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/collections", get(list))
        .route("/collections/:id", get(detail))
        .route("/collections/:id/titles", get(titles))
}

// ---- admin routes -------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CollectionInput {
    name: String,
    #[serde(default)]
    description: Option<String>,
    /// `smart` (default), `manual` or `tmdb`.
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    rules: Option<Value>,
    #[serde(default)]
    pinned: bool,
    /// Manual collections: members in order.
    #[serde(default)]
    title_ids: Vec<Value>,
}

struct Checked {
    name: String,
    description: Option<String>,
    kind: String,
    rules: Value,
    title_ids: Vec<i64>,
    pinned: bool,
}

fn ids_of(v: &[Value]) -> Result<Vec<i64>, ApiError> {
    v.iter()
        .map(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                .ok_or_else(|| ApiError::bad_request("titleIds must be ids"))
        })
        .collect()
}

fn check(b: CollectionInput) -> Result<Checked, ApiError> {
    let name = b.name.trim().to_owned();
    if name.is_empty() || name.len() > 120 {
        return Err(ApiError::bad_request(
            "name is required (120 characters at most)",
        ));
    }
    let kind = b.kind.unwrap_or_else(|| "smart".into());
    if !matches!(kind.as_str(), "smart" | "manual" | "tmdb") {
        return Err(ApiError::bad_request("kind must be smart, manual or tmdb"));
    }
    let rules: Rules = match b.rules {
        Some(v) if !v.is_null() => serde_json::from_value(v)
            .map_err(|e| ApiError::bad_request(&format!("bad rules: {e}")))?,
        _ => Rules::default(),
    };
    rules.validate().map_err(|e| ApiError::bad_request(&e))?;
    if kind == "tmdb" && rules.tmdb_collection.as_deref().is_none_or(str::is_empty) {
        return Err(ApiError::bad_request(
            "a TMDB collection needs rules.tmdbCollection",
        ));
    }
    Ok(Checked {
        name,
        description: b
            .description
            .map(|d| d.trim().to_owned())
            .filter(|d| !d.is_empty()),
        kind,
        rules: serde_json::to_value(&rules).unwrap_or_else(|_| json!({})),
        title_ids: ids_of(&b.title_ids)?,
        pinned: b.pinned,
    })
}

async fn set_items(pool: &PgPool, id: i64, ids: &[i64]) -> Result<(), ApiError> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM collection_items WHERE collection_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO collection_items (collection_id, title_id, position)
         SELECT $1, u.id, u.ord::int FROM unnest($2::bigint[]) WITH ORDINALITY AS u(id, ord)
         WHERE EXISTS (SELECT 1 FROM titles t WHERE t.id = u.id AND t.kind IN ('movie', 'show'))
         ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(ids)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

async fn admin_dto(q: &Q<'_>, c: &CollectionRow, profile: ProfileId) -> Result<Value, ApiError> {
    let ids = q.collection_ids(c, profile).await.unwrap_or_default();
    let members: Vec<i64> = if c.kind == "manual" {
        sqlx::query_scalar("SELECT title_id FROM collection_items WHERE collection_id = $1 ORDER BY position, added_at, title_id").bind(c.id).fetch_all(q.pool).await?
    } else {
        Vec::new()
    };
    Ok(json!({
        "id": c.id.to_string(), "name": c.name, "description": c.description, "kind": c.kind, "rules": c.rules,
        "pinned": c.pinned, "homePosition": c.home_position, "count": ids.len(),
        "titleIds": members.iter().map(i64::to_string).collect::<Vec<_>>(),
    }))
}

async fn admin_list(
    State(state): State<ApiState>,
    AdminAuthed(a): AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    let q = state.qa(&a).await?;
    let rows: Vec<CollectionRow> = sqlx::query_as(&format!(
        "SELECT {COLS} FROM collections ORDER BY pinned DESC, home_position, lower(name), id"
    ))
    .fetch_all(q.pool)
    .await?;
    let mut out = Vec::new();
    for c in &rows {
        out.push(admin_dto(&q, c, a.profile).await?);
    }
    Ok(Json(json!({ "collections": out, "sorts": SORTS })))
}

async fn admin_create(
    State(state): State<ApiState>,
    AdminAuthed(a): AdminAuthed,
    Json(b): Json<CollectionInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let c = check(b)?;
    let q = state.qa(&a).await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO collections (name, description, kind, rules, pinned, home_position)
         VALUES ($1, $2, $3, $4, $5, coalesce((SELECT max(home_position) + 1 FROM collections), 0)) RETURNING id",
    )
    .bind(&c.name)
    .bind(&c.description)
    .bind(&c.kind)
    .bind(&c.rules)
    .bind(c.pinned)
    .fetch_one(q.pool)
    .await?;
    if c.kind == "manual" {
        set_items(q.pool, id, &c.title_ids).await?;
    }
    let row = q.collection(id).await?;
    Ok((
        StatusCode::CREATED,
        Json(admin_dto(&q, &row, a.profile).await?),
    ))
}

async fn admin_update(
    State(state): State<ApiState>,
    AdminAuthed(a): AdminAuthed,
    Path(id): Path<String>,
    Json(b): Json<CollectionInput>,
) -> Result<Json<Value>, ApiError> {
    let id = parse_cid(&id)?;
    let c = check(b)?;
    let q = state.qa(&a).await?;
    let n = sqlx::query("UPDATE collections SET name = $2, description = $3, kind = $4, rules = $5, pinned = $6, updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(&c.name)
        .bind(&c.description)
        .bind(&c.kind)
        .bind(&c.rules)
        .bind(c.pinned)
        .execute(q.pool)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(ApiError::not_found("no such collection"));
    }
    if c.kind == "manual" {
        set_items(q.pool, id, &c.title_ids).await?;
    }
    let row = q.collection(id).await?;
    Ok(Json(admin_dto(&q, &row, a.profile).await?))
}

async fn admin_delete(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let n = sqlx::query("DELETE FROM collections WHERE id = $1")
        .bind(parse_cid(&id)?)
        .execute(state.catalog.pool())
        .await?
        .rows_affected();
    if n == 0 {
        return Err(ApiError::not_found("no such collection"));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct OrderInput {
    ids: Vec<Value>,
}

/// The order of the pinned home rows (and of the list): `ids` first, in that order.
async fn admin_order(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<OrderInput>,
) -> Result<StatusCode, ApiError> {
    let ids = ids_of(&b.ids)?;
    sqlx::query("UPDATE collections c SET home_position = u.ord::int FROM unnest($1::bigint[]) WITH ORDINALITY AS u(id, ord) WHERE c.id = u.id")
        .bind(&ids)
        .execute(state.catalog.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PreviewInput {
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    rules: Option<Value>,
    #[serde(default)]
    title_ids: Vec<Value>,
}

/// Evaluate rules without saving: the count and the first titles, for the editor's live preview.
async fn admin_preview(
    State(state): State<ApiState>,
    AdminAuthed(a): AdminAuthed,
    Json(b): Json<PreviewInput>,
) -> Result<Json<Value>, ApiError> {
    let kind = b.kind.unwrap_or_else(|| "smart".into());
    let q = state.qa(&a).await?;
    let ids = if kind == "manual" {
        let ids = ids_of(&b.title_ids)?;
        q.visible(ids).await?
    } else {
        let rules: Rules = match b.rules {
            Some(v) if !v.is_null() => serde_json::from_value(v)
                .map_err(|e| ApiError::bad_request(&format!("bad rules: {e}")))?,
            _ => Rules::default(),
        };
        rules.validate().map_err(|e| ApiError::bad_request(&e))?;
        q.evaluate(
            &rules,
            if kind == "tmdb" { "year-asc" } else { "added" },
            a.profile,
        )
        .await?
    };
    let first: Vec<i64> = ids.iter().copied().take(24).collect();
    let items: Vec<Card> = q.cards(&first, a.profile).await?;
    Ok(Json(json!({ "count": ids.len(), "items": items })))
}

/// One TMDB collection per `metadata.collection` shared by two or more movies.
pub async fn sync_tmdb_collections(pool: &PgPool) -> Result<(u64, u64), ApiError> {
    let names: Vec<(String,)> = sqlx::query_as(
        "SELECT name FROM (
             SELECT coalesce(t.metadata->'collection'->>'name',
                             CASE WHEN jsonb_typeof(t.metadata->'collection') = 'string' THEN t.metadata->>'collection' END) AS name
             FROM titles t WHERE t.kind = 'movie' AND t.metadata ? 'collection') x
         WHERE name IS NOT NULL AND name <> '' GROUP BY name HAVING count(*) >= 2 ORDER BY name",
    )
    .fetch_all(pool)
    .await?;
    let (mut created, mut kept) = (0, 0);
    for (name,) in names {
        let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM collections WHERE kind = 'tmdb' AND rules->>'tmdbCollection' = $1)").bind(&name).fetch_one(pool).await?;
        if exists {
            kept += 1;
            continue;
        }
        sqlx::query(
            "INSERT INTO collections (name, kind, rules, home_position)
             VALUES ($1, 'tmdb', jsonb_build_object('tmdbCollection', $1::text, 'kind', 'movie', 'sort', 'year-asc'),
                     coalesce((SELECT max(home_position) + 1 FROM collections), 0))",
        )
        .bind(&name)
        .execute(pool)
        .await?;
        created += 1;
    }
    Ok((created, kept))
}

async fn admin_sync_tmdb(
    State(state): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    let (created, existing) = sync_tmdb_collections(state.catalog.pool()).await?;
    Ok(Json(json!({ "created": created, "existing": existing })))
}

async fn badges_get(
    State(state): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        json!({ "config": state.badge_config().await, "defaults": BadgeConfig::default() }),
    ))
}

async fn badges_put(
    State(state): State<ApiState>,
    _a: AdminAuthed,
    Json(cfg): Json<BadgeConfig>,
) -> Result<Json<BadgeConfig>, ApiError> {
    cfg.validate().map_err(|e| ApiError::bad_request(&e))?;
    crate::admin_queries::set_setting(
        state.catalog.pool(),
        SETTING_KEY,
        &serde_json::to_value(&cfg).unwrap_or_default(),
    )
    .await?;
    state.set_badge_config(cfg.clone());
    Ok(Json(cfg))
}

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/collections", get(admin_list).post(admin_create))
        .route("/collections/preview", post(admin_preview))
        .route("/collections/order", put(admin_order))
        .route("/collections/sync-tmdb", post(admin_sync_tmdb))
        .route("/collections/:id", put(admin_update).delete(admin_delete))
        .route("/badges", get(badges_get).put(badges_put))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_parse_leniently_and_validate() {
        let r: Rules = serde_json::from_value(
            json!({"library": "3", "genres": ["Comedy"], "yearMin": 1990, "unknown": 1}),
        )
        .unwrap();
        assert_eq!(r.library, Some(3));
        assert!(r.validate().is_ok());
        let bad: Rules = serde_json::from_value(json!({"sort": "sideways"})).unwrap();
        assert!(bad.validate().is_err());
        let bad: Rules = serde_json::from_value(json!({"yearMin": 2000, "yearMax": 1990})).unwrap();
        assert!(bad.validate().is_err());
        let bad: Rules = serde_json::from_value(json!({"limit": 100000})).unwrap();
        assert!(bad.validate().is_err());
    }

    #[test]
    fn sql_binds_every_value() {
        let r: Rules = serde_json::from_value(json!({"genres": ["a"], "yearMin": 1, "yearMax": 2, "titleRegex": "x", "networks": ["n"], "limit": 5, "sort": "title"})).unwrap();
        let (sql, args) = build(&r, "added");
        assert_eq!(args.len(), 5);
        assert!(sql.contains("$7") && !sql.contains("$8"), "{sql}");
        assert!(sql.contains("LIMIT 5") && sql.contains("ORDER BY t.sort_name"));
        assert!(!sql.contains("'x'"), "values are bound, never spliced");
    }
}

#[cfg(test)]
mod arrange_tests {
    use super::*;

    fn c(name: &str, kind: &str, count: i64, pinned: bool) -> CollectionDto {
        CollectionDto {
            id: name.into(),
            name: name.into(),
            description: None,
            kind: kind.into(),
            pinned,
            count,
            art: vec![],
            missing: vec![],
        }
    }

    #[test]
    fn own_first_then_biggest_franchises_and_no_single_films() {
        let list = vec![
            c("Carrie Collection", "tmdb", 1, false),
            c("Star Wars Collection", "tmdb", 9, false),
            c("Alien Collection", "tmdb", 4, false),
            c("Kids", "smart", 50, false),
            c("Pinned", "manual", 3, true),
        ];
        let names = |v: Vec<CollectionDto>| v.into_iter().map(|c| c.name).collect::<Vec<_>>();
        assert_eq!(
            names(arrange(list.clone(), &ListQ::default())),
            ["Pinned", "Kids", "Star Wars Collection", "Alien Collection"]
        );
        let all = ListQ {
            all: true,
            sort: Some("name".into()),
            ..Default::default()
        };
        assert_eq!(
            names(arrange(list.clone(), &all)),
            [
                "Pinned",
                "Kids",
                "Alien Collection",
                "Carrie Collection",
                "Star Wars Collection"
            ]
        );
        let q = ListQ {
            q: Some("carrie".into()),
            ..Default::default()
        };
        assert_eq!(names(arrange(list, &q)), ["Carrie Collection"]);
    }
}
