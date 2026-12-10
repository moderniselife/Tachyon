//! Played and favorite state: the new `UserPlayedItems`/`UserFavoriteItems` routes and the legacy
//! `/Users/{userId}/...` ones. Every call answers with the resulting `UserItemDataDto`.

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::Json;
use serde_json::Value;
use tachyon_catalog::{ProfileId, TitleId};
use tachyon_jellyfin_api::UserItemDataDto;

use super::json_value;
use super::library::profile_for;
use crate::auth::Auth;
use crate::dto;
use crate::error::{JfError, JfResult};
use crate::ids;
use crate::params::Params;
use crate::store;
use crate::JfState;

async fn data_of(st: &JfState, profile: i64, title: i64) -> JfResult<UserItemDataDto> {
    let row = store::item_by_id(st.pool(), profile, title)
        .await?
        .ok_or_else(|| JfError::not_found("no such item"))?;
    Ok(dto::user_data(&row))
}

async fn existing(st: &JfState, id: &str) -> JfResult<i64> {
    let title = ids::parse_title(id).ok_or_else(|| JfError::not_found("no such item"))?;
    store::title_kind(st.pool(), title)
        .await?
        .ok_or_else(|| JfError::not_found("no such item"))?;
    Ok(title)
}

async fn set_played(
    st: &JfState,
    a: &Auth,
    uid: Option<&str>,
    id: &str,
    played: bool,
) -> JfResult<Json<UserItemDataDto>> {
    let title = existing(st, id).await?;
    let profile = profile_for(st, a, uid).await?;
    store::set_played_tree(st.pool(), profile, title, played).await?;
    Ok(Json(data_of(st, profile, title).await?))
}

async fn set_favorite(
    st: &JfState,
    a: &Auth,
    uid: Option<&str>,
    id: &str,
    favorite: bool,
) -> JfResult<Json<UserItemDataDto>> {
    let title = existing(st, id).await?;
    let profile = profile_for(st, a, uid).await?;
    store::set_favorite(st.pool(), profile, title, favorite).await?;
    Ok(Json(data_of(st, profile, title).await?))
}

pub async fn mark_played(
    State(st): State<JfState>,
    a: Auth,
    Path(id): Path<String>,
    p: Params,
) -> JfResult<Json<UserItemDataDto>> {
    set_played(&st, &a, p.get("userid"), &id, true).await
}

pub async fn mark_unplayed(
    State(st): State<JfState>,
    a: Auth,
    Path(id): Path<String>,
    p: Params,
) -> JfResult<Json<UserItemDataDto>> {
    set_played(&st, &a, p.get("userid"), &id, false).await
}

pub async fn mark_played_legacy(
    State(st): State<JfState>,
    a: Auth,
    Path((uid, id)): Path<(String, String)>,
) -> JfResult<Json<UserItemDataDto>> {
    set_played(&st, &a, Some(&uid), &id, true).await
}

pub async fn mark_unplayed_legacy(
    State(st): State<JfState>,
    a: Auth,
    Path((uid, id)): Path<(String, String)>,
) -> JfResult<Json<UserItemDataDto>> {
    set_played(&st, &a, Some(&uid), &id, false).await
}

pub async fn favorite(
    State(st): State<JfState>,
    a: Auth,
    Path(id): Path<String>,
    p: Params,
) -> JfResult<Json<UserItemDataDto>> {
    set_favorite(&st, &a, p.get("userid"), &id, true).await
}

pub async fn unfavorite(
    State(st): State<JfState>,
    a: Auth,
    Path(id): Path<String>,
    p: Params,
) -> JfResult<Json<UserItemDataDto>> {
    set_favorite(&st, &a, p.get("userid"), &id, false).await
}

pub async fn favorite_legacy(
    State(st): State<JfState>,
    a: Auth,
    Path((uid, id)): Path<(String, String)>,
) -> JfResult<Json<UserItemDataDto>> {
    set_favorite(&st, &a, Some(&uid), &id, true).await
}

pub async fn unfavorite_legacy(
    State(st): State<JfState>,
    a: Auth,
    Path((uid, id)): Path<(String, String)>,
) -> JfResult<Json<UserItemDataDto>> {
    set_favorite(&st, &a, Some(&uid), &id, false).await
}

/// `POST /UserItems/{id}/UserData` (Findroid): `Played`, `IsFavorite` and `PlaybackPositionTicks` are applied.
async fn update_data(
    st: &JfState,
    a: &Auth,
    uid: Option<&str>,
    id: &str,
    body: &Bytes,
) -> JfResult<Json<UserItemDataDto>> {
    let title = existing(st, id).await?;
    let profile = profile_for(st, a, uid).await?;
    let v = json_value(body);
    if let Some(played) = v["Played"].as_bool() {
        store::set_played_tree(st.pool(), profile, title, played).await?;
    }
    if let Some(fav) = v["IsFavorite"].as_bool() {
        store::set_favorite(st.pool(), profile, title, fav).await?;
    }
    if let Some(ticks) = v["PlaybackPositionTicks"].as_i64().or_else(|| {
        v["PlaybackPositionTicks"]
            .as_str()
            .and_then(|s| s.parse().ok())
    }) {
        if v["Played"] != Value::Bool(true) {
            let row = store::item_by_id(st.pool(), profile, title).await?;
            if row.is_some_and(|r| {
                matches!(r.kind.as_str(), "movie" | "episode") && r.played != Some(true)
            }) {
                st.catalog
                    .set_watch_state(
                        ProfileId(profile),
                        TitleId(title),
                        tachyon_jellyfin_api::ticks_to_ms(ticks).max(0),
                        false,
                    )
                    .await?;
            }
        }
    }
    Ok(Json(data_of(st, profile, title).await?))
}

pub async fn update(
    State(st): State<JfState>,
    a: Auth,
    Path(id): Path<String>,
    p: Params,
    body: Bytes,
) -> JfResult<Json<UserItemDataDto>> {
    update_data(&st, &a, p.get("userid"), &id, &body).await
}

pub async fn update_legacy(
    State(st): State<JfState>,
    a: Auth,
    Path((uid, id)): Path<(String, String)>,
    body: Bytes,
) -> JfResult<Json<UserItemDataDto>> {
    update_data(&st, &a, Some(&uid), &id, &body).await
}
