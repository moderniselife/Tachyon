//! Metadata editing for admins: manual edits with locked fields, fix match (TMDB search and
//! re-match), artwork choice and upload, split and merge, and the "needs a match" review list.
//! See "Editing metadata" in `docs/api.md`. Everything but TMDB search, artwork choice and
//! re-matching works without a TMDB key.

use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::{PgPool, Postgres, Transaction};
use tachyon_metadata::enrich::{self, EnrichError, Outcome, REVIEW_THRESHOLD};
use tachyon_metadata::locks;
use tachyon_metadata::nfo::NfoImporter;
use tachyon_metadata::{art, Enricher};

use crate::admin::AdminAuthed;
use crate::{ApiError, ApiState};

const NO_TMDB: &str = "TMDB is not set up. Add a TMDB API key in Settings (and restart) to search TMDB.";

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/titles/:id/edit", get(edit_view))
        .route("/titles/:id", axum::routing::patch(patch_title))
        .route("/titles/:id/unlock", post(unlock))
        .route("/titles/:id/images", get(images))
        .route("/titles/:id/artwork", post(choose_artwork))
        .route("/titles/:id/artwork/upload", post(upload_artwork).layer(DefaultBodyLimit::max(24 * 1024 * 1024)))
        .route("/titles/:id/match/search", get(match_search))
        .route("/titles/:id/match", post(match_title))
        .route("/titles/:id/match/dismiss", post(dismiss))
        .route("/titles/:id/unmatch", post(unmatch))
        .route("/titles/:id/nfo", post(reread_nfo))
        .route("/titles/:id/merge", post(merge))
        .route("/files/:file/split", post(split))
        .route("/review/matches", get(review_matches))
}

fn id_of(s: &str) -> Result<i64, ApiError> {
    s.parse().map_err(|_| ApiError::not_found("no such title"))
}

fn enricher(st: &ApiState) -> Result<&Enricher, ApiError> {
    st.enricher.as_deref().ok_or_else(|| ApiError::unavailable(NO_TMDB))
}

fn tmdb_error(e: EnrichError) -> ApiError {
    match e {
        EnrichError::Tmdb(t) if t.is_not_found() => ApiError::not_found("TMDB has no such title"),
        EnrichError::Tmdb(t) => ApiError::bad_gateway(&format!("TMDB: {t}")),
        EnrichError::Db(d) => d.into(),
        EnrichError::Duplicate(other) => ApiError::duplicate_match("Another title already has that TMDB id. Merge the two titles instead.", other),
        EnrichError::Invalid(m) => ApiError::bad_request(&m),
        EnrichError::Source(m) => ApiError::bad_gateway(&m),
    }
}

fn unique(msg: &'static str) -> impl Fn(sqlx::Error) -> ApiError {
    crate::admin_queries::unique_as_conflict(msg)
}

#[derive(sqlx::FromRow)]
struct Row {
    kind: String,
    name: String,
    sort_name: String,
    year: Option<i32>,
    overview: Option<String>,
    tmdb_id: Option<i64>,
    imdb_id: Option<String>,
    tvdb_id: Option<i64>,
    metadata: Value,
    locked_fields: Vec<String>,
}

