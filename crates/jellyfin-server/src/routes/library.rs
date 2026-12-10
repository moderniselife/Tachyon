//! Views, items, latest, resume, next up, seasons, episodes and search.

use std::collections::HashSet;

use axum::extract::{Path, State};
use axum::Json;
use tachyon_jellyfin_api::*;

use crate::auth::Auth;
use crate::dto::{self, Ctx};
use crate::error::{JfError, JfResult};
use crate::ids::{self, IdKind};
use crate::params::Params;
use crate::query::{self, ItemsQuery, Scope};
use crate::store::{self, ItemRow};
use crate::JfState;

/// The profile a request acts as. A `userId` naming another profile of the same account is
/// honoured; anything else (stale, foreign, missing) falls back to the token's own profile.
pub(crate) async fn profile_for(st: &JfState, a: &Auth, requested: Option<&str>) -> JfResult<i64> {
    let Some(p) = requested.and_then(ids::parse_profile) else {
        return Ok(a.profile);
    };
    if p == a.profile || store::profile_belongs(st.pool(), p, a.user).await? {
        Ok(p)
    } else {
        Ok(a.profile)
    }
}

/// Rows to DTOs, loading files and streams only when the request needs them.
pub(crate) async fn build_dtos(
    st: &JfState,
    rows: &[ItemRow],
    fields: &HashSet<String>,
    single: bool,
) -> JfResult<Vec<BaseItemDto>> {
    let needs_files = single
        || ["mediasources", "mediastreams", "path"]
            .iter()
            .any(|f| fields.contains(*f));
    let playable: Vec<i64> = rows
        .iter()
        .filter(|r| matches!(r.kind.as_str(), "movie" | "episode"))
        .map(|r| r.id)
        .collect();
    let files = if needs_files {
        store::files_for(st.pool(), &playable).await?
    } else {
        Default::default()
    };
    let streams = if needs_files {
        let fids: Vec<i64> = files.values().flatten().map(|f| f.id).collect();
        store::streams_for(st.pool(), &fids).await?
    } else {
        Default::default()
    };
    let ctx = Ctx {
        server_id: &st.server_id,
        fields,
        single,
    };
    Ok(rows
        .iter()
        .map(|r| {
            dto::base_item(
                r,
                files.get(&r.id).map(Vec::as_slice).unwrap_or(&[]),
                &streams,
                &ctx,
            )
        })
        .collect())
}

pub(crate) async fn view_items(
    st: &JfState,
    profile: i64,
    fields: &HashSet<String>,
) -> JfResult<Vec<BaseItemDto>> {
    let ctx = Ctx {
        server_id: &st.server_id,
        fields,
        single: false,
    };
    Ok(store::libraries_for(st.pool(), profile)
        .await?
        .iter()
        .map(|l| dto::library_item(l, &ctx))
        .collect())
}

/// Runs an items query for a profile and builds the result envelope.
pub(crate) async fn list(
    st: &JfState,
    profile: i64,
    q: &ItemsQuery,
) -> JfResult<BaseItemDtoQueryResult> {
    let scope = query::resolve_scope(st.pool(), q).await?;
    if scope == Scope::Views {
        let wants_views = q.include.is_empty()
            || q.include
                .iter()
                .any(|t| matches!(t.as_str(), "collectionfolder" | "userview" | "folder"));
        let views = if wants_views {
            view_items(st, profile, &q.fields).await?
        } else {
            Vec::new()
        };
        let total = views.len() as i64;
        return Ok(dto::query_result(views, total, 0));
    }
    let (ids, total) = query::run(st.pool(), profile, q, &scope, &st.catalog).await?;
    let rows = store::items_by_ids(st.pool(), profile, &ids).await?;
    let items = build_dtos(st, &rows, &q.fields, false).await?;
    Ok(dto::query_result(items, total, q.start))
}

pub async fn views(
    State(st): State<JfState>,
    a: Auth,
    p: Params,
) -> JfResult<Json<BaseItemDtoQueryResult>> {
    let items = view_items(&st, a.profile, &p.set("fields")).await?;
    let n = items.len() as i64;
    Ok(Json(dto::query_result(items, n, 0)))
}

pub async fn views_legacy(
    st: State<JfState>,
    a: Auth,
    _uid: Path<String>,
    p: Params,
) -> JfResult<Json<BaseItemDtoQueryResult>> {
    views(st, a, p).await
}

