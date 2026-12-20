//! People and the rest of the deeper TMDB metadata on title pages: cast and crew, trailers,
//! keywords, ratings, "more like this", the collection a film belongs to, and `/people/{id}`.

use std::collections::{HashMap, HashSet};

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tachyon_catalog::ProfileId;

use crate::collections::CollectionRow;
use crate::dto::TitleCard;
use crate::queries::{PLAYABLE, Q};
use crate::{ApiError, ApiState, Authed};

/// Most titles in "more like this".
const MORE_LIKE_THIS: usize = 20;
/// Most "not in library" credits on a person page.
const NOT_IN_LIBRARY_LIMIT: usize = 120;

/// A cast or crew entry of a title.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CreditDto {
    /// Tachyon person id (`GET /people/{id}`); null for credits not yet linked to a person.
    pub person_id: Option<String>,
    pub name: String,
    pub photo: Option<String>,
    /// Role played (cast only).
    pub character: Option<String>,
    /// Director, Writer, Screenplay, Creator, ... (crew only).
    pub job: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrailerDto {
    /// YouTube video id; play it from `https://www.youtube-nocookie.com/embed/{key}`.
    pub key: String,
    pub name: String,
    /// `Trailer` or `Teaser`.
    #[serde(rename = "type")]
    pub kind: String,
}

/// IMDb, Rotten Tomatoes and Metacritic (from OMDb, when configured).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct RatingsDto {
    /// TMDB's audience score out of 10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmdb: Option<f64>,
    pub imdb: Option<f64>,
    pub imdb_votes: Option<i64>,
    pub rotten_tomatoes: Option<i64>,
    pub metacritic: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CollectionLink {
    /// Tachyon collection id (`GET /collections/{id}`).
    pub id: String,
    pub name: String,
}

/// The "about" facts of a movie or show: from TMDB, for the library's titles (stored by
/// enrichment) and for titles the library doesn't have (`/tmdb/{media}/{id}`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct TitleFacts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tagline: Option<String>,
    /// Returning Series, Ended, Released, ...
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub networks: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub studios: Vec<String>,
    /// ISO 639-1 code of the original language (`en`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_language: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spoken_languages: Vec<String>,
    /// ISO 3166-1 codes of the countries it comes from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub countries: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imdb_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmdb_id: Option<i64>,
}

impl TitleFacts {
    /// From a library title's stored metadata.
    pub(crate) fn from_meta(meta: &Value, tmdb_id: Option<i64>) -> Self {
        let text = |k: &str| {
            meta.get(k)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let list = |k: &str| -> Vec<String> {
            meta.get(k)
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default()
        };
        TitleFacts {
            tagline: text("tagline"),
            status: text("status"),
            networks: list("networks"),
            studios: list("studios"),
            original_language: text("originalLanguage"),
            spoken_languages: list("spokenLanguages"),
            countries: list("originCountry"),
            imdb_id: text("imdbId"),
            tmdb_id,
        }
    }
}

/// A title with no per-country list (imported, or edited by hand) still has its one stored
/// `contentRating`: show it under "XX" (country unknown), which every app falls back to.
fn add_stored_rating(certs: &mut std::collections::BTreeMap<String, String>, meta: &Value) {
    if !certs.values().any(|v| !v.is_empty()) {
        if let Some(r) = meta
            .get("contentRating")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            certs.insert("XX".into(), r.to_owned());
        }
    }
}

/// Everything extra on a movie's or show's detail.
#[derive(Debug, Default)]
pub(crate) struct DetailExtras {
    pub cast: Vec<CreditDto>,
    pub crew: Vec<CreditDto>,
    pub keywords: Vec<String>,
    pub trailers: Vec<TrailerDto>,
    pub ratings: Option<RatingsDto>,
    pub collection: Option<CollectionLink>,
    pub more_like_this: Vec<TitleCard>,
    pub logo: Option<String>,
    pub clearart: Option<String>,
    pub banner: Option<String>,
    pub certifications: std::collections::BTreeMap<String, String>,
    pub original_title: Option<String>,
    pub localized_title: Option<String>,
    pub facts: TitleFacts,
}

