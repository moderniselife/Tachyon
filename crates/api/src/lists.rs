//! Per-profile lists: watchlist, favourites, ratings, playlists and server-side play queues.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tachyon_catalog::{ProfileId, TitleId};

use crate::dto::{Art, Card, Page, Row, TitleCard};
use crate::queries::Q;
use crate::{parse_id, ApiError, ApiState, Authed};

/// Most entries one play-all queue holds.
const QUEUE_MAX: i64 = 1000;

fn ids_of(v: &[Value]) -> Result<Vec<i64>, ApiError> {
    v.iter()
        .map(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                .ok_or_else(|| ApiError::bad_request("ids must be numbers or numeric strings"))
        })
        .collect()
}

fn one_id(s: &str, what: &str) -> Result<i64, ApiError> {
    s.parse().map_err(|_| ApiError::not_found(what))
}

impl Q<'_> {
    /// Watchlist, favourite and rating of a title for a profile.
    pub(crate) async fn user_state(
        &self,
        id: TitleId,
        profile: ProfileId,
    ) -> Result<(bool, bool, Option<i32>), ApiError> {
        let row: (bool, bool, Option<i16>) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM user_watchlist WHERE profile_id = $1 AND title_id = $2),
                    EXISTS (SELECT 1 FROM user_favorites WHERE profile_id = $1 AND title_id = $2),
                    (SELECT rating FROM user_ratings WHERE profile_id = $1 AND title_id = $2)",
        )
        .bind(profile.0)
        .bind(id.0)
        .fetch_one(self.pool)
        .await?;
        Ok((row.0, row.1, row.2.map(i32::from)))
    }

    /// The home row of the watchlist, newest first; none when it is empty.
    pub(crate) async fn watchlist_row(&self, profile: ProfileId) -> Result<Option<Row>, ApiError> {
        let ids = self.watchlist_ids(profile, None, 30, 0).await?.0;
        if ids.is_empty() {
            return Ok(None);
        }
        let items = self.cards(&ids, profile).await?;
        Ok(Some(Row {
            id: "watchlist".into(),
            title: "Watchlist".into(),
            style: "poster".into(),
            items,
        }))
    }

    async fn watchlist_ids(
        &self,
        profile: ProfileId,
        kind: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> Result<(Vec<i64>, bool), ApiError> {
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT w.title_id FROM user_watchlist w JOIN titles t ON t.id = w.title_id
             WHERE w.profile_id = $1 AND ($4::text IS NULL OR t.kind = $4)
             ORDER BY w.created_at DESC, w.title_id DESC LIMIT $2 OFFSET $3",
        )
        .bind(profile.0)
        .bind(limit + 1)
        .bind(offset)
        .bind(kind)
        .fetch_all(self.pool)
        .await?;
        let more = ids.len() as i64 > limit;
        let ids: Vec<i64> = ids.into_iter().take(limit as usize).collect();
        Ok((self.visible(ids).await?, more))
    }

    /// Movies and episodes behind `ids` in play order: shows and seasons expand to their
    /// episodes (specials last); titles without an available file and titles the caller may
    /// not see are dropped. At most [`QUEUE_MAX`].
    pub(crate) async fn expand_playable(&self, ids: &[i64]) -> Result<Vec<i64>, ApiError> {
        let ids = self.visible(ids.to_vec()).await?;
        let out: Vec<i64> = sqlx::query_scalar(
            "WITH inp AS (SELECT u.id, u.ord FROM unnest($1::bigint[]) WITH ORDINALITY AS u(id, ord)),
             x AS (
                 SELECT i.ord, 0 AS a, 0 AS b, t.id FROM inp i JOIN titles t ON t.id = i.id AND t.kind IN ('movie', 'episode')
                 UNION ALL
                 SELECT i.ord, (se.season_number = 0)::int, se.season_number * 100000 + e.episode_number, e.id
                   FROM inp i JOIN titles t ON t.id = i.id AND t.kind = 'show'
                   JOIN titles se ON se.parent_id = t.id JOIN titles e ON e.parent_id = se.id
                 UNION ALL
                 SELECT i.ord, 0, e.episode_number, e.id FROM inp i JOIN titles se ON se.id = i.id AND se.kind = 'season'
                   JOIN titles e ON e.parent_id = se.id
             )
             SELECT id FROM x WHERE EXISTS (SELECT 1 FROM files f WHERE f.title_id = x.id AND f.state = 'available')
             ORDER BY ord, a, b, id LIMIT $2",
        )
        .bind(&ids)
        .bind(QUEUE_MAX)
        .fetch_all(self.pool)
        .await?;
        Ok(out)
    }
}