async fn load(pool: &PgPool, id: i64) -> Result<Row, ApiError> {
    sqlx::query_as("SELECT kind, name, sort_name, year, overview, tmdb_id, imdb_id, tvdb_id, metadata, locked_fields FROM titles WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| ApiError::not_found("no such title"))
}

fn strings(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

async fn view(st: &ApiState, id: i64) -> Result<Value, ApiError> {
    let r = load(st.catalog.pool(), id).await?;
    let m = &r.metadata;
    let text = |k: &str| m.get(k).and_then(Value::as_str);
    let files: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM files f WHERE f.state = 'available' AND (f.title_id = $1
            OR f.title_id IN (SELECT e.id FROM titles se JOIN titles e ON e.parent_id = se.id WHERE se.parent_id = $1))",
    )
    .bind(id)
    .fetch_one(st.catalog.pool())
    .await?;
    let confidence = m.get("matchConfidence").and_then(Value::as_f64);
    let source = text("matchSource");
    let reason = if r.tmdb_id.is_none() && m.get("enrichedAt").is_some() {
        Some("unmatched")
    } else if source == Some("auto") && confidence.is_some_and(|c| c < REVIEW_THRESHOLD) {
        Some("low-confidence")
    } else {
        None
    };
    Ok(json!({
        "id": id.to_string(),
        "kind": r.kind,
        "title": r.name,
        "sortTitle": r.sort_name,
        "originalTitle": text("originalTitle"),
        "year": r.year,
        "overview": r.overview,
        "tagline": text("tagline"),
        "genres": strings(m.get("genres")),
        "contentRating": text("contentRating"),
        "studios": strings(m.get("studios")),
        "poster": if r.kind == "episode" { text("thumb") } else { text("poster") },
        "backdrop": text("backdrop"),
        "logo": text("logo").or(text("clearlogo")),
        "tmdbId": r.tmdb_id,
        "imdbId": r.imdb_id,
        "tvdbId": r.tvdb_id,
        "lockedFields": r.locked_fields,
        "match": {
            "matched": r.tmdb_id.is_some(),
            "source": source,
            "confidence": confidence,
            "needsReview": reason.is_some() && m.get("matchReviewed").and_then(Value::as_bool) != Some(true),
            "reason": reason,
            "nfo": m.get("nfoFields").is_some(),
        },
        "files": files,
        "tmdbConfigured": st.enricher.is_some(),
    }))
}

/// `GET /admin/titles/{id}/edit`: the editable values, which are locked, and how it was matched.
async fn edit_view(State(st): State<ApiState>, _a: AdminAuthed, Path(id): Path<String>) -> Result<Json<Value>, ApiError> {
    Ok(Json(view(&st, id_of(&id)?).await?))
}

// ---- manual edit --------------------------------------------------------------------------

fn allowed(kind: &str, field: &str) -> bool {
    match kind {
        "movie" | "show" => locks::is_field(field),
        _ => matches!(field, "title" | "overview" | "poster"),
    }
}

fn opt_text(v: &Value, field: &str, max: usize) -> Result<Option<String>, ApiError> {
    match v {
        Value::Null => Ok(None),
        Value::String(s) => {
            let s = s.trim();
            if s.chars().count() > max {
                return Err(ApiError::bad_request(&format!("{field} is too long (at most {max} characters)")));
            }
            Ok((!s.is_empty()).then(|| s.to_owned()))
        }
        _ => Err(ApiError::bad_request(&format!("{field} must be text"))),
    }
}

fn list(v: &Value, field: &str) -> Result<Vec<String>, ApiError> {
    let items: Vec<String> = match v {
        Value::Null => Vec::new(),
        Value::Array(a) => a
            .iter()
            .map(|x| x.as_str().map(|s| s.trim().to_owned()).ok_or_else(|| ApiError::bad_request(&format!("{field} must be a list of text"))))
            .collect::<Result<_, _>>()?,
        _ => return Err(ApiError::bad_request(&format!("{field} must be a list"))),
    };
    let mut out: Vec<String> = Vec::new();
    for i in items.into_iter().filter(|s| !s.is_empty()) {
        if i.chars().count() > 80 {
            return Err(ApiError::bad_request(&format!("an entry of {field} is too long")));
        }
        if !out.iter().any(|o| o.eq_ignore_ascii_case(&i)) {
            out.push(i);
        }
    }
    if out.len() > 60 {
        return Err(ApiError::bad_request(&format!("too many entries in {field}")));
    }
    Ok(out)
}

fn int(v: &Value, field: &str) -> Result<Option<i64>, ApiError> {
    match v {
        Value::Null => Ok(None),
        Value::Number(n) => n.as_i64().map(Some).ok_or_else(|| ApiError::bad_request(&format!("{field} must be a whole number"))),
        Value::String(s) if s.trim().is_empty() => Ok(None),
        Value::String(s) => s.trim().parse().map(Some).map_err(|_| ApiError::bad_request(&format!("{field} must be a whole number"))),
        _ => Err(ApiError::bad_request(&format!("{field} must be a whole number"))),
    }
}

/// `PATCH /admin/titles/{id}`: set any of `title`, `sortTitle`, `originalTitle`, `year`, `overview`,
/// `tagline`, `genres`, `contentRating`, `studios`, `poster`/`backdrop`/`logo` (only `null`, to remove
/// the artwork; use the artwork routes to set it), `tmdbId`, `imdbId`, `tvdbId`. Every field sent is
/// locked, so enrichment will not change it back. Empty text or `null` clears a field.
async fn patch_title(State(st): State<ApiState>, _a: AdminAuthed, Path(id): Path<String>, Json(body): Json<Map<String, Value>>) -> Result<Json<Value>, ApiError> {
    let id = id_of(&id)?;
    let pool = st.catalog.pool();
    let cur = load(pool, id).await?;
    if body.is_empty() {
        return Err(ApiError::bad_request("nothing to change"));
    }
    let mut name: Option<String> = None;
    let mut sort: Option<String> = None;
    let mut sort_given = false;
    let (mut set_year, mut year) = (false, None::<i32>);
    let (mut set_overview, mut overview) = (false, None::<String>);
    let (mut set_imdb, mut imdb) = (false, None::<String>);
    let (mut set_tvdb, mut tvdb) = (false, None::<i64>);
    let (mut set_tmdb, mut tmdb) = (false, None::<i64>);
    let mut meta = Map::new();
    let mut remove: Vec<String> = Vec::new();
    let mut fields: Vec<String> = Vec::new();
    for (k, v) in &body {
        if !locks::is_field(k) {
            return Err(ApiError::bad_request(&format!("unknown field {k}")));
        }
        if !allowed(&cur.kind, k) {
            return Err(ApiError::bad_request(&format!("{k} cannot be edited on a {}", cur.kind)));
        }
        match k.as_str() {
            "title" => name = Some(opt_text(v, k, 500)?.ok_or_else(|| ApiError::bad_request("title cannot be empty"))?),
            "sortTitle" => {
                sort_given = true;
                sort = opt_text(v, k, 500)?;
            }
            "year" => {
                set_year = true;
                year = match int(v, k)? {
                    None => None,
                    Some(y) if (1850..=2200).contains(&y) => Some(y as i32),
                    Some(_) => return Err(ApiError::bad_request("year must be between 1850 and 2200")),
                };
            }
            "overview" => {
                set_overview = true;
                overview = opt_text(v, k, 8000)?;
            }
            "tagline" | "originalTitle" | "contentRating" => match opt_text(v, k, 500)? {
                Some(t) => {
                    meta.insert(k.clone(), json!(t));
                }
                None => remove.push(k.clone()),
            },
            "genres" | "studios" => {
                let l = list(v, k)?;
                if l.is_empty() {
                    remove.push(k.clone());
                } else {
                    meta.insert(k.clone(), json!(l));
                }
            }
            "poster" | "backdrop" | "logo" => {
                if !v.is_null() {
                    return Err(ApiError::bad_request("artwork is set with POST /admin/titles/{id}/artwork (or its /upload); here it can only be removed with null"));
                }
                remove.extend(locks::metadata_keys(k).iter().map(|s| s.to_string()));
            }
            "tmdbId" => {
                set_tmdb = true;
                tmdb = Some(int(v, k)?.filter(|n| *n > 0).ok_or_else(|| ApiError::bad_request("tmdbId must be a positive number; to remove the match use POST /admin/titles/{id}/unmatch"))?);
            }
            "imdbId" => {
                set_imdb = true;
                imdb = opt_text(v, k, 20)?;
                if imdb.as_deref().is_some_and(|s| !(s.starts_with("tt") && s.len() >= 9 && s[2..].chars().all(|c| c.is_ascii_digit()))) {
                    return Err(ApiError::bad_request("imdbId looks like tt0133093"));
                }
            }
            "tvdbId" => {
                set_tvdb = true;
                tvdb = int(v, k)?.filter(|n| *n > 0);
            }
            _ => {}
        }
        fields.push(k.clone());
    }
    if let Some(t) = tmdb {
        let owner: Option<i64> = sqlx::query_scalar("SELECT id FROM titles WHERE kind = $1 AND tmdb_id = $2 AND id <> $3").bind(&cur.kind).bind(t).bind(id).fetch_optional(pool).await?;
        if let Some(other) = owner {
            return Err(ApiError::duplicate_match("Another title already has that TMDB id. Merge the two titles instead.", other));
        }
        meta.insert("tmdbId".into(), json!(t));
    }
    // The sort name follows the title unless it was set (now or earlier) by hand.
    let sort_value = if sort_given {
        Some(sort.as_deref().map(str::to_lowercase).unwrap_or_else(|| tachyon_catalog::sort_name_of(name.as_deref().unwrap_or(&cur.name))))
    } else if name.is_some() && !locks::is_locked(&cur.locked_fields, "sortTitle") {
        name.as_deref().map(tachyon_catalog::sort_name_of)
    } else {
        None
    };
    // An empty sort title resets it rather than locking it.
    if sort_given && sort.is_none() {
        fields.retain(|f| f != "sortTitle");
    }
    // The ingest key stays what the files were filed under, so later files still land here.
    meta.insert("matchReviewed".into(), json!(true));
    for k in meta.keys() {
        remove.retain(|r| r != k);
    }
    sqlx::query(
        "UPDATE titles SET
             name = COALESCE($2, name),
             sort_name = COALESCE($3, sort_name),
             match_year = CASE WHEN $4 THEN COALESCE(match_year, coalesce(year, 0)) ELSE match_year END,
             year = CASE WHEN $4 THEN $5 ELSE year END,
             overview = CASE WHEN $6 THEN $7 ELSE overview END,
             imdb_id = CASE WHEN $8 THEN $9 ELSE imdb_id END,
             tvdb_id = CASE WHEN $10 THEN $11 ELSE tvdb_id END,
             tmdb_id = CASE WHEN $12 THEN $13 ELSE tmdb_id END,
             locked_fields = ARRAY(SELECT DISTINCT unnest(locked_fields || $14::text[])),
             metadata = (metadata - $15::text[]) || $16::jsonb,
             updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(&sort_value)
    .bind(set_year)
    .bind(year)
    .bind(set_overview)
    .bind(&overview)
    .bind(set_imdb)
    .bind(&imdb)
    .bind(set_tvdb)
    .bind(tvdb)
    .bind(set_tmdb)
    .bind(tmdb)
    .bind(&fields)
    .bind(&remove)
    .bind(Value::Object(meta))
    .execute(pool)
    .await
    .map_err(unique("Another title already has that name and year. Merge the two titles instead."))?;
    Ok(Json(view(&st, id).await?))
}

#[derive(Deserialize)]
struct UnlockBody {
    /// Field names; `["all"]` unlocks everything.
    fields: Vec<String>,
}

/// `POST /admin/titles/{id}/unlock {fields}`: let enrichment manage those fields again.
async fn unlock(State(st): State<ApiState>, _a: AdminAuthed, Path(id): Path<String>, Json(b): Json<UnlockBody>) -> Result<Json<Value>, ApiError> {
    let id = id_of(&id)?;
    let all = b.fields.iter().any(|f| f == "all");
    if !all {
        if let Some(bad) = b.fields.iter().find(|f| !locks::is_field(f)) {
            return Err(ApiError::bad_request(&format!("unknown field {bad}")));
        }
    }
    let r = sqlx::query(
        "UPDATE titles SET
             locked_fields = CASE WHEN $2 THEN '{}'::text[] ELSE ARRAY(SELECT f FROM unnest(locked_fields) f WHERE f <> ALL($3)) END,
             metadata = CASE WHEN metadata ? 'nfoFields'
                 THEN jsonb_set(metadata, '{nfoFields}', COALESCE((SELECT jsonb_agg(f) FROM jsonb_array_elements_text(metadata->'nfoFields') f WHERE NOT $2 AND f <> ALL($3)), '[]'::jsonb))
                 ELSE metadata END,
             updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(all)
    .bind(&b.fields)
    .execute(st.catalog.pool())
    .await?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found("no such title"));
    }
    Ok(Json(view(&st, id).await?))
}

// ---- artwork ------------------------------------------------------------------------------

#[derive(Deserialize)]
struct SlotQuery {
    slot: Option<String>,
}

fn slot_of(kind: &str, slot: &str) -> Result<&'static str, ApiError> {
    match (kind, slot) {
        ("movie" | "show", "poster") | ("season", "poster") => Ok("poster"),
        ("movie" | "show", "backdrop") => Ok("backdrop"),
        ("movie" | "show", "logo") => Ok("logo"),
        ("episode", "poster") => Ok("thumb"),
        _ => Err(ApiError::bad_request(&format!("a {kind} has no {slot} artwork"))),
    }
}