#[derive(sqlx::FromRow)]
struct CreditRow {
    person_id: i64,
    name: String,
    photo: Option<String>,
    role: String,
    character: Option<String>,
    job: Option<String>,
}

/// (title id, role, character, job, name, year, kind) of a credit on a title in the library.
type OwnCredit = (
    i64,
    String,
    Option<String>,
    Option<String>,
    String,
    Option<i32>,
    String,
);

impl Q<'_> {
    pub(crate) async fn detail_extras(
        &self,
        id: i64,
        kind: &str,
        meta: &Value,
        profile: ProfileId,
    ) -> Result<DetailExtras, ApiError> {
        let mut x = DetailExtras::default();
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
        let text = |k: &str| {
            meta.get(k)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        x.logo = text("clearlogo").or_else(|| text("logo"));
        x.clearart = text("clearart");
        x.banner = text("banner");
        if !matches!(kind, "movie" | "show") {
            return Ok(x);
        }
        x.facts = TitleFacts::from_meta(meta, meta.get("tmdbId").and_then(Value::as_i64));
        x.keywords = strings("keywords");
        x.original_title = text("originalTitle");
        x.localized_title = text("localizedTitle");
        x.certifications = meta
            .get("certifications")
            .and_then(|c| serde_json::from_value(c.clone()).ok())
            .unwrap_or_default();
        add_stored_rating(&mut x.certifications, meta);
        x.trailers = meta
            .get("videos")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| {
                        Some(TrailerDto {
                            key: v.get("key")?.as_str()?.to_owned(),
                            name: v
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("Trailer")
                                .to_owned(),
                            kind: v
                                .get("type")
                                .and_then(Value::as_str)
                                .unwrap_or("Trailer")
                                .to_owned(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let tmdb = meta
            .get("rating")
            .and_then(|r| {
                r.as_f64()
                    .or_else(|| r.as_str().and_then(|s| s.parse().ok()))
            })
            .filter(|r| *r > 0.0)
            .map(|r| (r * 10.0).round() / 10.0);
        let r = meta.get("ratings").filter(|r| r.is_object());
        if tmdb.is_some() || r.is_some() {
            let get = |k: &str| r.and_then(|r| r.get(k));
            x.ratings = Some(RatingsDto {
                tmdb,
                imdb: get("imdb").and_then(Value::as_f64),
                imdb_votes: get("imdbVotes").and_then(Value::as_i64),
                rotten_tomatoes: get("rottenTomatoes").and_then(Value::as_i64),
                metacritic: get("metacritic").and_then(Value::as_i64),
            });
        }

        let rows: Vec<CreditRow> = sqlx::query_as(
            "SELECT p.id AS person_id, p.name, p.photo, c.role, c.character, c.job
             FROM credits c JOIN people p ON p.id = c.person_id WHERE c.title_id = $1
             ORDER BY (c.role <> 'cast'), c.position, c.id",
        )
        .bind(id)
        .fetch_all(self.pool)
        .await?;
        for r in rows {
            let dto = CreditDto {
                person_id: Some(r.person_id.to_string()),
                name: r.name,
                photo: r.photo,
                character: r.character,
                job: r.job,
            };
            if r.role == "cast" {
                x.cast.push(dto);
            } else {
                x.crew.push(dto);
            }
        }
        if x.cast.is_empty() {
            // Titles enriched before people existed keep their cast in the metadata.
            x.cast = meta
                .get("cast")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|c| {
                            Some(CreditDto {
                                person_id: None,
                                name: c.get("name")?.as_str()?.to_owned(),
                                photo: c.get("photo").and_then(Value::as_str).map(str::to_owned),
                                character: c
                                    .get("character")
                                    .and_then(Value::as_str)
                                    .map(str::to_owned),
                                job: None,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
        }

        if let Some(tmdb) = meta
            .get("collection")
            .and_then(|c| c.get("id"))
            .and_then(Value::as_i64)
        {
            let row: Option<(i64, String)> = sqlx::query_as(
                "SELECT c.id, c.name FROM tmdb_collections tc JOIN collections c ON c.id = tc.collection_id WHERE tc.tmdb_id = $1",
            )
            .bind(tmdb)
            .fetch_optional(self.pool)
            .await?;
            x.collection = row.map(|(id, name)| CollectionLink {
                id: id.to_string(),
                name,
            });
        }

        // More like this: TMDB's recommendations, then its similar titles, that the library has.
        let ids = |k: &str| -> Vec<i64> {
            meta.get(k)
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_i64).collect())
                .unwrap_or_default()
        };
        let mut wanted = ids("recommendations");
        for s in ids("similar") {
            if !wanted.contains(&s) {
                wanted.push(s);
            }
        }
        if !wanted.is_empty() {
            let found: Vec<i64> = sqlx::query_scalar(&format!(
                "SELECT t.id FROM titles t WHERE t.kind = $2 AND t.tmdb_id = ANY($1) AND t.id <> $3 AND {PLAYABLE}
                 ORDER BY array_position($1, t.tmdb_id) LIMIT {}",
                MORE_LIKE_THIS * 2
            ))
            .bind(&wanted)
            .bind(kind)
            .bind(id)
            .fetch_all(self.pool)
            .await?;
            let mut visible = self.visible(found).await?;
            visible.truncate(MORE_LIKE_THIS);
            x.more_like_this = self.title_cards(&visible, profile).await?;
        }
        Ok(x)
    }

    /// Which of these `(kind, tmdb id)` pairs the library has (playable, visible to the caller).
    async fn library_ids(
        &self,
        wanted: &[(String, i64)],
    ) -> Result<HashMap<(String, i64), i64>, ApiError> {
        if wanted.is_empty() {
            return Ok(HashMap::new());
        }
        let tmdb: Vec<i64> = wanted.iter().map(|w| w.1).collect();
        let rows: Vec<(i64, String, i64)> = sqlx::query_as(&format!("SELECT t.id, t.kind, t.tmdb_id FROM titles t WHERE t.kind IN ('movie', 'show') AND t.tmdb_id = ANY($1) AND {PLAYABLE}")).bind(&tmdb).fetch_all(self.pool).await?;
        let visible: HashSet<i64> = self
            .visible(rows.iter().map(|r| r.0).collect())
            .await?
            .into_iter()
            .collect();
        Ok(rows
            .into_iter()
            .filter(|r| visible.contains(&r.0))
            .map(|(id, kind, tmdb)| ((kind, tmdb), id))
            .collect())
    }

    /// Films of a TMDB collection the library does not have.
    pub(crate) async fn collection_missing(
        &self,
        c: &CollectionRow,
    ) -> Result<Vec<Value>, ApiError> {
        if c.kind != "tmdb" {
            return Ok(Vec::new());
        }
        let id = c.rules.get("tmdbCollectionId").and_then(Value::as_i64);
        let name = c.rules.get("tmdbCollection").and_then(Value::as_str);
        let parts: Option<Value> = sqlx::query_scalar("SELECT parts FROM tmdb_collections WHERE tmdb_id = $1 OR name = $2 ORDER BY (tmdb_id = $1) DESC NULLS LAST LIMIT 1").bind(id).bind(name).fetch_optional(self.pool).await?;
        let Some(parts) = parts.as_ref().and_then(Value::as_array) else {
            return Ok(Vec::new());
        };
        let wanted: Vec<(String, i64)> = parts
            .iter()
            .filter_map(|p| Some(("movie".to_owned(), p.get("tmdbId")?.as_i64()?)))
            .collect();
        let have = self.library_ids(&wanted).await?;
        let mut out: Vec<Value> = parts
            .iter()
            .filter(|p| {
                p.get("tmdbId")
                    .and_then(Value::as_i64)
                    .is_some_and(|t| !have.contains_key(&("movie".to_owned(), t)))
            })
            .cloned()
            .collect();
        out.sort_by_key(|p| {
            p.get("releaseDate")
                .and_then(Value::as_str)
                .unwrap_or("9999")
                .to_owned()
        });
        Ok(out)
    }

    pub(crate) async fn person(&self, id: i64, profile: ProfileId) -> Result<Value, ApiError> {
        #[derive(sqlx::FromRow)]
        struct P {
            id: i64,
            tmdb_id: i64,
            name: String,
            photo: Option<String>,
            biography: Option<String>,
            birthday: Option<chrono::NaiveDate>,
            deathday: Option<chrono::NaiveDate>,
            place_of_birth: Option<String>,
            known_for_department: Option<String>,
            known_for: Value,
            filmography: Value,
        }
        let p: P = sqlx::query_as("SELECT id, tmdb_id, name, photo, biography, birthday, deathday, place_of_birth, known_for_department, known_for, filmography FROM people WHERE id = $1")
            .bind(id)
            .fetch_optional(self.pool)
            .await?
            .ok_or_else(|| ApiError::not_found("no such person"))?;
        let empty = Vec::new();
        let film = p.filmography.as_array().unwrap_or(&empty);
        let known = p.known_for.as_array().unwrap_or(&empty);
        let key = |v: &Value| {
            Some((
                v.get("kind")?.as_str()?.to_owned(),
                v.get("tmdbId")?.as_i64()?,
            ))
        };
        let wanted: Vec<(String, i64)> = film.iter().chain(known.iter()).filter_map(key).collect();
        let have = self.library_ids(&wanted).await?;

        // Credits of titles the library has, straight from the credits table (these exist even
        // before the person's own page has been fetched).
        let own: Vec<OwnCredit> = sqlx::query_as(
            &format!("SELECT t.id, c.role, c.character, c.job, t.name, t.year, t.kind FROM credits c JOIN titles t ON t.id = c.title_id WHERE c.person_id = $1 AND {PLAYABLE} ORDER BY t.year DESC NULLS LAST, t.id"),
        )
        .bind(id)
        .fetch_all(self.pool)
        .await?;
        let own_visible: HashSet<i64> = self
            .visible(own.iter().map(|o| o.0).collect())
            .await?
            .into_iter()
            .collect();

        let mut in_lib: Vec<(i64, Value)> = Vec::new();
        let mut not_in: Vec<Value> = Vec::new();
        let mut linked: HashSet<(i64, String)> = HashSet::new();
        for f in film {
            let Some(k) = key(f) else { continue };
            let mut item = f.clone();
            match have.get(&k) {
                Some(&tid) => {
                    item["titleId"] = json!(tid.to_string());
                    linked.insert((
                        tid,
                        f.get("department")
                            .and_then(Value::as_str)
                            .unwrap_or("cast")
                            .to_owned(),
                    ));
                    in_lib.push((tid, item));
                }
                None => {
                    item["titleId"] = Value::Null;
                    if not_in.len() < NOT_IN_LIBRARY_LIMIT {
                        not_in.push(item);
                    }
                }
            }
        }
        // Library credits the filmography does not cover (not fetched yet, or TMDB lists them
        // differently).
        for (tid, role, character, job, name, year, kind) in &own {
            let dept = if role == "cast" { "cast" } else { "crew" };
            if !own_visible.contains(tid) || linked.contains(&(*tid, dept.to_owned())) {
                continue;
            }
            in_lib.push((*tid, json!({"kind": kind, "title": name, "year": year, "department": dept, "character": character, "job": job, "poster": null, "tmdbId": null, "titleId": tid.to_string()})));
        }
        let card_ids: Vec<i64> = in_lib
            .iter()
            .map(|(t, _)| *t)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let cards: HashMap<String, TitleCard> = self
            .title_cards(&card_ids, profile)
            .await?
            .into_iter()
            .map(|c| (c.id.clone(), c))
            .collect();
        let in_library: Vec<Value> = in_lib
            .into_iter()
            .map(|(tid, mut item)| {
                item["card"] = cards
                    .get(&tid.to_string())
                    .map(|c| serde_json::to_value(c).unwrap_or(Value::Null))
                    .unwrap_or(Value::Null);
                item
            })
            .filter(|i| !i["card"].is_null())
            .collect();
        let known_for: Vec<Value> = known
            .iter()
            .map(|k| {
                let mut k = k.clone();
                k["titleId"] = key(&k)
                    .and_then(|kk| have.get(&kk))
                    .map(|t| json!(t.to_string()))
                    .unwrap_or(Value::Null);
                k
            })
            .collect();
        let bio = p
            .biography
            .as_deref()
            .map(tachyon_media::richtext::describe)
            .unwrap_or_default();
        let mut out = json!({
            "id": p.id.to_string(), "tmdbId": p.tmdb_id, "name": p.name, "photo": p.photo, "biography": bio.plain,
            "birthday": p.birthday.map(|d| d.to_string()), "deathday": p.deathday.map(|d| d.to_string()),
            "placeOfBirth": p.place_of_birth, "knownForDepartment": p.known_for_department,
            "knownFor": known_for,
            "filmography": {"inLibrary": in_library, "notInLibrary": not_in},
        });
        // the biography with its formatting, as safe blocks, when it has any
        if let Some(rich) = bio.rich {
            out["biographyRich"] = json!(rich);
        }
        Ok(out)
    }
}

async fn person(
    State(state): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such person"))?;
    Ok(Json(state.qa(&a).await?.person(id, a.profile).await?))
}

pub(crate) fn router() -> Router<ApiState> {
    Router::new().route("/people/:id", get(person))
}

#[cfg(test)]
mod facts_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_stored_rating_fills_in_when_there_is_no_country_list() {
        let mut c = std::collections::BTreeMap::new();
        add_stored_rating(&mut c, &serde_json::json!({ "contentRating": " PG-13 " }));
        assert_eq!(c.get("XX").map(String::as_str), Some("PG-13"));
        let mut c = std::collections::BTreeMap::from([("GB".to_string(), "15".to_string())]);
        add_stored_rating(&mut c, &serde_json::json!({ "contentRating": "R" }));
        assert_eq!(c.len(), 1);
        let mut c = std::collections::BTreeMap::new();
        add_stored_rating(&mut c, &serde_json::json!({ "contentRating": "" }));
        assert!(c.is_empty());
    }

    #[test]
    fn facts_come_from_the_stored_metadata() {
        let meta = json!({
            "tagline": "Eat or be eaten", "status": "Returning Series", "networks": ["Fox"],
            "studios": ["Studio A", "Studio B"], "originalLanguage": "en",
            "spokenLanguages": ["en", "es"], "originCountry": ["US"], "imdbId": "tt123",
        });
        let f = TitleFacts::from_meta(&meta, Some(42));
        assert_eq!(f.tagline.as_deref(), Some("Eat or be eaten"));
        assert_eq!(f.status.as_deref(), Some("Returning Series"));
        assert_eq!(f.networks, vec!["Fox"]);
        assert_eq!(f.studios.len(), 2);
        assert_eq!(f.spoken_languages, vec!["en", "es"]);
        assert_eq!(f.countries, vec!["US"]);
        assert_eq!((f.imdb_id.as_deref(), f.tmdb_id), (Some("tt123"), Some(42)));
    }

    #[test]
    fn a_title_with_nothing_stored_has_empty_facts() {
        let f = TitleFacts::from_meta(&json!({}), None);
        assert_eq!(f, TitleFacts::default());
    }
}
