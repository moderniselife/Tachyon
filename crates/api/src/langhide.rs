//! Hiding titles that aren't in the owner's languages. A movie or episode is hidden when none of
//! its available copies has audio in a wanted language (a MULTi file with an English track is
//! fine; audio that can't be told is never hidden, only listed for review). The verdict is
//! materialised on `titles.lang_hidden` (seasons and shows: everything playable below is hidden)
//! and `files.lang_foreign` (migration 1200), kept current by a background pass over the leaves
//! the `files` triggers marked dirty, so browsing only ever reads a flag.
//!
//! Hidden items are missing as far as requests are concerned (`missing.rs`): they can be
//! requested in English, and when an English copy arrives the next pass unhides them. The
//! foreign copy then stays as another version, or is hidden with it when the admin chose so.

use std::collections::{BTreeMap, HashMap};

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::admin::AdminAuthed;
use crate::languages::{known_code, lang_name, norm};
use crate::{ApiError, ApiState};

const KEY: &str = "languageHiding";
/// Leaves judged per round trip.
const BATCH: i64 = 1000;
/// Rounds per pass; the worker comes back for the rest.
const MAX_ROUNDS: usize = 500;

// ---- settings -----------------------------------------------------------------------------

/// How a library differs from the global rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct LibraryRule {
    /// `default` (the global rule), `exempt` (never hidden) or `custom` (its own languages).
    pub mode: String,
    pub languages: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HideConfig {
    /// Off until the owner turns it on.
    pub enabled: bool,
    /// `any` (anime is never hidden) or `only` (anime must have audio in `anime_languages`).
    pub anime: String,
    pub anime_languages: Vec<String>,
    /// Library id to its rule.
    pub libraries: BTreeMap<String, LibraryRule>,
    /// When an English copy arrives: `keep` the foreign copy as another version, or `remove`
    /// (hide it from the catalog; the file on the source is never touched).
    pub when_replaced: String,
}

impl Default for HideConfig {
    fn default() -> Self {
        Self { enabled: false, anime: "any".into(), anime_languages: vec!["ja".into(), "en".into()], libraries: BTreeMap::new(), when_replaced: "keep".into() }
    }
}

pub async fn config(pool: &PgPool) -> Result<HideConfig, ApiError> {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = $1").bind(KEY).fetch_optional(pool).await?;
    let mut c: HideConfig = v.and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    if c.anime_languages.is_empty() {
        c.anime_languages = vec!["ja".into(), "en".into()];
    }
    Ok(c)
}

fn codes(v: &Value, what: &str) -> Result<Vec<String>, ApiError> {
    let list: Vec<String> = serde_json::from_value(v.clone()).map_err(|_| ApiError::bad_request(&format!("{what} must be a list of languages")))?;
    let mut out: Vec<String> = Vec::new();
    for l in list {
        let c = known_code(&l).ok_or_else(|| ApiError::bad_request(&format!("unknown language {l:?}")))?;
        if !out.contains(&c) {
            out.push(c);
        }
    }
    Ok(out)
}

/// Applies a settings update (any subset of the fields) to `cur`.
pub fn merged(cur: &HideConfig, b: &Value) -> Result<HideConfig, ApiError> {
    let mut c = cur.clone();
    if let Some(e) = b.get("enabled").and_then(Value::as_bool) {
        c.enabled = e;
    }
    if let Some(a) = b.get("anime").and_then(Value::as_str) {
        if !matches!(a, "any" | "only") {
            return Err(ApiError::bad_request("anime must be any or only"));
        }
        c.anime = a.into();
    }
    if let Some(l) = b.get("animeLanguages") {
        let l = codes(l, "animeLanguages")?;
        if l.is_empty() {
            return Err(ApiError::bad_request("pick at least one anime language"));
        }
        c.anime_languages = l;
    }
    if let Some(w) = b.get("whenReplaced").and_then(Value::as_str) {
        if !matches!(w, "keep" | "remove") {
            return Err(ApiError::bad_request("whenReplaced must be keep or remove"));
        }
        c.when_replaced = w.into();
    }
    if let Some(Value::Object(m)) = b.get("libraries") {
        let mut out = BTreeMap::new();
        for (id, r) in m {
            id.parse::<i64>().map_err(|_| ApiError::bad_request("library ids are numbers"))?;
            let mode = r.get("mode").and_then(Value::as_str).unwrap_or("default");
            if !matches!(mode, "default" | "exempt" | "custom") {
                return Err(ApiError::bad_request("a library's mode is default, exempt or custom"));
            }
            let languages = match r.get("languages") {
                Some(l) => codes(l, "languages")?,
                None => Vec::new(),
            };
            if mode == "custom" && languages.is_empty() {
                return Err(ApiError::bad_request("a library with its own languages needs at least one"));
            }
            if mode != "default" {
                out.insert(id.clone(), LibraryRule { mode: mode.into(), languages: if mode == "custom" { languages } else { Vec::new() } });
            }
        }
        c.libraries = out;
    }
    Ok(c)
}