async fn put_artwork(st: &ApiState, id: i64, kind: &str, slot: &str, url: &str) -> Result<(), ApiError> {
    let key = slot_of(kind, slot)?;
    let field = if slot == "poster" { "poster" } else { slot };
    let mut set = Map::new();
    set.insert(key.into(), json!(url));
    if slot == "poster" {
        if let (Some(store), Some(k)) = (st.art.as_ref(), art::key_from_url(url)) {
            if let Ok((bg, ink)) = store.palette(k).await {
                set.insert("bg".into(), json!(bg));
                set.insert("ink".into(), json!(ink));
            }
        }
    }
    sqlx::query("UPDATE titles SET metadata = metadata || $2::jsonb, locked_fields = ARRAY(SELECT DISTINCT unnest(locked_fields || ARRAY[$3]::text[])), updated_at = now() WHERE id = $1")
        .bind(id)
        .bind(Value::Object(set))
        .bind(field)
        .execute(st.catalog.pool())
        .await?;
    Ok(())
}

/// `GET /admin/titles/{id}/images`: the posters, backdrops and logos TMDB has for the matched title.
async fn images(State(st): State<ApiState>, _a: AdminAuthed, Path(id): Path<String>) -> Result<Json<Value>, ApiError> {
    let id = id_of(&id)?;
    let e = enricher(&st)?;
    let r = load(st.catalog.pool(), id).await?;
    if !matches!(r.kind.as_str(), "movie" | "show") {
        return Err(ApiError::bad_request("only movies and shows have TMDB artwork"));
    }
    let tmdb = r.tmdb_id.ok_or_else(|| ApiError::conflict("this title is not matched to TMDB yet; fix the match first"))?;
    let imgs = e.images(r.kind == "show", tmdb).await.map_err(|e| ApiError::bad_gateway(&format!("TMDB: {e}")))?;
    Ok(Json(serde_json::to_value(imgs).unwrap_or(Value::Null)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChooseBody {
    slot: String,
    /// A `path` from `GET /admin/titles/{id}/images`.
    tmdb_path: String,
}

/// `POST /admin/titles/{id}/artwork {slot, tmdbPath}`: use one of TMDB's images; locks the slot.
async fn choose_artwork(State(st): State<ApiState>, _a: AdminAuthed, Path(id): Path<String>, Json(b): Json<ChooseBody>) -> Result<Json<Value>, ApiError> {
    let id = id_of(&id)?;
    let e = enricher(&st)?;
    let r = load(st.catalog.pool(), id).await?;
    slot_of(&r.kind, &b.slot)?;
    let url = e.fetch_choice(&b.slot, &b.tmdb_path).await.map_err(tmdb_error)?;
    put_artwork(&st, id, &r.kind, &b.slot, &url).await?;
    Ok(Json(view(&st, id).await?))
}

/// `POST /admin/titles/{id}/artwork/upload?slot=poster`: multipart with an image in the `file` field
/// (JPEG, PNG, WebP, GIF; up to 20 MB), stored in the art store; locks the slot.
async fn upload_artwork(State(st): State<ApiState>, _a: AdminAuthed, Path(id): Path<String>, Query(q): Query<SlotQuery>, mut mp: Multipart) -> Result<Json<Value>, ApiError> {
    let id = id_of(&id)?;
    let store = st.art.as_ref().ok_or_else(|| ApiError::unavailable("there is no artwork store on this server"))?;
    let r = load(st.catalog.pool(), id).await?;
    let slot = q.slot.unwrap_or_else(|| "poster".into());
    slot_of(&r.kind, &slot)?;
    let mut bytes = None;
    while let Some(field) = mp.next_field().await.map_err(|e| ApiError::bad_request(&format!("bad upload: {e}")))? {
        if field.name() == Some("file") {
            bytes = Some(field.bytes().await.map_err(|e| ApiError::bad_request(&format!("bad upload: {e}")))?);
            break;
        }
    }
    let bytes = bytes.ok_or_else(|| ApiError::bad_request("send the image as the multipart field \"file\""))?;
    let key = store.put(&bytes).await.map_err(|e| ApiError::unsupported(&format!("that is not a usable image: {e}")))?;
    put_artwork(&st, id, &r.kind, &slot, &art::url_for(&key)).await?;
    Ok(Json(view(&st, id).await?))
}

// ---- fix match ----------------------------------------------------------------------------

#[derive(Deserialize)]
struct SearchQuery {
    q: Option<String>,
    year: Option<i32>,
}

/// `GET /admin/titles/{id}/match/search?q=&year=`: TMDB results for the title's kind (503 without a key).
async fn match_search(State(st): State<ApiState>, _a: AdminAuthed, Path(id): Path<String>, Query(q): Query<SearchQuery>) -> Result<Json<Value>, ApiError> {
    let id = id_of(&id)?;
    let e = enricher(&st)?;
    let r = load(st.catalog.pool(), id).await?;
    if !matches!(r.kind.as_str(), "movie" | "show") {
        return Err(ApiError::bad_request("only movies and shows are matched to TMDB"));
    }
    let query = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(&r.name).to_owned();
    let year = q.year.or(if q.q.is_none() { r.year } else { None });
    let hits = e.search(r.kind == "show", &query, year).await.map_err(|e| ApiError::bad_gateway(&format!("TMDB: {e}")))?;
    Ok(Json(json!({ "query": query, "year": year, "kind": r.kind, "results": hits })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MatchBody {
    tmdb_id: i64,
    /// `movie` or `show`; must be the title's own kind.
    kind: Option<String>,
}

/// `POST /admin/titles/{id}/match {tmdbId, kind}`: re-match and refresh metadata, keeping locked
/// fields. A show keeps its seasons and episodes. Choosing the match locks `tmdbId`.
async fn match_title(State(st): State<ApiState>, _a: AdminAuthed, Path(id): Path<String>, Json(b): Json<MatchBody>) -> Result<Json<Value>, ApiError> {
    let id = id_of(&id)?;
    let e = enricher(&st)?;
    let r = load(st.catalog.pool(), id).await?;
    if !matches!(r.kind.as_str(), "movie" | "show") {
        return Err(ApiError::bad_request("only movies and shows are matched to TMDB"));
    }
    if let Some(k) = b.kind.as_deref() {
        if k != r.kind {
            return Err(ApiError::bad_request(&format!("this is a {}, so pick a {} result", r.kind, r.kind)));
        }
    }
    if b.tmdb_id <= 0 {
        return Err(ApiError::bad_request("tmdbId must be a positive number"));
    }
    let outcome = e.rematch(id, b.tmdb_id).await.map_err(tmdb_error)?;
    if outcome == Outcome::NoMatch {
        return Err(ApiError::not_found("TMDB has no such title"));
    }
    let mut v = view(&st, id).await?;
    v["tmdbMatched"] = json!(true);
    Ok(Json(v))
}

/// `POST /admin/titles/{id}/unmatch`: detach from TMDB (locked fields stay).
async fn unmatch(State(st): State<ApiState>, _a: AdminAuthed, Path(id): Path<String>) -> Result<Json<Value>, ApiError> {
    let id = id_of(&id)?;
    if !enrich::unmatch(st.catalog.pool(), id).await.map_err(unique("Another unmatched title already has that name and year. Merge the two titles instead."))? {
        return Err(ApiError::not_found("no such movie or show"));
    }
    Ok(Json(view(&st, id).await?))
}

/// `POST /admin/titles/{id}/match/dismiss`: keep the match as it is and take the title off the review list.
async fn dismiss(State(st): State<ApiState>, _a: AdminAuthed, Path(id): Path<String>) -> Result<Json<Value>, ApiError> {
    let id = id_of(&id)?;
    let r = sqlx::query("UPDATE titles SET metadata = metadata || '{\"matchReviewed\": true}'::jsonb WHERE id = $1").bind(id).execute(st.catalog.pool()).await?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found("no such title"));
    }
    Ok(Json(view(&st, id).await?))
}

/// `POST /admin/titles/{id}/nfo`: read the `.nfo` next to the files again and apply it.
async fn reread_nfo(State(st): State<ApiState>, _a: AdminAuthed, Path(id): Path<String>) -> Result<Json<Value>, ApiError> {
    let id = id_of(&id)?;
    let store = st.art.clone().ok_or_else(|| ApiError::unavailable("there is no artwork store on this server"))?;
    let hooks = st.hooks.clone();
    let imp = NfoImporter::with_lookup(st.catalog.pool().clone(), store, move |n| hooks.source(n));
    let res = imp.import_title(id).await?;
    let mut v = view(&st, id).await?;
    v["nfoFound"] = json!(res.found);
    v["nfoFields"] = json!(res.fields);
    Ok(Json(v))
}

// ---- review list --------------------------------------------------------------------------

#[derive(Deserialize)]
struct ReviewQuery {
    limit: Option<i64>,
    offset: Option<i64>,
    threshold: Option<f64>,
}

/// `GET /admin/review/matches`: titles TMDB found nothing for, and automatic matches below the
/// confidence threshold (default 0.7), least sure first.
async fn review_matches(State(st): State<ApiState>, _a: AdminAuthed, Query(q): Query<ReviewQuery>) -> Result<Json<Value>, ApiError> {
    let threshold = q.threshold.unwrap_or(REVIEW_THRESHOLD).clamp(0.0, 1.0);
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let offset = q.offset.unwrap_or(0).max(0);
    let pool = st.catalog.pool();
    const WHERE: &str = "t.kind IN ('movie', 'show') AND NOT coalesce(t.metadata->>'matchReviewed' = 'true', false)
         AND ((t.tmdb_id IS NULL AND t.metadata ? 'enrichedAt')
              OR (t.metadata->>'matchSource' = 'auto' AND (t.metadata->>'matchConfidence')::float8 < $1))";
    let total: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM titles t WHERE {WHERE}")).bind(threshold).fetch_one(pool).await?;
    type ReviewRow = (i64, String, String, Option<i32>, Option<i64>, Option<f64>, Option<String>, i64, Option<String>);
    let rows: Vec<ReviewRow> = sqlx::query_as(&format!(
        "SELECT t.id, t.kind, t.name, t.year, t.tmdb_id, (t.metadata->>'matchConfidence')::float8, t.metadata->>'poster',
                (SELECT count(*) FROM files f WHERE f.state = 'available' AND (f.title_id = t.id
                    OR f.title_id IN (SELECT e.id FROM titles se JOIN titles e ON e.parent_id = se.id WHERE se.parent_id = t.id))),
                (SELECT f.path FROM files f WHERE f.title_id = t.id AND f.state = 'available' ORDER BY f.size DESC LIMIT 1)
         FROM titles t WHERE {WHERE}
         ORDER BY (t.tmdb_id IS NOT NULL), (t.metadata->>'matchConfidence')::float8 NULLS LAST, t.added_at DESC, t.id DESC
         LIMIT $2 OFFSET $3"
    ))
    .bind(threshold)
    .bind(limit)
    .bind(offset)
    .fetch_all(pool)
    .await?;
    let items: Vec<Value> = rows
        .into_iter()
        .map(|(id, kind, name, year, tmdb, conf, poster, files, path)| {
            json!({
                "titleId": id.to_string(), "kind": kind, "title": name, "year": year,
                "reason": if tmdb.is_none() { "unmatched" } else { "low-confidence" },
                "confidence": conf, "tmdbId": tmdb, "poster": poster, "files": files, "path": path,
            })
        })
        .collect();
    Ok(Json(json!({ "total": total, "threshold": threshold, "tmdbConfigured": st.enricher.is_some(), "items": items })))
}

// ---- split and merge ----------------------------------------------------------------------

#[derive(Deserialize, Default)]
#[serde(default)]
struct SplitBody {
    name: Option<String>,
    year: Option<i32>,
}

/// `POST /admin/files/{fileId}/split {name?, year?}`: move one version of a movie out into a title of
/// its own, named from the file (or `name`/`year`). Metadata is fetched for it like any new title.
async fn split(State(st): State<ApiState>, _a: AdminAuthed, Path(file): Path<String>, body: Option<Json<SplitBody>>) -> Result<Json<Value>, ApiError> {
    let file: i64 = file.parse().map_err(|_| ApiError::not_found("no such file"))?;
    let b = body.map(|j| j.0).unwrap_or_default();
    let pool = st.catalog.pool();
    let mut tx = pool.begin().await?;
    #[allow(clippy::type_complexity)]
    let row: Option<(i64, Option<i64>, String, Value, String, Option<i64>)> = sqlx::query_as(
        "SELECT f.source_id, f.title_id, f.path, f.release, t.kind, t.library_id FROM files f JOIN titles t ON t.id = f.title_id WHERE f.id = $1 FOR UPDATE OF f",
    )
    .bind(file)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((source_id, Some(from), path, release, kind, library)) = row else {
        return Err(ApiError::not_found("no such file, or it is not attached to a title"));
    };
    if kind != "movie" {
        return Err(ApiError::bad_request("only a version of a movie can be split out; move episodes with fix match"));
    }
    let stem = path.rsplit('/').next().unwrap_or(&path);
    let stem = stem.rsplit_once('.').map_or(stem, |(s, _)| s).to_owned();
    let name = b.name.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).or_else(|| release.get("title").and_then(Value::as_str).map(str::to_owned)).unwrap_or(stem);
    let year = b.year.or_else(|| release.get("year").and_then(Value::as_i64).map(|y| y as i32));
    let new: i64 = sqlx::query_scalar(
        "INSERT INTO titles (kind, name, sort_name, year, library_id, match_key) VALUES ('movie', $1, $2, $3, $4, $5) RETURNING id",
    )
    .bind(&name)
    .bind(tachyon_catalog::sort_name_of(&name))
    .bind(year)
    .bind(library)
    .bind(format!("split:{file}"))
    .fetch_one(&mut *tx)
    .await
    .map_err(unique("A title with that name and year already exists. Merge this version into it instead, or give the split title another name."))?;
    sqlx::query("UPDATE files SET title_id = $3 WHERE source_id = $1 AND id = $2").bind(source_id).bind(file).bind(new).execute(&mut *tx).await?;
    sqlx::query("UPDATE trickplay SET title_id = $2 WHERE file_id = $1").bind(file).bind(new).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(json!({ "titleId": new.to_string(), "from": from.to_string(), "title": name, "year": year })))
}

#[derive(Deserialize)]
struct MergeBody {
    into: String,
}

/// `POST /admin/titles/{id}/merge {into}`: fold this title into another of the same kind. Files, watch
/// state, favourites, watchlist, ratings, collection and playlist entries move; for shows, seasons and
/// episodes merge by number. The title the call is made on is removed; `into` keeps its own metadata.
async fn merge(State(st): State<ApiState>, _a: AdminAuthed, Path(id): Path<String>, Json(b): Json<MergeBody>) -> Result<Json<Value>, ApiError> {
    let from = id_of(&id)?;
    let into = id_of(&b.into)?;
    if from == into {
        return Err(ApiError::bad_request("cannot merge a title into itself"));
    }
    let pool = st.catalog.pool();
    let kinds: Vec<(i64, String)> = sqlx::query_as("SELECT id, kind FROM titles WHERE id = ANY($1)").bind(vec![from, into]).fetch_all(pool).await?;
    let kind_of = |i: i64| kinds.iter().find(|(k, _)| *k == i).map(|(_, k)| k.as_str());
    let (Some(a), Some(c)) = (kind_of(from), kind_of(into)) else { return Err(ApiError::not_found("no such title")) };
    if a != c || !matches!(a, "movie" | "show") {
        return Err(ApiError::bad_request("only a movie into a movie, or a show into a show, can be merged"));
    }
    let mut tx = pool.begin().await?;
    merge_title(&mut tx, from, into).await?;
    sqlx::query("UPDATE titles SET updated_at = now(), metadata = metadata || jsonb_build_object('mergedAt', now()) WHERE id = $1").bind(into).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(Json(view(&st, into).await?))
}

/// Move everything of `from` onto `into` and delete `from`; children are merged by number.
fn merge_title<'a>(tx: &'a mut Transaction<'_, Postgres>, from: i64, into: i64) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), sqlx::Error>> + Send + 'a>> {
    Box::pin(async move {
        sqlx::query("UPDATE files SET title_id = $2 WHERE title_id = $1").bind(from).bind(into).execute(&mut **tx).await?;
        sqlx::query("UPDATE trickplay SET title_id = $2 WHERE title_id = $1").bind(from).bind(into).execute(&mut **tx).await?;
        sqlx::query("UPDATE play_history SET title_id = $2 WHERE title_id = $1").bind(from).bind(into).execute(&mut **tx).await?;
        sqlx::query("UPDATE playlist_items SET title_id = $2 WHERE title_id = $1").bind(from).bind(into).execute(&mut **tx).await?;
        sqlx::query("UPDATE media_markers SET title_id = $2 WHERE title_id = $1 AND NOT EXISTS (SELECT 1 FROM media_markers WHERE title_id = $2)").bind(from).bind(into).execute(&mut **tx).await?;
        // Watch state: the furthest progress, played if either was, plays added up.
        sqlx::query(
            "INSERT INTO watch_state (profile_id, title_id, position_ms, played, play_count, last_played, updated_at)
             SELECT profile_id, $2, position_ms, played, play_count, last_played, updated_at FROM watch_state WHERE title_id = $1
             ON CONFLICT (profile_id, title_id) DO UPDATE SET
                 position_ms = GREATEST(watch_state.position_ms, EXCLUDED.position_ms),
                 played = watch_state.played OR EXCLUDED.played,
                 play_count = watch_state.play_count + EXCLUDED.play_count,
                 last_played = GREATEST(watch_state.last_played, EXCLUDED.last_played),
                 updated_at = GREATEST(watch_state.updated_at, EXCLUDED.updated_at)",
        )
        .bind(from)
        .bind(into)
        .execute(&mut **tx)
        .await?;
        for table in ["user_favorites", "user_watchlist"] {
            sqlx::query(&format!("INSERT INTO {table} (profile_id, title_id, created_at) SELECT profile_id, $2, created_at FROM {table} WHERE title_id = $1 ON CONFLICT DO NOTHING"))
                .bind(from)
                .bind(into)
                .execute(&mut **tx)
                .await?;
        }
        sqlx::query("INSERT INTO user_ratings (profile_id, title_id, rating, rated_at) SELECT profile_id, $2, rating, rated_at FROM user_ratings WHERE title_id = $1 ON CONFLICT DO NOTHING").bind(from).bind(into).execute(&mut **tx).await?;
        sqlx::query("INSERT INTO profile_editions (profile_id, title_id, edition, chosen_at) SELECT profile_id, $2, edition, chosen_at FROM profile_editions WHERE title_id = $1 ON CONFLICT DO NOTHING").bind(from).bind(into).execute(&mut **tx).await?;
        sqlx::query("INSERT INTO collection_items (collection_id, title_id, position, added_at) SELECT collection_id, $2, position, added_at FROM collection_items WHERE title_id = $1 ON CONFLICT DO NOTHING").bind(from).bind(into).execute(&mut **tx).await?;
        // Seasons and episodes: same number merges, otherwise it moves over.
        let children: Vec<(i64, String, Option<i32>, Option<i32>)> = sqlx::query_as("SELECT id, kind, season_number, episode_number FROM titles WHERE parent_id = $1 ORDER BY id").bind(from).fetch_all(&mut **tx).await?;
        for (child, kind, season, episode) in children {
            let twin: Option<i64> = sqlx::query_scalar(
                "SELECT id FROM titles WHERE parent_id = $1 AND kind = $2 AND season_number IS NOT DISTINCT FROM $3 AND episode_number IS NOT DISTINCT FROM $4",
            )
            .bind(into)
            .bind(&kind)
            .bind(season)
            .bind(episode)
            .fetch_optional(&mut **tx)
            .await?;
            match twin {
                Some(t) => merge_title(tx, child, t).await?,
                None => {
                    sqlx::query("UPDATE titles SET parent_id = $2 WHERE id = $1").bind(child).bind(into).execute(&mut **tx).await?;
                }
            }
        }
        sqlx::query("UPDATE ai_proposals SET current_title_id = $2 WHERE current_title_id = $1").bind(from).bind(into).execute(&mut **tx).await?;
        sqlx::query("DELETE FROM titles WHERE id = $1").bind(from).execute(&mut **tx).await?;
        Ok(())
    })
}