pub async fn items(
    State(st): State<JfState>,
    a: Auth,
    p: Params,
) -> JfResult<Json<BaseItemDtoQueryResult>> {
    let profile = profile_for(&st, &a, p.get("userid")).await?;
    let mut q = ItemsQuery::from_params(&p);
    // Libraries asked for by id (`Items?ids=<view>`) come back as views.
    let mut views = Vec::new();
    if !q.ids.is_empty() {
        let wanted: HashSet<i64> = q
            .ids
            .iter()
            .filter_map(|g| match ids::parse(*g) {
                Some((IdKind::Library, id)) => Some(id as i64),
                _ => None,
            })
            .collect();
        if !wanted.is_empty() {
            let ctx = Ctx {
                server_id: &st.server_id,
                fields: &q.fields,
                single: false,
            };
            views = store::libraries_for(st.pool(), profile)
                .await?
                .iter()
                .filter(|l| wanted.contains(&l.id))
                .map(|l| dto::library_item(l, &ctx))
                .collect();
        }
        q.recursive = true;
    }
    let mut res = list(&st, profile, &q).await?;
    if !views.is_empty() {
        res.total_record_count += views.len() as i32;
        views.append(&mut res.items);
        res.items = views;
    }
    Ok(Json(res))
}

pub async fn items_legacy(
    State(st): State<JfState>,
    a: Auth,
    Path(uid): Path<String>,
    mut p: Params,
) -> JfResult<Json<BaseItemDtoQueryResult>> {
    p.0.push(("userid".into(), uid));
    items(State(st), a, p).await
}

/// One item with everything (media sources, streams, people ...). Libraries are items too.
async fn single(st: &JfState, profile: i64, id: &str) -> JfResult<BaseItemDto> {
    let guid: Guid = id.parse().map_err(|_| JfError::not_found("no such item"))?;
    match ids::parse(guid) {
        Some((IdKind::Library, lib)) => {
            let fields = HashSet::new();
            let ctx = Ctx {
                server_id: &st.server_id,
                fields: &fields,
                single: true,
            };
            let l = store::library(st.pool(), lib as i64)
                .await?
                .ok_or_else(|| JfError::not_found("no such item"))?;
            Ok(dto::library_item(&l, &ctx))
        }
        Some((IdKind::Title, t)) => {
            let row = store::item_by_id(st.pool(), profile, t as i64)
                .await?
                .ok_or_else(|| JfError::not_found("no such item"))?;
            let fields = HashSet::new();
            Ok(build_dtos(st, &[row], &fields, true).await?.remove(0))
        }
        _ => Err(JfError::not_found("no such item")),
    }
}

pub async fn item(
    State(st): State<JfState>,
    a: Auth,
    Path(id): Path<String>,
    p: Params,
) -> JfResult<Json<BaseItemDto>> {
    let profile = profile_for(&st, &a, p.get("userid")).await?;
    Ok(Json(single(&st, profile, &id).await?))
}

pub async fn item_legacy(
    State(st): State<JfState>,
    a: Auth,
    Path((uid, id)): Path<(String, String)>,
) -> JfResult<Json<BaseItemDto>> {
    let profile = profile_for(&st, &a, Some(&uid)).await?;
    Ok(Json(single(&st, profile, &id).await?))
}

// ---- latest, resume, next up ----------------------------------------------------------------

fn latest_query(p: &Params) -> ItemsQuery {
    let mut q = ItemsQuery::from_params(p);
    q.recursive = true;
    q.limit = Some(p.i64("limit").unwrap_or(20).clamp(1, 200));
    q.start = 0;
    q.sort_by = vec!["datecreated".into()];
    q.desc = vec![true];
    q.total = false;
    if q.include.is_empty() {
        // Grouped (the default): whole movies and series. Ungrouped: the individual items.
        q.include = if p.bool("groupitems").unwrap_or(true) {
            vec!["movie".into(), "series".into()]
        } else {
            vec!["movie".into(), "episode".into()]
        };
    }
    q
}

pub async fn latest(
    State(st): State<JfState>,
    a: Auth,
    p: Params,
) -> JfResult<Json<Vec<BaseItemDto>>> {
    let profile = profile_for(&st, &a, p.get("userid")).await?;
    Ok(Json(list(&st, profile, &latest_query(&p)).await?.items))
}

pub async fn latest_legacy(
    State(st): State<JfState>,
    a: Auth,
    Path(uid): Path<String>,
    mut p: Params,
) -> JfResult<Json<Vec<BaseItemDto>>> {
    p.0.push(("userid".into(), uid));
    latest(State(st), a, p).await
}

pub async fn resume(
    State(st): State<JfState>,
    a: Auth,
    p: Params,
) -> JfResult<Json<BaseItemDtoQueryResult>> {
    let profile = profile_for(&st, &a, p.get("userid")).await?;
    let mut q = ItemsQuery::from_params(&p);
    q.recursive = true;
    q.filters.insert("isresumable".into());
    q.sort_by = vec!["dateplayed".into()];
    q.desc = vec![true];
    if q.include.is_empty() {
        q.include = vec!["movie".into(), "episode".into()];
    }
    Ok(Json(list(&st, profile, &q).await?))
}