/// What the request pipeline needs when hiding is on: releases in other languages are ruled out.
pub async fn release_pref(pool: &PgPool) -> Option<crate::releases::LangPref> {
    config(pool).await.ok().filter(|c| c.enabled)?;
    let l = crate::languages::config(pool).await.ok()?;
    Some(crate::releases::LangPref { preferred: l.preferred, original: None })
}

// ---- the decision -------------------------------------------------------------------------

/// What one copy says about its audio.
#[derive(Debug, Clone, Default)]
pub struct FileLang {
    /// Probed audio track languages as stored (possibly "und", "" ).
    pub tracks: Vec<String>,
    /// Languages in the release name (`"multi"` for MULTi).
    pub release_langs: Vec<String>,
    pub dual: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Audio {
    /// A track (or the name) has a wanted language.
    Wanted,
    /// Known audio, none of it wanted: these languages (ISO 639-1).
    Foreign(Vec<String>),
    /// Can't tell.
    Unknown,
}

/// Judges one copy. Probed tracks decide when they name a language; a track without one falls
/// back to the release name (iTA, GER, FRENCH, VOSTFR ...), then to the title's original language
/// when that is wanted. MULTi without a track list proves nothing either way.
pub fn file_audio(f: &FileLang, original: Option<&str>, wanted: &[String]) -> Audio {
    let mut known: Vec<String> = Vec::new();
    let mut unknown = f.tracks.is_empty();
    for t in &f.tracks {
        match norm(t) {
            Some(c) => {
                if !known.contains(&c) {
                    known.push(c);
                }
            }
            None => unknown = true,
        }
    }
    if known.iter().any(|c| wanted.contains(c)) {
        return Audio::Wanted;
    }
    if !unknown {
        return Audio::Foreign(known);
    }
    // Some audio is unlabelled: the release name speaks up.
    let named: Vec<String> = f.release_langs.iter().filter(|l| *l != "multi").filter_map(|l| norm(l)).collect();
    if named.iter().any(|c| wanted.contains(c)) {
        return Audio::Wanted;
    }
    let multi = f.dual || f.release_langs.iter().any(|l| l == "multi");
    if !multi {
        let mut all = known;
        for c in named {
            if !all.contains(&c) {
                all.push(c);
            }
        }
        if !all.is_empty() {
            return Audio::Foreign(all);
        }
        if original.and_then(norm).is_some_and(|o| wanted.contains(&o)) {
            return Audio::Wanted;
        }
    }
    Audio::Unknown
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Verdict {
    pub hidden: bool,
    pub unknown: bool,
    pub found: Vec<String>,
    /// Per copy (in the order given): has no wanted audio.
    pub foreign: Vec<bool>,
}

/// A movie or episode from its copies: hidden when every copy is foreign; unknown when none is
/// wanted but one can't be told. No copies: nothing to say.
pub fn decide(files: &[FileLang], original: Option<&str>, wanted: &[String]) -> Verdict {
    let audio: Vec<Audio> = files.iter().map(|f| file_audio(f, original, wanted)).collect();
    let foreign: Vec<bool> = audio.iter().map(|a| matches!(a, Audio::Foreign(_))).collect();
    if audio.is_empty() || audio.contains(&Audio::Wanted) {
        return Verdict { foreign, ..Verdict::default() };
    }
    if audio.contains(&Audio::Unknown) {
        return Verdict { unknown: true, foreign, ..Verdict::default() };
    }
    let mut found: Vec<String> = Vec::new();
    for a in &audio {
        if let Audio::Foreign(l) = a {
            for c in l {
                if !found.contains(c) {
                    found.push(c.clone());
                }
            }
        }
    }
    Verdict { hidden: true, found, foreign, ..Verdict::default() }
}

/// What the rules need to know about a movie or show.
#[derive(Debug, Clone, Default)]
pub struct Ctx {
    pub exempt: bool,
    pub library: Option<i64>,
    pub library_kind: Option<String>,
    pub original: Option<String>,
    pub genres: Vec<String>,
}

pub fn is_anime(c: &Ctx) -> bool {
    c.library_kind.as_deref() == Some("anime")
        || (c.original.as_deref().and_then(norm).as_deref() == Some("ja") && c.genres.iter().any(|g| g.eq_ignore_ascii_case("animation") || g.eq_ignore_ascii_case("anime")))
}

/// The languages a title needs audio in, or `None` when it is never hidden (exempt title, exempt
/// library, anime allowed in any language).
pub fn wanted_for(cfg: &HideConfig, preferred: &[String], c: &Ctx) -> Option<Vec<String>> {
    if c.exempt {
        return None;
    }
    let rule = c.library.and_then(|l| cfg.libraries.get(&l.to_string()));
    if rule.is_some_and(|r| r.mode == "exempt") {
        return None;
    }
    if is_anime(c) {
        return if cfg.anime == "only" { Some(cfg.anime_languages.clone()) } else { None };
    }
    match rule {
        Some(r) if r.mode == "custom" && !r.languages.is_empty() => Some(r.languages.clone()),
        _ => Some(preferred.to_vec()),
    }
}

// ---- the pass -----------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct LeafRow {
    id: i64,
    was_hidden: bool,
    root_exempt: bool,
    library_id: Option<i64>,
    library_kind: Option<String>,
    original: Option<String>,
    genres: Option<Value>,
}

#[derive(sqlx::FromRow)]
struct FileRow {
    title_id: i64,
    id: i64,
    release: Value,
    tracks: Vec<String>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Pass {
    pub judged: usize,
    pub hidden: usize,
    pub unhidden: usize,
}

/// Brings the flags in line with the rules for every leaf marked dirty (all of them after a
/// settings change or "Re-check now"). With hiding off it clears every flag instead.
pub async fn apply(pool: &PgPool) -> Result<Pass, ApiError> {
    // One pass at a time (the worker, a settings change and "Re-check now" may overlap).
    static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = LOCK.lock().await;
    let cfg = config(pool).await?;
    let mut pass = Pass::default();
    if !cfg.enabled {
        clear(pool).await?;
        return Ok(pass);
    }
    let preferred = crate::languages::config(pool).await?.preferred;
    for _ in 0..MAX_ROUNDS {
        let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM titles WHERE lang_dirty AND kind IN ('movie', 'episode') ORDER BY id LIMIT $1").bind(BATCH).fetch_all(pool).await?;
        if ids.is_empty() {
            break;
        }
        let p = judge(pool, &cfg, &preferred, &ids).await?;
        pass.judged += p.judged;
        pass.hidden += p.hidden;
        pass.unhidden += p.unhidden;
    }
    Ok(pass)
}

/// Hiding is off: nothing is hidden, and everything is judged again when it is turned on.
async fn clear(pool: &PgPool) -> Result<(), ApiError> {
    sqlx::query("UPDATE titles SET lang_hidden = false, lang_unknown = false, lang_found = '{}' WHERE lang_hidden OR lang_unknown OR cardinality(lang_found) > 0").execute(pool).await?;
    sqlx::query("UPDATE files SET lang_foreign = false WHERE lang_foreign").execute(pool).await?;
    sqlx::query("UPDATE titles SET lang_dirty = true WHERE kind IN ('movie', 'episode') AND NOT lang_dirty").execute(pool).await?;
    Ok(())
}

/// Judges `ids`. Their dirty marks are cleared first, so a change made while this runs marks
/// them again; if judging fails they are marked again too.
async fn judge(pool: &PgPool, cfg: &HideConfig, preferred: &[String], ids: &[i64]) -> Result<Pass, ApiError> {
    sqlx::query("UPDATE titles SET lang_dirty = false WHERE id = ANY($1) AND lang_dirty").bind(ids).execute(pool).await?;
    match judge_clean(pool, cfg, preferred, ids).await {
        Ok(p) => Ok(p),
        Err(e) => {
            let _ = sqlx::query("UPDATE titles SET lang_dirty = true WHERE id = ANY($1)").bind(ids).execute(pool).await;
            Err(e)
        }
    }
}

async fn judge_clean(pool: &PgPool, cfg: &HideConfig, preferred: &[String], ids: &[i64]) -> Result<Pass, ApiError> {
    let leaves: Vec<LeafRow> = sqlx::query_as(
        "SELECT t.id, t.lang_hidden AS was_hidden, root.lang_exempt AS root_exempt, root.library_id, lib.kind AS library_kind,
                root.metadata->>'originalLanguage' AS original, root.metadata->'genres' AS genres
         FROM titles t
         LEFT JOIN titles se ON t.kind = 'episode' AND se.id = t.parent_id
         JOIN titles root ON root.id = CASE WHEN t.kind = 'movie' THEN t.id ELSE se.parent_id END
         LEFT JOIN libraries lib ON lib.id = root.library_id
         WHERE t.id = ANY($1)",
    )
    .bind(ids)
    .fetch_all(pool)
    .await?;
    let files: Vec<FileRow> = sqlx::query_as(
        "SELECT f.title_id, f.id, f.release,
                COALESCE((SELECT array_agg(lower(coalesce(s.language, '')) ORDER BY s.idx) FROM streams s WHERE s.file_id = f.id AND s.kind = 'audio'), '{}') AS tracks
         FROM files f WHERE f.title_id = ANY($1) AND f.state = 'available' AND NOT f.suppressed",
    )
    .bind(ids)
    .fetch_all(pool)
    .await?;
    let mut by_leaf: HashMap<i64, Vec<(i64, FileLang)>> = HashMap::new();
    for f in files {
        let release_langs: Vec<String> = f.release.get("languages").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
        let dual = f.release.get("dualAudio").and_then(Value::as_bool).unwrap_or(false);
        by_leaf.entry(f.title_id).or_default().push((f.id, FileLang { tracks: f.tracks, release_langs, dual }));
    }
    let mut pass = Pass { judged: leaves.len(), ..Pass::default() };
    let (mut set_id, mut set_hidden, mut set_unknown, mut set_found) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut foreign_on, mut foreign_off): (Vec<i64>, Vec<i64>) = (Vec::new(), Vec::new());
    let mut retire: Vec<i64> = Vec::new();
    for l in &leaves {
        let ctx = Ctx { exempt: l.root_exempt, library: l.library_id, library_kind: l.library_kind.clone(), original: l.original.clone(), genres: l.genres.as_ref().and_then(|g| serde_json::from_value(g.clone()).ok()).unwrap_or_default() };
        let copies = by_leaf.get(&l.id).map(Vec::as_slice).unwrap_or_default();
        let v = match wanted_for(cfg, preferred, &ctx) {
            Some(w) => decide(&copies.iter().map(|c| c.1.clone()).collect::<Vec<_>>(), l.original.as_deref(), &w),
            None => Verdict { foreign: vec![false; copies.len()], ..Verdict::default() },
        };
        for ((id, _), f) in copies.iter().zip(&v.foreign) {
            if *f { foreign_on.push(*id) } else { foreign_off.push(*id) }
        }
        // A title that was hidden and now has a copy it wants: the foreign copies can go.
        if l.was_hidden && !v.hidden && cfg.when_replaced == "remove" {
            retire.extend(copies.iter().zip(&v.foreign).filter(|(_, f)| **f).map(|(c, _)| c.0));
        }
        pass.hidden += usize::from(v.hidden && !l.was_hidden);
        pass.unhidden += usize::from(!v.hidden && l.was_hidden);
        set_id.push(l.id);
        set_hidden.push(v.hidden);
        set_unknown.push(v.unknown);
        set_found.push(v.found.join(","));
    }
    sqlx::query(
        "UPDATE titles t SET lang_hidden = u.h, lang_unknown = u.k, lang_found = CASE WHEN u.f = '' THEN '{}' ELSE string_to_array(u.f, ',') END
         FROM unnest($1::bigint[], $2::bool[], $3::bool[], $4::text[]) AS u(id, h, k, f) WHERE t.id = u.id",
    )
    .bind(&set_id)
    .bind(&set_hidden)
    .bind(&set_unknown)
    .bind(&set_found)
    .execute(pool)
    .await?;
    sqlx::query("UPDATE files SET lang_foreign = true WHERE id = ANY($1) AND NOT lang_foreign").bind(&foreign_on).execute(pool).await?;
    sqlx::query("UPDATE files SET lang_foreign = false WHERE id = ANY($1) AND lang_foreign").bind(&foreign_off).execute(pool).await?;
    if !retire.is_empty() {
        sqlx::query("UPDATE files SET state = 'dead', suppressed = true WHERE id = ANY($1)").bind(&retire).execute(pool).await?;
    }
    sqlx::query("SELECT tachyon_refresh_lang_hidden($1)").bind(&set_id).execute(pool).await?;
    Ok(pass)
}

/// Marks every movie and episode for judging again.
pub async fn mark_all(pool: &PgPool) -> Result<(), ApiError> {
    sqlx::query("UPDATE titles SET lang_dirty = true WHERE kind IN ('movie', 'episode') AND NOT lang_dirty").execute(pool).await?;
    Ok(())
}

/// Marks a movie, or the episodes of a show, for judging again.
async fn mark_root(pool: &PgPool, root: i64) -> Result<(), ApiError> {
    sqlx::query(
        "UPDATE titles SET lang_dirty = true WHERE NOT lang_dirty AND kind IN ('movie', 'episode')
           AND (id = $1 OR parent_id IN (SELECT id FROM titles WHERE parent_id = $1))",
    )
    .bind(root)
    .execute(pool)
    .await?;
    Ok(())
}

/// Judges what ingest, a probe or a scan touched (cheap when nothing is dirty), every 20 seconds.
pub fn spawn_worker(pool: PgPool) {
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        loop {
            let run = async {
                let cfg = config(&pool).await?;
                if cfg.enabled {
                    let dirty: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM titles WHERE lang_dirty AND kind IN ('movie', 'episode'))").fetch_one(&pool).await?;
                    if dirty {
                        apply(&pool).await?;
                    }
                }
                Ok::<(), ApiError>(())
            };
            if let Err(e) = run.await {
                tracing::warn!("language hiding worker: {}", e.message);
            }
            tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        }
    });
}

