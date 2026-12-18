//! Titles a profile wants that the library doesn't have yet: "My List" on a Top 10 title that
//! isn't here, or "Notify me" on something another person already requested. When the title
//! arrives it moves onto the profile's watchlist and the account gets a notification.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::error::ApiError;
use crate::{ApiState, Authed};

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/wanted", get(list))
        .route("/wanted/:media_type/:tmdb_id", put(add).delete(remove))
}

fn media(m: &str) -> Result<&'static str, ApiError> {
    match m {
        "movie" => Ok("movie"),
        "tv" | "show" => Ok("tv"),
        _ => Err(ApiError::bad_request("mediaType must be movie or tv")),
    }
}

/// The library's title for a TMDB id, if it has one that plays.
pub(crate) async fn in_library(
    pool: &PgPool,
    media_type: &str,
    tmdb_id: i64,
) -> Result<Option<i64>, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM titles WHERE tmdb_id = $1 AND kind = $2 AND playable ORDER BY id LIMIT 1",
    )
    .bind(tmdb_id)
    .bind(if media_type == "movie" {
        "movie"
    } else {
        "show"
    })
    .fetch_optional(pool)
    .await?)
}

async fn list(State(state): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    type R = (
        String,
        i64,
        String,
        Option<i32>,
        Option<String>,
        chrono::DateTime<chrono::Utc>,
    );
    let rows: Vec<R> = sqlx::query_as(
        "SELECT media_type, tmdb_id, title, year, poster, created_at FROM wanted_titles
             WHERE profile_id = $1 ORDER BY created_at DESC LIMIT 200",
    )
    .bind(a.profile.0)
    .fetch_all(state.catalog.pool())
    .await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|r| {
            json!({ "mediaType": r.0, "tmdbId": r.1, "title": r.2, "year": r.3, "poster": r.4, "createdAt": r.5 })
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct AddBody {
    title: Option<String>,
    year: Option<i32>,
    poster: Option<String>,
}

/// Puts a title on the profile's list. Already in the library: it goes straight on the
/// watchlist (`{ "titleId": … }`); otherwise it waits here (`{ "wanted": true }`).
async fn add(
    State(state): State<ApiState>,
    a: Authed,
    Path((m, tmdb_id)): Path<(String, i64)>,
    body: Option<Json<AddBody>>,
) -> Result<Json<Value>, ApiError> {
    let m = media(&m)?;
    let pool = state.catalog.pool();
    if let Some(id) = in_library(pool, m, tmdb_id).await? {
        // A title this profile can't open (its language filter, library limits or age rating
        // hide it) is, to this profile, not in the library: the title page says so and offers
        // "Notify me", so it waits on the list like any other title that isn't here.
        match state
            .qa(&a)
            .await?
            .check_title(tachyon_catalog::TitleId(id))
            .await
        {
            Ok(()) => {
                sqlx::query("INSERT INTO user_watchlist (profile_id, title_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
                    .bind(a.profile.0)
                    .bind(id)
                    .execute(pool)
                    .await?;
                return Ok(Json(json!({ "titleId": id.to_string() })));
            }
            Err(e) if e.status == StatusCode::NOT_FOUND => {}
            Err(e) => return Err(e),
        }
    }
    let b = body.map(|b| b.0).unwrap_or_default();
    let (title, year, poster) = match b.title.filter(|t| !t.trim().is_empty()) {
        Some(t) => (t, b.year, b.poster),
        None => details(&state, m, tmdb_id).await?,
    };
    add_row(
        pool,
        a.profile.0,
        m,
        tmdb_id,
        &title,
        year,
        poster.as_deref(),
    )
    .await?;
    Ok(Json(json!({ "wanted": true })))
}

pub(crate) async fn add_row(
    pool: &PgPool,
    profile: i64,
    media_type: &str,
    tmdb_id: i64,
    title: &str,
    year: Option<i32>,
    poster: Option<&str>,
) -> Result<(), ApiError> {
    // only a picture from TMDB: this is shown to the profile later
    let poster = poster.filter(|p| p.starts_with("https://image.tmdb.org/"));
    sqlx::query(
        "INSERT INTO wanted_titles (profile_id, media_type, tmdb_id, title, year, poster) VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (profile_id, media_type, tmdb_id) DO NOTHING",
    )
    .bind(profile)
    .bind(media_type)
    .bind(tmdb_id)
    .bind(title.chars().take(300).collect::<String>())
    .bind(year)
    .bind(poster)
    .execute(pool)
    .await?;
    Ok(())
}

async fn details(
    state: &ApiState,
    m: &str,
    tmdb_id: i64,
) -> Result<(String, Option<i32>, Option<String>), ApiError> {
    let tmdb = state
        .enricher
        .as_deref()
        .map(|e| e.tmdb())
        .ok_or_else(|| ApiError::bad_request("TMDB isn't set up on this server"))?;
    let v = tmdb
        .get_json(&format!("/{m}/{tmdb_id}"), &[])
        .await
        .map_err(|_| ApiError::not_found("TMDB has no such title"))?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).filter(|x| !x.is_empty());
    let title = s("title")
        .or_else(|| s("name"))
        .ok_or_else(|| ApiError::not_found("TMDB has no such title"))?
        .to_string();
    let year = s("release_date")
        .or_else(|| s("first_air_date"))
        .and_then(|d| d.get(..4)?.parse().ok());
    let poster = s("poster_path").map(|p| tmdb.image_url("w342", p));
    Ok((title, year, poster))
}

async fn remove(
    State(state): State<ApiState>,
    a: Authed,
    Path((m, tmdb_id)): Path<(String, i64)>,
) -> Result<StatusCode, ApiError> {
    let m = media(&m)?;
    sqlx::query(
        "DELETE FROM wanted_titles WHERE profile_id = $1 AND media_type = $2 AND tmdb_id = $3",
    )
    .bind(a.profile.0)
    .bind(m)
    .bind(tmdb_id)
    .execute(state.catalog.pool())
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// What the profile wants of these TMDB ids (`(is_show, tmdb id)`).
pub(crate) async fn wanted_of(
    pool: &PgPool,
    profile: i64,
) -> Result<std::collections::HashSet<(bool, i64)>, ApiError> {
    let rows: Vec<(String, i64)> =
        sqlx::query_as("SELECT media_type, tmdb_id FROM wanted_titles WHERE profile_id = $1")
            .bind(profile)
            .fetch_all(pool)
            .await?;
    Ok(rows.into_iter().map(|(m, t)| (m == "tv", t)).collect())
}

/// Moves what has arrived onto watchlists and tells each account (run by the requests worker).
pub(crate) async fn arrivals(pool: &PgPool) -> Result<(), ApiError> {
    type R = (
        i64,
        i64,
        String,
        i64,
        String,
        Option<String>,
        i64,
        String,
        bool,
    );
    let rows: Vec<R> = sqlx::query_as(
        "SELECT w.profile_id, p.user_id, w.media_type, w.tmdb_id, w.title, w.poster, t.id, p.name,
                -- their own request for it tells them already
                EXISTS (SELECT 1 FROM media_requests r WHERE r.user_id = p.user_id AND (r.profile_id = p.id OR ($1 AND r.profile_id IS NOT NULL)) AND r.media_type = w.media_type AND r.tmdb_id = w.tmdb_id)
         FROM wanted_titles w
         JOIN profiles p ON p.id = w.profile_id
         JOIN LATERAL (SELECT id FROM titles t WHERE t.tmdb_id = w.tmdb_id AND t.playable AND NOT t.lang_hidden
                         AND t.kind = CASE w.media_type WHEN 'movie' THEN 'movie' ELSE 'show' END ORDER BY id LIMIT 1) t ON true
         LIMIT 200",
    )
    .bind(crate::reqperm::defaults(pool).await?.per_account)
    .fetch_all(pool)
    .await?;
    for (profile, user, m, tmdb_id, title, poster, title_id, profile_name, requested) in rows {
        sqlx::query("INSERT INTO user_watchlist (profile_id, title_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
            .bind(profile)
            .bind(title_id)
            .execute(pool)
            .await?;
        sqlx::query(
            "DELETE FROM wanted_titles WHERE profile_id = $1 AND media_type = $2 AND tmdb_id = $3",
        )
        .bind(profile)
        .bind(&m)
        .bind(tmdb_id)
        .execute(pool)
        .await?;
        if requested {
            continue;
        }
        let mut ev = crate::notify::Event {
            kind: "list_available".into(),
            subject: format!("Here now: {title}"),
            message: format!("{title} is in the library and on {profile_name}'s list."),
            link: Some(format!("/title/{title_id}")),
            image: poster,
            recipients: vec![user],
            actor: None,
            vars: Default::default(),
            raw_body: None,
        };
        for (k, v) in [
            ("media_type", m.clone()),
            ("media_tmdbid", tmdb_id.to_string()),
            ("media_title", title.clone()),
        ] {
            ev.vars.insert(k.into(), v);
        }
        crate::notify::emit(pool, ev).await;
    }
    Ok(())
}