pub async fn resume_legacy(
    State(st): State<JfState>,
    a: Auth,
    Path(uid): Path<String>,
    mut p: Params,
) -> JfResult<Json<BaseItemDtoQueryResult>> {
    p.0.push(("userid".into(), uid));
    resume(State(st), a, p).await
}

pub async fn next_up(
    State(st): State<JfState>,
    a: Auth,
    p: Params,
) -> JfResult<Json<BaseItemDtoQueryResult>> {
    let profile = profile_for(&st, &a, p.get("userid")).await?;
    let series = p.guid("seriesid").and_then(|g| match ids::parse(g) {
        Some((IdKind::Title, id)) => Some(id as i64),
        _ => None,
    });
    let library = p.guid("parentid").and_then(|g| match ids::parse(g) {
        Some((IdKind::Library, id)) => Some(id as i64),
        _ => None,
    });
    let limit = p.i64("limit").unwrap_or(24).clamp(1, 200);
    let start = p.i64("startindex").unwrap_or(0).max(0);
    let found = query::next_up(st.pool(), profile, series, library, limit + start).await?;
    let ids: Vec<i64> = found.into_iter().skip(start as usize).collect();
    let rows = store::items_by_ids(st.pool(), profile, &ids).await?;
    let items = build_dtos(&st, &rows, &p.set("fields"), false).await?;
    let n = items.len() as i64;
    Ok(Json(dto::query_result(items, n + start, start)))
}

// ---- seasons, episodes ----------------------------------------------------------------------

pub async fn seasons(
    State(st): State<JfState>,
    a: Auth,
    Path(id): Path<String>,
    p: Params,
) -> JfResult<Json<BaseItemDtoQueryResult>> {
    let profile = profile_for(&st, &a, p.get("userid")).await?;
    let mut q = ItemsQuery::from_params(&p);
    q.parent = Some(
        id.parse()
            .map_err(|_| JfError::not_found("no such series"))?,
    );
    q.recursive = false;
    q.include.clear();
    Ok(Json(list(&st, profile, &q).await?))
}

pub async fn episodes(
    State(st): State<JfState>,
    a: Auth,
    Path(id): Path<String>,
    p: Params,
) -> JfResult<Json<BaseItemDtoQueryResult>> {
    let profile = profile_for(&st, &a, p.get("userid")).await?;
    let mut q = ItemsQuery::from_params(&p);
    q.parent = Some(
        id.parse()
            .map_err(|_| JfError::not_found("no such series"))?,
    );
    q.recursive = true;
    q.include = vec!["episode".into()];
    q.sort_by.clear();
    if let Some(season) = p.guid("seasonid") {
        q.parent = Some(season);
        q.recursive = false;
    } else if let Some(n) = p.i64("season") {
        q.parent_index_number = Some(n as i32);
    }
    // `startItemId`: the list starts at that episode.
    let start_item = p.guid("startitemid").and_then(|g| match ids::parse(g) {
        Some((IdKind::Title, id)) => Some(id as i64),
        _ => None,
    });
    let (limit, start) = (q.limit, q.start);
    if start_item.is_some() {
        q.limit = None;
        q.start = 0;
    }
    let scope = query::resolve_scope(st.pool(), &q).await?;
    let (mut ids, mut total) = query::run(st.pool(), profile, &q, &scope, &st.catalog).await?;
    if let Some(item) = start_item {
        let from = ids.iter().position(|i| *i == item).unwrap_or(0);
        ids.drain(..from);
        total = ids.len() as i64;
        let skip = (start as usize).min(ids.len());
        ids.drain(..skip);
        if let Some(l) = limit {
            ids.truncate(l as usize);
        }
    }
    let rows = store::items_by_ids(st.pool(), profile, &ids).await?;
    let items = build_dtos(&st, &rows, &q.fields, false).await?;
    Ok(Json(dto::query_result(items, total, start)))
}

// ---- search ---------------------------------------------------------------------------------

pub async fn search_hints(
    State(st): State<JfState>,
    a: Auth,
    p: Params,
) -> JfResult<Json<SearchHintResult>> {
    let profile = profile_for(&st, &a, p.get("userid")).await?;
    let term = p
        .get("searchterm")
        .ok_or_else(|| JfError::bad_request("searchTerm is required"))?
        .to_owned();
    let mut q = ItemsQuery::from_params(&p);
    q.search = Some(term.clone());
    q.recursive = true;
    q.parent = None;
    q.limit = Some(p.i64("limit").unwrap_or(20).clamp(1, 100));
    q.start = p.i64("startindex").unwrap_or(0).max(0);
    let res = list(&st, profile, &q).await?;
    Ok(Json(SearchHintResult {
        search_hints: res
            .items
            .iter()
            .map(|d| dto::search_hint(d, &term))
            .collect(),
        total_record_count: res.total_record_count,
    }))
}