// ---- the admin API ------------------------------------------------------------------------

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/language-hiding", get(get_all).put(put_config))
        .route("/language-hiding/recheck", post(recheck))
        .route("/language-hiding/titles", get(titles))
        .route("/language-hiding/title/:id/:action", post(title_action))
}

async fn counts(pool: &PgPool) -> Result<Value, ApiError> {
    let (episodes, films, shows, unknown, exempt, pending): (i64, i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM titles WHERE lang_hidden AND kind = 'episode'),
                (SELECT count(*) FROM titles WHERE lang_hidden AND kind = 'movie'),
                (SELECT count(*) FROM titles WHERE lang_hidden AND kind = 'show'),
                (SELECT count(*) FROM titles WHERE lang_unknown AND kind IN ('movie', 'episode')),
                (SELECT count(*) FROM titles WHERE lang_exempt),
                (SELECT count(*) FROM titles WHERE lang_dirty AND kind IN ('movie', 'episode'))",
    )
    .fetch_one(pool)
    .await?;
    Ok(json!({ "episodes": episodes, "films": films, "shows": shows, "unknown": unknown, "exempt": exempt, "pending": pending }))
}

async fn all_json(pool: &PgPool) -> Result<Value, ApiError> {
    let c = config(pool).await?;
    let l = crate::languages::config(pool).await?;
    let libs: Vec<(i64, String, String)> = sqlx::query_as("SELECT id, name, kind FROM libraries ORDER BY id").fetch_all(pool).await?;
    let mut v = serde_json::to_value(&c).unwrap_or_default();
    v["preferred"] = json!(l.preferred);
    v["languages"] = json!(crate::languages::language_list());
    v["libraryList"] = json!(libs.iter().map(|(id, name, kind)| json!({"id": id.to_string(), "name": name, "kind": kind})).collect::<Vec<_>>());
    v["counts"] = counts(pool).await?;
    Ok(v)
}

