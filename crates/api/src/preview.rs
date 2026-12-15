//! A page for something the library doesn't have: `GET /tmdb/{movie|tv}/{id}` answers with what
//! TMDB knows about it, shaped like a library title's detail (the same names for the same things),
//! plus `titleId` when the library does have it after all. Requests and a show's seasons with
//! their episodes come from `/requests/for/{media}/{id}` and `/requests/shows/{id}/seasons`.

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde_json::{json, Value};
use tachyon_metadata::TmdbClient;

use crate::people::{CreditDto, TitleFacts, TrailerDto};
use crate::{ApiError, ApiState, Authed};

pub(crate) fn router() -> Router<ApiState> {
    Router::new().route("/tmdb/:media/:id", get(preview))
}

const CAST: usize = 20;
const CREW: usize = 12;
const MORE: usize = 12;

fn credit(
    tmdb: &TmdbClient,
    name: &str,
    photo: Option<&str>,
    character: Option<&str>,
    job: Option<&str>,
) -> CreditDto {
    CreditDto {
        person_id: None,
        name: name.to_owned(),
        photo: photo.map(|p| tmdb.image_url("w185", p)),
        character: character.filter(|c| !c.is_empty()).map(str::to_owned),
        job: job.map(str::to_owned),
    }
}

async fn preview(
    State(state): State<ApiState>,
    a: Authed,
    Path((media, id)): Path<(String, i64)>,
) -> Result<Json<Value>, ApiError> {
    if media != "movie" && media != "tv" {
        return Err(ApiError::bad_request("media is movie or tv"));
    }
    let tmdb = state
        .enricher
        .as_deref()
        .map(|e| e.tmdb())
        .ok_or_else(|| ApiError::unavailable("TMDB isn't set up"))?;
    let tv = media == "tv";
    let d = if tv {
        tmdb.tv(id).await
    } else {
        tmdb.movie(id).await
    }
    .map_err(|e| {
        if e.is_not_found() {
            ApiError::not_found("TMDB has nothing for that")
        } else {
            ApiError::bad_gateway(&format!("TMDB: {e}"))
        }
    })?;

    let cast: Vec<CreditDto> = d
        .top_cast(CAST)
        .into_iter()
        .map(|c| {
            credit(
                tmdb,
                &c.name,
                c.profile_path.as_deref(),
                c.character.as_deref(),
                None,
            )
        })
        .collect();
    let mut crew: Vec<CreditDto> = Vec::new();
    for p in &d.created_by {
        crew.push(credit(
            tmdb,
            &p.name,
            p.profile_path.as_deref(),
            None,
            Some("Creator"),
        ));
    }
    for c in d.credits.iter().flat_map(|c| c.crew.iter()) {
        let job = c.job.as_deref().unwrap_or("");
        if tachyon_metadata::tmdb::crew_role(job).is_some()
            && !crew
                .iter()
                .any(|x| x.name == c.name && x.job.as_deref() == Some(job))
        {
            crew.push(credit(
                tmdb,
                &c.name,
                c.profile_path.as_deref(),
                None,
                Some(job),
            ));
        }
    }
    crew.truncate(CREW);
    let trailers: Vec<TrailerDto> = d
        .trailers(6)
        .into_iter()
        .map(|v| TrailerDto {
            key: v.key.clone(),
            name: v.name.clone(),
            kind: v.kind.clone(),
        })
        .collect();
    let names = |v: &[tachyon_metadata::tmdb::Named]| -> Vec<String> {
        v.iter()
            .map(|n| n.name.clone())
            .filter(|n| !n.is_empty())
            .collect()
    };
    let mut countries = d.origin_country.clone();
    if countries.is_empty() {
        countries = d.country_codes();
    }
    let facts = TitleFacts {
        tagline: d.tagline.clone().filter(|t| !t.is_empty()),
        status: d.status.clone().filter(|t| !t.is_empty()),
        networks: names(&d.networks),
        studios: names(&d.production_companies),
        original_language: d.original_language.clone().filter(|t| !t.is_empty()),
        spoken_languages: d.spoken_language_codes(),
        countries,
        imdb_id: d.imdb(),
        tmdb_id: Some(d.id),
    };
    let rating = d
        .vote_average
        .filter(|r| *r > 0.0)
        .map(|r| (r * 10.0).round() / 10.0);
    let seasons: Vec<Value> = d
        .seasons
        .iter()
        .filter(|s| s.season_number > 0)
        .map(|s| {
            json!({
                "number": s.season_number,
                "name": s.name,
                "overview": s.overview.as_deref().filter(|o| !o.is_empty()),
                "airDate": s.air_date,
                "episodeCount": s.episode_count,
                "poster": s.poster_path.as_deref().map(|p| tmdb.image_url("w342", p)),
            })
        })
        .collect();

    // What the library already has: this title, and which of the recommendations.
    let more = tmdb
        .get_json(&format!("/{media}/{id}/recommendations"), &[])
        .await
        .ok()
        .and_then(|v| v.get("results").and_then(Value::as_array).cloned())
        .unwrap_or_default();
    let more: Vec<&Value> = more
        .iter()
        .filter(|m| m.get("id").and_then(Value::as_i64).is_some())
        .take(MORE)
        .collect();
    let mut asked: Vec<i64> = more
        .iter()
        .filter_map(|m| m.get("id").and_then(Value::as_i64))
        .collect();
    asked.push(id);
    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT DISTINCT ON (tmdb_id) tmdb_id, id FROM titles
          WHERE kind = $1 AND tmdb_id = ANY($2) ORDER BY tmdb_id, id",
    )
    .bind(if tv { "show" } else { "movie" })
    .bind(&asked)
    .fetch_all(state.catalog.pool())
    .await?;
    let have = |tmdb_id: i64| {
        rows.iter()
            .find(|(t, _)| *t == tmdb_id)
            .map(|(_, t)| t.to_string())
    };
    // Only what this caller can open.
    let visible: std::collections::HashSet<String> = state
        .qa(&a)
        .await?
        .visible(rows.iter().map(|(_, t)| *t).collect())
        .await?
        .into_iter()
        .map(|t| t.to_string())
        .collect();
    let have = |t: i64| have(t).filter(|id| visible.contains(id));
    let more_like_this: Vec<Value> = more
        .iter()
        .map(|m| {
            let mid = m.get("id").and_then(Value::as_i64).unwrap_or_default();
            let s = |k: &str| m.get(k).and_then(Value::as_str).filter(|s| !s.is_empty());
            json!({
                "mediaType": media,
                "tmdbId": mid,
                "title": s("title").or(s("name")),
                "year": tachyon_metadata::tmdb::year_of(s("release_date").or(s("first_air_date"))),
                "poster": s("poster_path").map(|p| tmdb.image_url("w342", p)),
                "titleId": have(mid),
            })
        })
        .collect();

    let logo = d
        .images
        .as_ref()
        .and_then(|i| tachyon_metadata::tmdb::best_image(&i.logos))
        .map(|l| tmdb.image_url("w500", &l.file_path));
    Ok(Json(json!({
        "mediaType": media,
        "tmdbId": d.id,
        "titleId": have(id),
        "title": d.display_name(),
        "originalTitle": d.original_title.as_deref().or(d.original_name.as_deref()).filter(|o| *o != d.display_name()),
        "year": tachyon_metadata::tmdb::year_of(d.date()),
        "overview": d.overview.as_deref().filter(|o| !o.is_empty()),
        "genres": names(&d.genres),
        "runtimeMs": d.runtime_ms(),
        "firstAired": d.date(),
        "lastAired": d.last_air_date.as_deref().filter(|x| !x.is_empty()),
        "seasonCount": tv.then_some(seasons.len()),
        "episodeCount": d.number_of_episodes,
        "rating": rating,
        "ratings": { "tmdb": rating },
        "certifications": d.certifications(),
        "keywords": d.keyword_names(),
        "poster": d.poster_path.as_deref().map(|p| tmdb.image_url("w500", p)),
        "backdrop": d.backdrop_path.as_deref().map(|p| tmdb.image_url("w1280", p)),
        "logo": logo,
        "cast": cast,
        "crew": crew,
        "trailers": trailers,
        "facts": facts,
        "seasons": seasons,
        "moreLikeThis": more_like_this,
    })))
}