// ---- watchlist, favourites, ratings -------------------------------------------------------

#[derive(Deserialize)]
struct PageQuery {
    limit: Option<i64>,
    cursor: Option<String>,
}

fn paging(pq: &PageQuery) -> Result<(i64, i64), ApiError> {
    let limit = pq.limit.unwrap_or(60).clamp(1, 200);
    let offset = match pq.cursor.as_deref() {
        None | Some("") => 0,
        Some(c) => c.parse().map_err(|_| ApiError::bad_request("bad cursor"))?,
    };
    Ok((limit, offset))
}

#[derive(Deserialize)]
struct WatchlistQuery {
    limit: Option<i64>,
    cursor: Option<String>,
    /// `movie` or `show`: only that kind (the My List tabs). Left out: both.
    kind: Option<String>,
}

async fn watchlist(
    State(state): State<ApiState>,
    a: Authed,
    Query(wq): Query<WatchlistQuery>,
) -> Result<Json<Page<TitleCard>>, ApiError> {
    let kind = match wq.kind.as_deref() {
        None | Some("") | Some("all") => None,
        Some(k @ ("movie" | "show")) => Some(k),
        Some(_) => return Err(ApiError::bad_request("kind is movie or show")),
    };
    let (limit, offset) = paging(&PageQuery {
        limit: wq.limit,
        cursor: wq.cursor,
    })?;
    let q = state.qa(&a).await?;
    let (ids, more) = q.watchlist_ids(a.profile, kind, limit, offset).await?;
    Ok(Json(Page {
        items: q.title_cards(&ids, a.profile).await?,
        next_cursor: more.then(|| (offset + limit).to_string()),
    }))
}