async fn get_all(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    Ok(Json(all_json(st.catalog.pool()).await?))
}

/// Saves the settings and judges everything again in the background when a rule changed.
async fn put_config(State(st): State<ApiState>, _a: AdminAuthed, Json(b): Json<Value>) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let cur = config(pool).await?;
    let new = merged(&cur, &b)?;
    let langs = crate::languages::config(pool).await?;
    let mut changed = new != cur;
    if b.get("preferred").is_some() {
        let l2 = crate::languages::merged(&langs, &json!({ "preferred": b["preferred"] }))?;
        if l2 != langs {
            crate::languages::save_config(pool, &l2).await?;
            changed = true;
        }
    }
    sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value").bind(KEY).bind(serde_json::to_value(&new).unwrap_or_default()).execute(pool).await?;
    if changed {
        mark_all(pool).await?;
        let p = pool.clone();
        tokio::spawn(async move {
            if let Err(e) = apply(&p).await {
                tracing::warn!("language hiding: {}", e.message);
            }
        });
    }
    Ok(Json(all_json(pool).await?))
}

/// "Re-check now": every title again, in the background (the counts show the progress).
async fn recheck(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    mark_all(pool).await?;
    let p = pool.clone();
    tokio::spawn(async move {
        if let Err(e) = apply(&p).await {
            tracing::warn!("language hiding: {}", e.message);
        }
    });
    Ok(Json(json!({ "counts": counts(pool).await? })))
}

