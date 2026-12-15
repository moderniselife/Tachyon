//! A trailer for any movie or show in the library: the one TMDB lists, else TMDB asked again,
//! else a YouTube search ("Title 2019 official trailer"). What's found is kept on the title, so
//! the next look is instant (a miss is remembered for a week).

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use chrono::Utc;
use serde_json::{json, Value};

use crate::error::ApiError;
use crate::{ApiState, Authed};

pub(crate) fn router() -> Router<ApiState> {
    Router::new().route("/titles/:id/trailer", get(trailer))
}

/// The best YouTube video of a TMDB `/videos` answer: official trailers first.
pub fn best_tmdb_video(v: &Value) -> Option<(String, String, String)> {
    let vids = v.get("results").and_then(Value::as_array)?;
    let s = |x: &Value, k: &str| x.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    vids.iter()
        .filter(|x| s(x, "site") == "YouTube" && !s(x, "key").is_empty())
        .max_by_key(|x| {
            (s(x, "type") == "Trailer") as i32 * 10
                + (s(x, "type") == "Teaser") as i32 * 3
                + x.get("official").and_then(Value::as_bool).unwrap_or(false) as i32
        })
        .map(|x| {
            (
                s(x, "key"),
                s(x, "name"),
                if s(x, "type").is_empty() {
                    "Trailer".into()
                } else {
                    s(x, "type")
                },
            )
        })
}

/// A search hit that looks like this title's trailer: "trailer" in the name, and short.
pub fn looks_like_trailer(video_title: &str, title: &str, seconds: Option<f64>) -> bool {
    let t = video_title.to_lowercase();
    let words: Vec<String> = title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 2)
        .map(str::to_string)
        .collect();
    (t.contains("trailer") || t.contains("teaser"))
        && seconds.is_none_or(|s| s > 20.0 && s < 600.0)
        && (words.is_empty() || words.iter().any(|w| t.contains(w)))
}

async fn trailer(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = crate::parse_id(&id)?;
    state.qa(&a).await?.check_title(id).await?;
    let pool = state.catalog.pool();
    type Row = (String, String, Option<i32>, Option<i64>, Value);
    let row: Option<Row> =
        sqlx::query_as("SELECT kind, name, year, tmdb_id, metadata FROM titles WHERE id = $1")
            .bind(id.0)
            .fetch_optional(pool)
            .await?;
    let Some((kind, name, year, tmdb_id, meta)) = row else {
        return Err(ApiError::not_found("no such title"));
    };
    if kind != "movie" && kind != "show" {
        return Err(ApiError::bad_request("trailers are for movies and shows"));
    }
    // already known
    if let Some(v) = meta
        .get("videos")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
    {
        if let Some(k) = v.get("key").and_then(Value::as_str) {
            return Ok(Json(
                json!({ "key": k, "name": v.get("name"), "type": v.get("type") }),
            ));
        }
    }
    // looked for lately and not found
    let checked = meta
        .get("trailerCheckedAt")
        .and_then(Value::as_str)
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok());
    if checked.is_some_and(|c| Utc::now().signed_duration_since(c) < chrono::Duration::days(7)) {
        return Err(ApiError::not_found("no trailer found for this one"));
    }
    let mut found: Option<(String, String, String)> = None;
    if let (Some(tmdb), Some(tid)) = (state.enricher.as_deref().map(|e| e.tmdb()), tmdb_id) {
        let media = if kind == "movie" { "movie" } else { "tv" };
        if let Ok(v) = tmdb
            .get_json(
                &format!("/{media}/{tid}/videos"),
                &[("include_video_language", "en,null")],
            )
            .await
        {
            found = best_tmdb_video(&v);
        }
    }
    if found.is_none() {
        if let Some(yt) = state.youtube.as_deref() {
            let q = match year {
                Some(y) => format!("{name} {y} official trailer"),
                None => format!("{name} official trailer"),
            };
            if let Ok(r) = yt.search(&q, None, 6).await {
                found = r
                    .value
                    .entries
                    .iter()
                    .find(|e| looks_like_trailer(&e.title, &name, e.duration))
                    .map(|e| (e.id.clone(), e.title.clone(), "Trailer".to_string()));
            }
        }
    }
    match found {
        Some((key, vname, vtype)) => {
            let _ = sqlx::query(
                "UPDATE titles SET metadata = jsonb_set(metadata, '{videos}', $2) WHERE id = $1",
            )
            .bind(id.0)
            .bind(json!([{ "key": key, "name": vname, "type": vtype, "site": "YouTube" }]))
            .execute(pool)
            .await;
            Ok(Json(json!({ "key": key, "name": vname, "type": vtype })))
        }
        None => {
            let _ = sqlx::query(
                "UPDATE titles SET metadata = jsonb_set(metadata, '{trailerCheckedAt}', to_jsonb($2::text)) WHERE id = $1",
            )
            .bind(id.0)
            .bind(Utc::now().to_rfc3339())
            .execute(pool)
            .await;
            Err(ApiError::not_found("no trailer found for this one"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_trailers_first() {
        let v = json!({"results": [
            {"site": "YouTube", "key": "a", "type": "Featurette", "name": "x"},
            {"site": "Vimeo", "key": "b", "type": "Trailer"},
            {"site": "YouTube", "key": "c", "type": "Trailer", "official": true, "name": "Official Trailer"},
            {"site": "YouTube", "key": "d", "type": "Trailer", "official": false}
        ]});
        assert_eq!(best_tmdb_video(&v).unwrap().0, "c");
        assert!(best_tmdb_video(&json!({"results": []})).is_none());
    }

    #[test]
    fn search_hits_must_look_like_the_trailer() {
        assert!(looks_like_trailer(
            "Danger Mouse (1981) - Official Trailer",
            "Danger Mouse",
            Some(95.0)
        ));
        assert!(!looks_like_trailer(
            "Danger Mouse full episode",
            "Danger Mouse",
            Some(1300.0)
        ));
        assert!(!looks_like_trailer(
            "Some other show trailer",
            "Danger Mouse",
            Some(90.0)
        ));
        assert!(!looks_like_trailer(
            "Danger Mouse trailer (10 hours)",
            "Danger Mouse",
            Some(36000.0)
        ));
    }
}