/// A watchlist holds movies and shows: an episode or season stands for its show.
async fn add_watchlist(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id = parse_id(&id)?;
    state.qa(&a).await?.check_title(id).await?;
    let n = sqlx::query(
        "INSERT INTO user_watchlist (profile_id, title_id)
         SELECT $1, CASE t.kind WHEN 'episode' THEN (SELECT s.parent_id FROM titles s WHERE s.id = t.parent_id)
                                WHEN 'season' THEN t.parent_id ELSE t.id END
         FROM titles t WHERE t.id = $2
         ON CONFLICT DO NOTHING",
    )
    .bind(a.profile.0)
    .bind(id.0)
    .execute(state.catalog.pool())
    .await?
    .rows_affected();
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM titles WHERE id = $1)")
        .bind(id.0)
        .fetch_one(state.catalog.pool())
        .await?;
    if n == 0 && !exists {
        return Err(ApiError::not_found("no such title"));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_watchlist(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id = parse_id(&id)?;
    sqlx::query(
        "DELETE FROM user_watchlist WHERE profile_id = $1 AND title_id IN
         (SELECT CASE t.kind WHEN 'episode' THEN (SELECT s.parent_id FROM titles s WHERE s.id = t.parent_id)
                             WHEN 'season' THEN t.parent_id ELSE t.id END FROM titles t WHERE t.id = $2)",
    )
    .bind(a.profile.0)
    .bind(id.0)
    .execute(state.catalog.pool())
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn favorites(
    State(state): State<ApiState>,
    a: Authed,
    Query(pq): Query<PageQuery>,
) -> Result<Json<Page<Card>>, ApiError> {
    let (limit, offset) = paging(&pq)?;
    let q = state.qa(&a).await?;
    let ids: Vec<i64> = sqlx::query_scalar("SELECT title_id FROM user_favorites WHERE profile_id = $1 ORDER BY created_at DESC, title_id DESC LIMIT $2 OFFSET $3")
        .bind(a.profile.0)
        .bind(limit + 1)
        .bind(offset)
        .fetch_all(state.catalog.pool())
        .await?;
    let more = ids.len() as i64 > limit;
    let ids: Vec<i64> = ids.into_iter().take(limit as usize).collect();
    let ids = q.visible(ids).await?;
    Ok(Json(Page {
        items: q.cards(&ids, a.profile).await?,
        next_cursor: more.then(|| (offset + limit).to_string()),
    }))
}

async fn add_favorite(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let id = parse_id(&id)?;
    state.qa(&a).await?.check_title(id).await?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM titles WHERE id = $1)")
        .bind(id.0)
        .fetch_one(state.catalog.pool())
        .await?;
    if !exists {
        return Err(ApiError::not_found("no such title"));
    }
    sqlx::query(
        "INSERT INTO user_favorites (profile_id, title_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(a.profile.0)
    .bind(id.0)
    .execute(state.catalog.pool())
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_favorite(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    sqlx::query("DELETE FROM user_favorites WHERE profile_id = $1 AND title_id = $2")
        .bind(a.profile.0)
        .bind(parse_id(&id)?.0)
        .execute(state.catalog.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct RatingInput {
    rating: i64,
}

async fn set_rating(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<RatingInput>,
) -> Result<StatusCode, ApiError> {
    if !(1..=10).contains(&b.rating) {
        return Err(ApiError::bad_request("rating must be between 1 and 10"));
    }
    let id = parse_id(&id)?;
    state.qa(&a).await?.check_title(id).await?;
    let n = sqlx::query(
        "INSERT INTO user_ratings (profile_id, title_id, rating) SELECT $1, t.id, $3 FROM titles t WHERE t.id = $2
         ON CONFLICT (profile_id, title_id) DO UPDATE SET rating = EXCLUDED.rating, rated_at = now()",
    )
    .bind(a.profile.0)
    .bind(id.0)
    .bind(b.rating as i16)
    .execute(state.catalog.pool())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(ApiError::not_found("no such title"));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn clear_rating(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    sqlx::query("DELETE FROM user_ratings WHERE profile_id = $1 AND title_id = $2")
        .bind(a.profile.0)
        .bind(parse_id(&id)?.0)
        .execute(state.catalog.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Everything marked by this profile, for the "+" and heart buttons on cards.
async fn marks(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let watchlist: Vec<i64> =
        sqlx::query_scalar("SELECT title_id FROM user_watchlist WHERE profile_id = $1")
            .bind(a.profile.0)
            .fetch_all(pool)
            .await?;
    let favorites: Vec<i64> =
        sqlx::query_scalar("SELECT title_id FROM user_favorites WHERE profile_id = $1")
            .bind(a.profile.0)
            .fetch_all(pool)
            .await?;
    let ratings: Vec<(i64, i16)> =
        sqlx::query_as("SELECT title_id, rating FROM user_ratings WHERE profile_id = $1")
            .bind(a.profile.0)
            .fetch_all(pool)
            .await?;
    let ratings: HashMap<String, i16> = ratings
        .into_iter()
        .map(|(t, r)| (t.to_string(), r))
        .collect();
    Ok(Json(json!({
        "watchlist": watchlist.iter().map(i64::to_string).collect::<Vec<_>>(),
        "favorites": favorites.iter().map(i64::to_string).collect::<Vec<_>>(),
        "ratings": ratings,
    })))
}

// ---- playlists ----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistDto {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub count: i64,
    pub duration_ms: i64,
    pub art: Vec<Art>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistItem {
    /// Identifies this entry (a title can be in a playlist twice).
    pub item_id: String,
    pub title: Card,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistDetail {
    #[serde(flatten)]
    pub playlist: PlaylistDto,
    pub items: Vec<PlaylistItem>,
}

impl Q<'_> {
    async fn owned_playlist(
        &self,
        id: i64,
        profile: ProfileId,
    ) -> Result<(String, Option<String>), ApiError> {
        sqlx::query_as("SELECT name, description FROM playlists WHERE id = $1 AND profile_id = $2")
            .bind(id)
            .bind(profile.0)
            .fetch_optional(self.pool)
            .await?
            .ok_or_else(|| ApiError::not_found("no such playlist"))
    }

    /// `(item id, title id)` in order, as the caller may see them.
    async fn playlist_entries(&self, id: i64) -> Result<Vec<(i64, i64)>, ApiError> {
        let rows: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT id, title_id FROM playlist_items WHERE playlist_id = $1 ORDER BY position, id",
        )
        .bind(id)
        .fetch_all(self.pool)
        .await?;
        let ok: std::collections::HashSet<i64> = self
            .visible(rows.iter().map(|r| r.1).collect())
            .await?
            .into_iter()
            .collect();
        Ok(rows.into_iter().filter(|r| ok.contains(&r.1)).collect())
    }

    async fn playlist_dto(
        &self,
        id: i64,
        name: String,
        description: Option<String>,
        profile: ProfileId,
    ) -> Result<PlaylistDto, ApiError> {
        let entries = self.playlist_entries(id).await?;
        let titles: Vec<i64> = entries.iter().map(|e| e.1).collect();
        let (duration,): (i64,) = sqlx::query_as(
            "SELECT coalesce(sum(d), 0)::bigint FROM (SELECT (SELECT max(f.duration_ms) FROM files f WHERE f.title_id = u.id AND f.state = 'available') AS d
             FROM unnest($1::bigint[]) AS u(id)) x",
        )
        .bind(&titles)
        .fetch_one(self.pool)
        .await?;
        let first: Vec<i64> = titles.iter().copied().take(3).collect();
        let art = self
            .cards(&first, profile)
            .await?
            .into_iter()
            .map(|c| match c {
                Card::Episode(e) => e.card.art,
                Card::Title(t) => t.art,
            });
        Ok(PlaylistDto {
            id: id.to_string(),
            name,
            description,
            count: entries.len() as i64,
            duration_ms: duration,
            art: art.collect(),
        })
    }

    async fn playlist_detail(
        &self,
        id: i64,
        profile: ProfileId,
    ) -> Result<PlaylistDetail, ApiError> {
        let (name, description) = self.owned_playlist(id, profile).await?;
        let playlist = self.playlist_dto(id, name, description, profile).await?;
        let entries = self.playlist_entries(id).await?;
        let cards = self
            .cards(&entries.iter().map(|e| e.1).collect::<Vec<_>>(), profile)
            .await?;
        // `cards` skips titles that vanished; zip by walking both in order
        let mut by_title: HashMap<String, std::collections::VecDeque<Card>> = HashMap::new();
        for c in cards {
            let key = match &c {
                Card::Episode(e) => e.card.id.clone(),
                Card::Title(t) => t.id.clone(),
            };
            by_title.entry(key).or_default().push_back(c);
        }
        let items = entries
            .iter()
            .filter_map(|(item, title)| {
                by_title
                    .get_mut(&title.to_string())
                    .and_then(|q| q.pop_front())
                    .map(|c| PlaylistItem {
                        item_id: item.to_string(),
                        title: c,
                    })
            })
            .collect();
        Ok(PlaylistDetail { playlist, items })
    }

    async fn append_to_playlist(&self, id: i64, titles: &[i64]) -> Result<(), ApiError> {
        let ids = self.expand_playable(titles).await?;
        sqlx::query(
            "INSERT INTO playlist_items (playlist_id, title_id, position)
             SELECT $1, u.id, (SELECT coalesce(max(position), 0) FROM playlist_items WHERE playlist_id = $1) + u.ord::int
             FROM unnest($2::bigint[]) WITH ORDINALITY AS u(id, ord)",
        )
        .bind(id)
        .bind(&ids)
        .execute(self.pool)
        .await?;
        sqlx::query("UPDATE playlists SET updated_at = now() WHERE id = $1")
            .bind(id)
            .execute(self.pool)
            .await?;
        Ok(())
    }
}

async fn playlists(
    State(state): State<ApiState>,
    a: Authed,
) -> Result<Json<Vec<PlaylistDto>>, ApiError> {
    let q = state.qa(&a).await?;
    let rows: Vec<(i64, String, Option<String>)> = sqlx::query_as("SELECT id, name, description FROM playlists WHERE profile_id = $1 ORDER BY updated_at DESC, id DESC").bind(a.profile.0).fetch_all(q.pool).await?;
    let mut out = Vec::new();
    for (id, name, description) in rows {
        out.push(q.playlist_dto(id, name, description, a.profile).await?);
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaylistInput {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    title_ids: Vec<Value>,
}

fn playlist_name(n: Option<String>) -> Result<String, ApiError> {
    let n = n.unwrap_or_default().trim().to_owned();
    if n.is_empty() || n.len() > 120 {
        return Err(ApiError::bad_request(
            "name is required (120 characters at most)",
        ));
    }
    Ok(n)
}

async fn create_playlist(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<PlaylistInput>,
) -> Result<(StatusCode, Json<PlaylistDetail>), ApiError> {
    let name = playlist_name(b.name)?;
    let q = state.qa(&a).await?;
    let desc = b
        .description
        .map(|d| d.trim().to_owned())
        .filter(|d| !d.is_empty());
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO playlists (profile_id, name, description) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(a.profile.0)
    .bind(&name)
    .bind(&desc)
    .fetch_one(q.pool)
    .await?;
    if !b.title_ids.is_empty() {
        q.append_to_playlist(id, &ids_of(&b.title_ids)?).await?;
    }
    Ok((
        StatusCode::CREATED,
        Json(q.playlist_detail(id, a.profile).await?),
    ))
}

async fn get_playlist(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<PlaylistDetail>, ApiError> {
    Ok(Json(
        state
            .qa(&a)
            .await?
            .playlist_detail(one_id(&id, "no such playlist")?, a.profile)
            .await?,
    ))
}

async fn update_playlist(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<PlaylistInput>,
) -> Result<Json<PlaylistDetail>, ApiError> {
    let id = one_id(&id, "no such playlist")?;
    let q = state.qa(&a).await?;
    let (cur_name, cur_desc) = q.owned_playlist(id, a.profile).await?;
    let name = if b.name.is_some() {
        playlist_name(b.name)?
    } else {
        cur_name
    };
    let desc = match b.description {
        Some(d) => Some(d.trim().to_owned()).filter(|d| !d.is_empty()),
        None => cur_desc,
    };
    sqlx::query(
        "UPDATE playlists SET name = $2, description = $3, updated_at = now() WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(&desc)
    .execute(q.pool)
    .await?;
    Ok(Json(q.playlist_detail(id, a.profile).await?))
}

async fn delete_playlist(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let n = sqlx::query("DELETE FROM playlists WHERE id = $1 AND profile_id = $2")
        .bind(one_id(&id, "no such playlist")?)
        .bind(a.profile.0)
        .execute(state.catalog.pool())
        .await?
        .rows_affected();
    if n == 0 {
        return Err(ApiError::not_found("no such playlist"));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Add movies and episodes at the end; a show or season adds its episodes in order.
async fn add_items(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<PlaylistInput>,
) -> Result<Json<PlaylistDetail>, ApiError> {
    let id = one_id(&id, "no such playlist")?;
    let q = state.qa(&a).await?;
    q.owned_playlist(id, a.profile).await?;
    q.append_to_playlist(id, &ids_of(&b.title_ids)?).await?;
    Ok(Json(q.playlist_detail(id, a.profile).await?))
}

async fn remove_item(
    State(state): State<ApiState>,
    a: Authed,
    Path((id, item)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let id = one_id(&id, "no such playlist")?;
    let q = state.qa(&a).await?;
    q.owned_playlist(id, a.profile).await?;
    sqlx::query("DELETE FROM playlist_items WHERE playlist_id = $1 AND id = $2")
        .bind(id)
        .bind(one_id(&item, "no such item")?)
        .execute(q.pool)
        .await?;
    sqlx::query("UPDATE playlists SET updated_at = now() WHERE id = $1")
        .bind(id)
        .execute(q.pool)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OrderInput {
    item_ids: Vec<Value>,
}

/// The listed entries come first in that order; any not listed follow in their old order.
async fn reorder(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<OrderInput>,
) -> Result<Json<PlaylistDetail>, ApiError> {
    let id = one_id(&id, "no such playlist")?;
    let q = state.qa(&a).await?;
    q.owned_playlist(id, a.profile).await?;
    sqlx::query(
        "WITH ordered AS (
             SELECT pi.id, row_number() OVER (ORDER BY (u.ord IS NULL), u.ord, pi.position, pi.id) AS rn
             FROM playlist_items pi LEFT JOIN unnest($2::bigint[]) WITH ORDINALITY AS u(id, ord) ON u.id = pi.id
             WHERE pi.playlist_id = $1)
         UPDATE playlist_items p SET position = ordered.rn::int FROM ordered WHERE p.id = ordered.id",
    )
    .bind(id)
    .bind(ids_of(&b.item_ids)?)
    .execute(q.pool)
    .await?;
    sqlx::query("UPDATE playlists SET updated_at = now() WHERE id = $1")
        .bind(id)
        .execute(q.pool)
        .await?;
    Ok(Json(q.playlist_detail(id, a.profile).await?))
}

// ---- play queues --------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueDto {
    pub id: String,
    pub index: i32,
    pub count: i32,
    pub shuffle: bool,
    pub items: Vec<Card>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueStep {
    pub index: i32,
    pub count: i32,
    /// The title to play now; `null` when the queue is over.
    pub item: Option<Card>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct QueueInput {
    playlist_id: Option<Value>,
    collection_id: Option<Value>,
    title_id: Option<Value>,
    title_ids: Vec<Value>,
    shuffle: bool,
    /// Start at this title (shuffle: it plays first).
    start_title_id: Option<Value>,
    /// Start at this playlist entry.
    start_item_id: Option<Value>,
}

fn value_id(v: &Option<Value>) -> Result<Option<i64>, ApiError> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(ids_of(std::slice::from_ref(v))?[0])),
    }
}

/// The play order of `ids` and the starting position: as given (starting at `first`), or
/// shuffled with the title at `first` moved to the front.
pub(crate) fn queue_order(
    mut ids: Vec<i64>,
    shuffle: bool,
    first: Option<usize>,
) -> (Vec<i64>, usize) {
    if !shuffle {
        let pos = first.unwrap_or(0).min(ids.len().saturating_sub(1));
        return (ids, pos);
    }
    let pinned = first.and_then(|i| ids.get(i).copied());
    ids.shuffle(&mut rand::thread_rng());
    if let Some(i) = pinned.and_then(|p| ids.iter().position(|x| *x == p)) {
        ids.swap(0, i);
    }
    (ids, 0)
}

async fn create_queue(
    State(state): State<ApiState>,
    a: Authed,
    Json(b): Json<QueueInput>,
) -> Result<(StatusCode, Json<QueueDto>), ApiError> {
    let q = state.qa(&a).await?;
    let (source, mut titles, mut start_idx): (String, Vec<i64>, Option<usize>);
    let start_title = value_id(&b.start_title_id)?;
    if let Some(p) = value_id(&b.playlist_id)? {
        q.owned_playlist(p, a.profile).await?;
        let entries = q.playlist_entries(p).await?;
        start_idx = value_id(&b.start_item_id)?.and_then(|i| entries.iter().position(|e| e.0 == i));
        titles = entries.iter().map(|e| e.1).collect();
        source = format!("playlist:{p}");
    } else if let Some(c) = value_id(&b.collection_id)? {
        let row = q.collection(c).await?;
        titles = q.collection_ids(&row, a.profile).await?;
        source = format!("collection:{c}");
        start_idx = None;
    } else if let Some(t) = value_id(&b.title_id)? {
        q.check_title(TitleId(t)).await?;
        titles = vec![t];
        source = format!("title:{t}");
        start_idx = None;
    } else if !b.title_ids.is_empty() {
        titles = ids_of(&b.title_ids)?;
        source = "titles".into();
        start_idx = None;
    } else {
        return Err(ApiError::bad_request(
            "give playlistId, collectionId, titleId or titleIds",
        ));
    }
    // Shows expand to episodes, which moves positions: look the start up in the result.
    let expanded = q.expand_playable(&titles).await?;
    titles = expanded;
    if let Some(t) = start_title {
        start_idx = titles.iter().position(|x| *x == t).or(start_idx);
    } else if let Some(i) = start_idx {
        // playlist entry: expanded list equals the entries (movies and episodes only), minus any unplayable
        start_idx = Some(i.min(titles.len().saturating_sub(1)));
    }
    if titles.is_empty() {
        return Err(ApiError::bad_request("nothing playable here"));
    }
    let (order, pos) = queue_order(titles, b.shuffle, start_idx);
    let id = hex::encode(rand::random::<[u8; 12]>());
    sqlx::query("DELETE FROM play_queues WHERE updated_at < now() - interval '3 days'")
        .execute(q.pool)
        .await?;
    sqlx::query("INSERT INTO play_queues (id, profile_id, title_ids, position, source) VALUES ($1, $2, $3, $4, $5)")
        .bind(&id)
        .bind(a.profile.0)
        .bind(&order)
        .bind(pos as i32)
        .bind(&source)
        .execute(q.pool)
        .await?;
    let items = q.cards(&order, a.profile).await?;
    Ok((
        StatusCode::CREATED,
        Json(QueueDto {
            id,
            index: pos as i32,
            count: order.len() as i32,
            shuffle: b.shuffle,
            items,
        }),
    ))
}

impl Q<'_> {
    async fn queue(&self, id: &str, profile: ProfileId) -> Result<(Vec<i64>, i32), ApiError> {
        sqlx::query_as(
            "SELECT title_ids, position FROM play_queues WHERE id = $1 AND profile_id = $2",
        )
        .bind(id)
        .bind(profile.0)
        .fetch_optional(self.pool)
        .await?
        .ok_or_else(|| ApiError::not_found("no such queue"))
    }

    async fn step(
        &self,
        id: &str,
        profile: ProfileId,
        ids: &[i64],
        pos: i32,
    ) -> Result<QueueStep, ApiError> {
        sqlx::query("UPDATE play_queues SET position = $2, updated_at = now() WHERE id = $1")
            .bind(id)
            .bind(pos)
            .execute(self.pool)
            .await?;
        let item = match ids.get(pos as usize) {
            Some(t) => self.cards(&[*t], profile).await?.into_iter().next(),
            None => None,
        };
        Ok(QueueStep {
            index: pos,
            count: ids.len() as i32,
            item,
        })
    }
}

async fn get_queue(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<QueueDto>, ApiError> {
    let q = state.qa(&a).await?;
    let (ids, pos) = q.queue(&id, a.profile).await?;
    let items = q.cards(&ids, a.profile).await?;
    Ok(Json(QueueDto {
        id,
        index: pos,
        count: ids.len() as i32,
        shuffle: false,
        items,
    }))
}

/// The next title; past the end the queue stays at its end and `item` is `null`.
async fn queue_next(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<QueueStep>, ApiError> {
    let q = state.qa(&a).await?;
    let (ids, pos) = q.queue(&id, a.profile).await?;
    let next = pos + 1;
    if next as usize >= ids.len() {
        return Ok(Json(QueueStep {
            index: ids.len() as i32,
            count: ids.len() as i32,
            item: None,
        }));
    }
    Ok(Json(q.step(&id, a.profile, &ids, next).await?))
}

async fn queue_previous(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<QueueStep>, ApiError> {
    let q = state.qa(&a).await?;
    let (ids, pos) = q.queue(&id, a.profile).await?;
    Ok(Json(q.step(&id, a.profile, &ids, (pos - 1).max(0)).await?))
}

#[derive(Deserialize)]
struct PositionInput {
    index: i32,
}

async fn queue_position(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    Json(b): Json<PositionInput>,
) -> Result<Json<QueueStep>, ApiError> {
    let q = state.qa(&a).await?;
    let (ids, _) = q.queue(&id, a.profile).await?;
    if b.index < 0 || b.index as usize >= ids.len() {
        return Err(ApiError::bad_request("index is outside the queue"));
    }
    Ok(Json(q.step(&id, a.profile, &ids, b.index).await?))
}

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/watchlist", get(watchlist))
        .route(
            "/titles/:id/watchlist",
            put(add_watchlist).delete(remove_watchlist),
        )
        .route("/favorites", get(favorites))
        .route(
            "/titles/:id/favorite",
            put(add_favorite).delete(remove_favorite),
        )
        .route("/titles/:id/rating", put(set_rating).delete(clear_rating))
        .route("/marks", get(marks))
        .route("/playlists", get(playlists).post(create_playlist))
        .route(
            "/playlists/:id",
            get(get_playlist)
                .patch(update_playlist)
                .delete(delete_playlist),
        )
        .route("/playlists/:id/items", post(add_items))
        .route(
            "/playlists/:id/items/:item",
            axum::routing::delete(remove_item),
        )
        .route("/playlists/:id/order", put(reorder))
        .route("/queues", post(create_queue))
        .route("/queues/:id", get(get_queue))
        .route("/queues/:id/next", post(queue_next))
        .route("/queues/:id/previous", post(queue_previous))
        .route("/queues/:id/position", put(queue_position))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_order_keeps_plain_order_and_start() {
        let (o, p) = queue_order(vec![1, 2, 3, 4], false, Some(2));
        assert_eq!((o, p), (vec![1, 2, 3, 4], 2));
        let (mut o, p) = queue_order((1..=50).collect(), true, None);
        assert_eq!(p, 0);
        assert_ne!(
            o,
            (1..=50).collect::<Vec<_>>(),
            "50 items virtually never shuffle to the same order"
        );
        o.sort_unstable();
        assert_eq!(
            o,
            (1..=50).collect::<Vec<_>>(),
            "shuffle keeps every title once"
        );
    }
}