#[derive(sqlx::FromRow)]
struct ListRow {
    id: i64,
    kind: String,
    name: String,
    year: Option<i32>,
    tmdb_id: Option<i64>,
    found: Vec<String>,
    kept: bool,
    exempt: bool,
    hidden_episodes: i64,
}

fn list_json(r: &ListRow) -> Value {
    json!({
        "id": r.id.to_string(), "kind": r.kind, "title": r.name, "year": r.year, "tmdbId": r.tmdb_id,
        "found": r.found.iter().map(|c| json!({"code": c, "name": lang_name(c)})).collect::<Vec<_>>(),
        "summary": crate::missing::only_in(&r.found), "kept": r.kept, "exempt": r.exempt, "hiddenEpisodes": r.hidden_episodes,
    })
}

const LIST_COLS: &str = "t.id, t.kind, t.name, t.year, t.tmdb_id, t.lang_kept AS kept, t.lang_exempt AS exempt";

/// The "Not in your language" list: hidden movies and shows, the exempt ones, and what could not
/// be judged.
async fn titles(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let hidden: Vec<ListRow> = sqlx::query_as(&format!(
        "SELECT {LIST_COLS}, t.lang_found AS found, 0::bigint AS hidden_episodes FROM titles t WHERE t.lang_hidden AND t.kind = 'movie'
         UNION ALL
         SELECT {LIST_COLS}, COALESCE(x.found, '{{}}') AS found, x.n AS hidden_episodes FROM titles t
         CROSS JOIN LATERAL (SELECT array_agg(DISTINCT l) AS found, count(*) AS n FROM titles se JOIN titles e ON e.parent_id = se.id AND e.lang_hidden
                             LEFT JOIN LATERAL unnest(e.lang_found) l ON true WHERE se.parent_id = t.id) x
         WHERE t.lang_hidden AND t.kind = 'show'
         ORDER BY 3 LIMIT 500"
    ))
    .fetch_all(pool)
    .await?;
    let exempt: Vec<ListRow> = sqlx::query_as(&format!("SELECT {LIST_COLS}, t.lang_found AS found, 0::bigint AS hidden_episodes FROM titles t WHERE t.lang_exempt ORDER BY t.sort_name LIMIT 500")).fetch_all(pool).await?;
    let unknown: Vec<ListRow> = sqlx::query_as(&format!(
        "SELECT {LIST_COLS}, '{{}}'::text[] AS found, 0::bigint AS hidden_episodes FROM titles t WHERE t.lang_unknown AND t.kind = 'movie' ORDER BY t.sort_name LIMIT 200"
    ))
    .fetch_all(pool)
    .await?;
    let unknown_shows: Vec<(i64, String, Option<i32>, i64)> = sqlx::query_as(
        "SELECT sh.id, sh.name, sh.year, count(*) FROM titles e JOIN titles se ON se.id = e.parent_id JOIN titles sh ON sh.id = se.parent_id
         WHERE e.lang_unknown AND e.kind = 'episode' GROUP BY sh.id, sh.name, sh.year ORDER BY sh.name LIMIT 200",
    )
    .fetch_all(pool)
    .await?;
    Ok(Json(json!({
        "hidden": hidden.iter().map(list_json).collect::<Vec<_>>(),
        "exempt": exempt.iter().map(list_json).collect::<Vec<_>>(),
        "unknown": unknown.iter().map(list_json).chain(unknown_shows.iter().map(|(id, name, year, n)| json!({"id": id.to_string(), "kind": "show", "title": name, "year": year, "unknownEpisodes": n}))).collect::<Vec<_>>(),
        "counts": counts(pool).await?,
    })))
}

/// Request English / Keep / Mark as fine, for a hidden movie or show.
async fn title_action(State(st): State<ApiState>, a: AdminAuthed, Path((id, action)): Path<(i64, String)>) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    #[derive(sqlx::FromRow)]
    struct Target {
        kind: String,
        name: String,
        year: Option<i32>,
        tmdb_id: Option<i64>,
        poster: Option<String>,
    }
    let Target { kind, name, year, tmdb_id, poster } = sqlx::query_as("SELECT kind, name, year, tmdb_id, metadata->>'posterPath' AS poster FROM titles WHERE id = $1 AND kind IN ('movie', 'show')")
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(|| ApiError::not_found("no such movie or show"))?;
    match action.as_str() {
        "keep" | "unkeep" => {
            sqlx::query("UPDATE titles SET lang_kept = $2 WHERE id = $1").bind(id).bind(action == "keep").execute(pool).await?;
        }
        "exempt" | "unexempt" => {
            sqlx::query("UPDATE titles SET lang_exempt = $2 WHERE id = $1").bind(id).bind(action == "exempt").execute(pool).await?;
            mark_root(pool, id).await?;
            apply(pool).await?;
        }
        "request" => {
            let tmdb_id = tmdb_id.ok_or_else(|| ApiError::bad_request("this title has no TMDB match, so it can't be requested"))?;
            let (media_type, episodes): (&str, Vec<crate::missing::Ep>) = if kind == "movie" {
                ("movie", Vec::new())
            } else {
                let eps: Vec<(i32, i32)> = sqlx::query_as(
                    "SELECT se.season_number, e.episode_number FROM titles se JOIN titles e ON e.parent_id = se.id AND e.lang_hidden
                     WHERE se.parent_id = $1 AND se.season_number IS NOT NULL ORDER BY 1, 2",
                )
                .bind(id)
                .fetch_all(pool)
                .await?;
                ("tv", eps.into_iter().map(|(season, episode)| crate::missing::Ep { season, episode }).collect())
            };
            request_english(pool, a.0.user, a.0.profile.0, media_type, tmdb_id, &name, year, poster.as_deref(), episodes).await?;
            sqlx::query("UPDATE titles SET lang_kept = false WHERE id = $1").bind(id).execute(pool).await?;
        }
        _ => return Err(ApiError::not_found("unknown action")),
    }
    Ok(Json(json!({ "ok": true, "counts": counts(pool).await? })))
}

/// Files a request (approved: the admin asked) for the episodes or movie that are only in
/// another language; the normal pipeline then searches for an English release.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn request_english(pool: &PgPool, user: i64, profile: i64, media_type: &str, tmdb_id: i64, title: &str, year: Option<i32>, poster: Option<&str>, episodes: Vec<crate::missing::Ep>) -> Result<(), ApiError> {
    let (seasons, eps) = if media_type == "tv" {
        let old: Option<(Option<Value>, Option<Value>)> = sqlx::query_as("SELECT seasons, episodes FROM media_requests WHERE media_type = 'tv' AND tmdb_id = $1 AND user_id = $2 AND status NOT IN ('available', 'declined', 'failed')")
            .bind(tmdb_id)
            .bind(user)
            .fetch_optional(pool)
            .await?;
        let old = old.map(|(s, e)| (s.and_then(|v| serde_json::from_value::<Vec<i32>>(v).ok()), e.and_then(|v| serde_json::from_value::<Vec<crate::missing::Ep>>(v).ok()).unwrap_or_default()));
        crate::missing::merge_parts(old, None, episodes)
    } else {
        (None, Vec::new())
    };
    sqlx::query(
        "INSERT INTO media_requests (user_id, profile_id, media_type, tmdb_id, title, year, poster_path, seasons, backend, status, episodes, detail)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'native', 'approved', $9, 'English copy wanted')
         ON CONFLICT (media_type, tmdb_id, user_id) DO UPDATE SET seasons = EXCLUDED.seasons, episodes = EXCLUDED.episodes, backend = 'native',
             status = CASE WHEN media_requests.status IN ('declined', 'failed', 'available', 'pending') THEN 'approved' ELSE media_requests.status END,
             attempts = CASE WHEN media_requests.status IN ('declined', 'failed', 'available') THEN 0 ELSE media_requests.attempts END,
             fulfilled = CASE WHEN media_requests.status IN ('declined', 'failed', 'available') THEN '[]'::jsonb ELSE media_requests.fulfilled END,
             next_try_at = CASE WHEN media_requests.status IN ('declined', 'failed', 'available') THEN NULL ELSE media_requests.next_try_at END, updated_at = now()",
    )
    .bind(user)
    .bind(profile)
    .bind(media_type)
    .bind(tmdb_id)
    .bind(title)
    .bind(year)
    .bind(poster)
    .bind(seasons.as_ref().map(|v| json!(v)))
    .bind((!eps.is_empty()).then(|| json!(eps)))
    .execute(pool)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }
    fn file(tracks: &[&str], rel: &[&str]) -> FileLang {
        FileLang { tracks: s(tracks), release_langs: s(rel), dual: false }
    }
    fn en() -> Vec<String> {
        s(&["en"])
    }

    #[test]
    fn multi_with_an_english_track_is_fine() {
        let v = decide(&[file(&["ger", "eng"], &["multi"])], Some("en"), &en());
        assert!(!v.hidden && !v.unknown);
        assert!(!v.foreign[0]);
        // A MULTi name proves nothing without tracks: not hidden, but for review.
        let v = decide(&[file(&[], &["multi", "fr"])], Some("en"), &en());
        assert!(!v.hidden && v.unknown);
        // MULTi whose probed tracks hold no English is a foreign copy all the same.
        let v = decide(&[file(&["ger", "fre"], &["multi"])], Some("en"), &en());
        assert!(v.hidden);
        assert_eq!(v.found, s(&["de", "fr"]));
    }

    #[test]
    fn filename_markers_decide_when_tracks_do_not() {
        let v = decide(&[file(&["und"], &["it"])], Some("en"), &en());
        assert!(v.hidden);
        assert_eq!(v.found, s(&["it"]));
        // Unlabelled audio of an English original is English.
        let v = decide(&[file(&["und"], &[])], Some("en"), &en());
        assert!(!v.hidden && !v.unknown);
        // ... of a Korean original it is unknown: shown, and listed for review.
        let v = decide(&[file(&["und"], &[])], Some("ko"), &en());
        assert!(!v.hidden && v.unknown);
        // A name that says ENGLISH rescues an unlabelled track.
        assert!(!decide(&[file(&["und"], &["en"])], Some("fr"), &en()).hidden);
        // Never probed and nothing in the name: unknown.
        let v = decide(&[file(&[], &[])], None, &en());
        assert!(!v.hidden && v.unknown);
    }

    #[test]
    fn hidden_only_when_every_copy_is_foreign() {
        let v = decide(&[file(&["ger"], &[]), file(&["fre"], &[])], Some("en"), &en());
        assert!(v.hidden);
        assert_eq!(v.foreign, vec![true, true]);
        // One English copy brings it back, and the German one is flagged as foreign (not the default).
        let v = decide(&[file(&["ger"], &[]), file(&["eng"], &[])], Some("en"), &en());
        assert!(!v.hidden);
        assert_eq!(v.foreign, vec![true, false]);
        // An unknown copy beside a foreign one: not hidden.
        let v = decide(&[file(&["ger"], &[]), file(&[], &[])], Some("ko"), &en());
        assert!(!v.hidden && v.unknown);
        assert!(!decide(&[], Some("en"), &en()).hidden);
        // A foreign original is hidden too: this is not about dubs.
        assert!(decide(&[file(&["fre"], &[])], Some("fr"), &en()).hidden);
    }

    #[test]
    fn anime_rules() {
        let mut cfg = HideConfig::default();
        let anime = Ctx { library_kind: Some("anime".into()), ..Ctx::default() };
        let tagged = Ctx { original: Some("ja".into()), genres: s(&["Animation", "Drama"]), ..Ctx::default() };
        let plain = Ctx { original: Some("ja".into()), genres: s(&["Drama"]), ..Ctx::default() };
        assert!(is_anime(&anime) && is_anime(&tagged) && !is_anime(&plain));
        // Allowed in any language by default.
        assert_eq!(wanted_for(&cfg, &en(), &anime), None);
        assert_eq!(wanted_for(&cfg, &en(), &tagged), None);
        assert_eq!(wanted_for(&cfg, &en(), &plain), Some(en()));
        // Only Japanese and English: a German dub of an anime is hidden, a Japanese one is not.
        cfg.anime = "only".into();
        let w = wanted_for(&cfg, &en(), &anime).unwrap();
        assert_eq!(w, s(&["ja", "en"]));
        assert!(decide(&[file(&["ger"], &[])], Some("ja"), &w).hidden);
        assert!(!decide(&[file(&["jpn"], &[])], Some("ja"), &w).hidden);
        assert_eq!(wanted_for(&cfg, &en(), &plain), Some(en()), "only anime follows the anime rule");
    }

    #[test]
    fn library_and_title_overrides() {
        let mut cfg = HideConfig::default();
        cfg.libraries.insert("7".into(), LibraryRule { mode: "exempt".into(), languages: vec![] });
        cfg.libraries.insert("8".into(), LibraryRule { mode: "custom".into(), languages: s(&["fr", "en"]) });
        let in_lib = |l| Ctx { library: Some(l), ..Ctx::default() };
        assert_eq!(wanted_for(&cfg, &en(), &in_lib(7)), None, "World cinema is exempt");
        assert_eq!(wanted_for(&cfg, &en(), &in_lib(8)), Some(s(&["fr", "en"])));
        assert_eq!(wanted_for(&cfg, &en(), &in_lib(9)), Some(en()));
        assert_eq!(wanted_for(&cfg, &en(), &Ctx { exempt: true, ..in_lib(9) }), None, "marked as fine");
    }

    #[test]
    fn settings_validate() {
        let c = HideConfig::default();
        assert!(!c.enabled, "off until the owner turns it on");
        assert_eq!(c.anime, "any");
        let n = merged(&c, &json!({"enabled": true, "anime": "only", "animeLanguages": ["Japanese", "eng"], "libraries": {"3": {"mode": "exempt"}, "4": {"mode": "default"}}})).unwrap();
        assert!(n.enabled);
        assert_eq!(n.anime_languages, s(&["ja", "en"]));
        assert_eq!(n.libraries.len(), 1, "default rules are not stored");
        assert!(merged(&c, &json!({"anime": "some"})).is_err());
        assert!(merged(&c, &json!({"animeLanguages": []})).is_err());
        assert!(merged(&c, &json!({"animeLanguages": ["klingon"]})).is_err());
        assert!(merged(&c, &json!({"libraries": {"x": {"mode": "exempt"}}})).is_err());
        assert!(merged(&c, &json!({"libraries": {"1": {"mode": "custom"}}})).is_err());
    }
}
