//! Wrong-language copies: a movie, or a show's episodes, whose every available copy has audio
//! only in a language nobody wants (a German or French dub of an English title). Detection is a
//! SQL pass (daily, and when the probe backlog empties); replacement searches the native indexer
//! with a strong preference for the wanted language (`releases::lang_fit`) and either proposes
//! the release to an admin ("ask") or sends it straight to the download client ("automatic").
//! When the new copy arrives the old one is hidden from the catalog (`files.suppressed`; the file
//! on the source is never touched), unless the admin chose to keep old copies.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::admin::AdminAuthed;
use crate::releases::{pick_healthy, pick_with, LangPref, Release, Want};
use crate::{ApiError, ApiState};

const KEY: &str = "languages";
/// How long a sent release gets to arrive before it is searched for again.
const ARRIVAL_HOURS: i32 = 24;
const MAX_ATTEMPTS: i32 = 8;
/// Indexer searches for one item in one pass.
const MAX_SEARCHES: usize = 25;

// ---- languages ----------------------------------------------------------------------------

/// ISO 639-1, other names a language goes by in tracks and tags, display name.
const LANGS: &[(&str, &[&str], &str)] = &[
    ("en", &["eng", "english"], "English"),
    ("de", &["ger", "deu", "german", "deutsch"], "German"),
    ("fr", &["fre", "fra", "french"], "French"),
    ("es", &["spa", "spanish", "castilian"], "Spanish"),
    ("it", &["ita", "italian"], "Italian"),
    ("pt", &["por", "portuguese"], "Portuguese"),
    ("nl", &["dut", "nld", "dutch"], "Dutch"),
    ("ru", &["rus", "russian"], "Russian"),
    ("ja", &["jpn", "japanese"], "Japanese"),
    ("ko", &["kor", "korean"], "Korean"),
    (
        "zh",
        &["chi", "zho", "cmn", "yue", "cn", "chinese"],
        "Chinese",
    ),
    ("sv", &["swe", "swedish"], "Swedish"),
    ("da", &["dan", "danish"], "Danish"),
    (
        "no",
        &["nor", "nob", "nno", "nb", "nn", "norwegian"],
        "Norwegian",
    ),
    ("fi", &["fin", "finnish"], "Finnish"),
    ("pl", &["pol", "polish"], "Polish"),
    ("tr", &["tur", "turkish"], "Turkish"),
    ("hi", &["hin", "hindi"], "Hindi"),
    ("ar", &["ara", "arabic"], "Arabic"),
    ("cs", &["cze", "ces", "czech"], "Czech"),
    ("hu", &["hun", "hungarian"], "Hungarian"),
    ("el", &["gre", "ell", "greek"], "Greek"),
    ("he", &["heb", "hebrew", "iw"], "Hebrew"),
    ("th", &["tha", "thai"], "Thai"),
    ("uk", &["ukr", "ukrainian"], "Ukrainian"),
    ("ro", &["rum", "ron", "romanian"], "Romanian"),
    ("vi", &["vie", "vietnamese"], "Vietnamese"),
    ("id", &["ind", "indonesian"], "Indonesian"),
];

/// A track or tag language as ISO 639-1; `None` when it says nothing ("und", empty, "mul").
pub fn norm(s: &str) -> Option<String> {
    let s = s.trim().to_ascii_lowercase();
    let base = s.split(['-', '_']).next().unwrap_or("");
    if matches!(
        base,
        "" | "und" | "mul" | "mis" | "zxx" | "qaa" | "unknown" | "undefined"
    ) {
        return None;
    }
    Some(
        LANGS
            .iter()
            .find(|(c, al, _)| *c == base || al.contains(&base))
            .map(|(c, _, _)| (*c).to_string())
            .unwrap_or_else(|| base.to_string()),
    )
}

/// Every name the configured audio languages go by in tracks and tags, lower case.
pub async fn audio_language_names(pool: &PgPool) -> Result<Vec<String>, ApiError> {
    let mut out = vec![];
    for c in config(pool).await?.preferred {
        out.push(c.clone());
        if let Some((_, al, n)) = LANGS.iter().find(|(k, _, _)| *k == c) {
            out.extend(al.iter().map(|a| a.to_string()));
            out.push(n.to_lowercase());
        }
    }
    Ok(out)
}

pub fn lang_name(code: &str) -> String {
    LANGS
        .iter()
        .find(|(c, _, _)| *c == code)
        .map(|(_, _, n)| (*n).to_string())
        .unwrap_or_else(|| code.to_string())
}

/// Every spelling of the codes, for matching track languages in SQL.
fn spellings(codes: &[String]) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for c in codes {
        v.push(c.clone());
        if let Some((_, al, n)) = LANGS.iter().find(|(x, _, _)| x == c) {
            v.extend(al.iter().map(|a| (*a).to_string()));
            v.push(n.to_ascii_lowercase());
        }
    }
    v
}

// ---- the rules ----------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Fine,
    /// A dub: audio in these languages (ISO 639-1), none of them wanted or the original.
    Wrong(Vec<String>),
}

/// Whether one copy has the audio wanted. `tracks` are the probed audio languages as stored
/// (possibly "und"), `release_langs` the languages in the release name (`"multi"` for MULTi),
/// `original` the title's original language. Unknown track languages fall back to the release
/// name, then to the original language; original-language audio is never a dub, and a copy
/// whose language can't be told is left alone.
pub fn classify(
    tracks: &[String],
    release_langs: &[String],
    dual: bool,
    original: Option<&str>,
    preferred: &[String],
) -> Verdict {
    let mut known: Vec<String> = Vec::new();
    let mut unknown = tracks.is_empty();
    for t in tracks {
        match norm(t) {
            Some(c) if !known.contains(&c) => known.push(c),
            Some(_) => {}
            None => unknown = true,
        }
    }
    let wanted = |k: &[String]| k.iter().any(|c| preferred.contains(c));
    if wanted(&known) {
        return Verdict::Fine;
    }
    let original = original.and_then(norm);
    if unknown {
        if dual || release_langs.iter().any(|l| l == "multi") {
            return Verdict::Fine;
        }
        let named: Vec<String> = release_langs.iter().filter_map(|l| norm(l)).collect();
        let fill = if named.is_empty() {
            original.iter().cloned().collect()
        } else {
            named
        };
        for c in fill {
            if !known.contains(&c) {
                known.push(c);
            }
        }
    }
    let Some(orig) = original else {
        return Verdict::Fine;
    };
    if known.is_empty() || wanted(&known) || known.contains(&orig) {
        return Verdict::Fine;
    }
    Verdict::Wrong(known)
}

/// One movie, or one season of a show, with nothing but wrong-language copies.
#[derive(Debug, Clone, PartialEq)]
pub struct Unit {
    pub root: i64,
    pub season: Option<i32>,
    pub episodes: Vec<i32>,
    pub whole: bool,
    pub found: Vec<String>,
    pub files: Vec<i64>,
    pub leaves: Vec<i64>,
}

// ---- settings -----------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// Audio languages wanted (ISO 639-1).
    pub preferred: Vec<String>,
    /// `off`, `ask` (an admin reviews each replacement) or `automatic`.
    pub replace: String,
    /// Keep the wrong-language copy as a secondary version after replacing it.
    pub keep_old: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            preferred: vec!["en".into()],
            replace: "ask".into(),
            keep_old: false,
        }
    }
}

pub async fn config(pool: &PgPool) -> Result<Config, ApiError> {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
        .bind(KEY)
        .fetch_optional(pool)
        .await?;
    let mut c: Config = v
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    if c.preferred.is_empty() {
        c.preferred = vec!["en".into()];
    }
    Ok(c)
}

pub(crate) fn merged(cur: &Config, b: &Value) -> Result<Config, ApiError> {
    let mut c = cur.clone();
    if let Some(p) = b.get("preferred") {
        let list: Vec<String> = serde_json::from_value(p.clone())
            .map_err(|_| ApiError::bad_request("preferred must be a list of language codes"))?;
        let mut out: Vec<String> = Vec::new();
        for l in list {
            let code = norm(&l)
                .filter(|c| LANGS.iter().any(|(x, _, _)| x == c))
                .ok_or_else(|| ApiError::bad_request(&format!("unknown language {l:?}")))?;
            if !out.contains(&code) {
                out.push(code);
            }
        }
        if out.is_empty() {
            return Err(ApiError::bad_request(
                "pick at least one preferred language",
            ));
        }
        c.preferred = out;
    }
    if let Some(r) = b.get("replace").and_then(Value::as_str) {
        if !matches!(r, "off" | "ask" | "automatic") {
            return Err(ApiError::bad_request(
                "replace must be off, ask or automatic",
            ));
        }
        c.replace = r.into();
    }
    if let Some(k) = b.get("keepOld").and_then(Value::as_bool) {
        c.keep_old = k;
    }
    Ok(c)
}

/// A language name or code from the settings as an ISO 639-1 code we know; `None` otherwise.
pub(crate) fn known_code(l: &str) -> Option<String> {
    norm(l).filter(|c| LANGS.iter().any(|(x, _, _)| x == c))
}

/// The language list for the settings screens.
pub(crate) fn language_list() -> Vec<Value> {
    LANGS
        .iter()
        .map(|(c, _, n)| json!({"code": c, "name": n}))
        .collect()
}

pub(crate) async fn save_config(pool: &PgPool, c: &Config) -> Result<(), ApiError> {
    sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value").bind(KEY).bind(serde_json::to_value(c).unwrap_or_default()).execute(pool).await?;
    Ok(())
}

fn config_json(c: &Config) -> Value {
    json!({
        "preferred": c.preferred, "replace": c.replace, "keepOld": c.keep_old,
        "languages": LANGS.iter().map(|(c, _, n)| json!({"code": c, "name": n})).collect::<Vec<_>>(),
    })
}

// ---- detection ----------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct Row {
    file_id: i64,
    leaf_id: i64,
    root_id: i64,
    season: Option<i32>,
    episode: Option<i32>,
    orig: Option<String>,
    release: Value,
    tracks: Vec<String>,
}

/// Finds the flagged movies and seasons, library-wide or (with `scope`, a movie or show id) for one
/// title. Titles that have any copy with a wanted-language track or name never leave SQL.
pub async fn detect(
    pool: &PgPool,
    cfg: &Config,
    scope: Option<i64>,
) -> Result<Vec<Unit>, ApiError> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT f.id AS file_id, t.id AS leaf_id, root.id AS root_id, se.season_number AS season, t.episode_number AS episode,
                root.metadata->>'originalLanguage' AS orig, f.release,
                COALESCE((SELECT array_agg(lower(coalesce(s.language, '')) ORDER BY s.idx) FROM streams s WHERE s.file_id = f.id AND s.kind = 'audio'), '{}') AS tracks
         FROM titles t
         JOIN files f ON f.title_id = t.id AND f.state = 'available'
         LEFT JOIN titles se ON t.kind = 'episode' AND se.id = t.parent_id
         JOIN titles root ON root.id = CASE WHEN t.kind = 'movie' THEN t.id ELSE se.parent_id END
         WHERE t.kind IN ('movie', 'episode')
           AND ($3::bigint IS NULL OR root.id = $3)
           AND NOT EXISTS (SELECT 1 FROM files g JOIN streams s ON s.file_id = g.id AND s.kind = 'audio'
                           WHERE g.title_id = t.id AND g.state = 'available' AND lower(s.language) = ANY($1))
           AND NOT EXISTS (SELECT 1 FROM files g WHERE g.title_id = t.id AND g.state = 'available' AND g.release->'languages' ?| $2)",
    )
    .bind(spellings(&cfg.preferred))
    .bind(&cfg.preferred)
    .bind(scope)
    .fetch_all(pool)
    .await?;
    // Per leaf: flagged only when every copy is wrong.
    struct Leaf {
        root: i64,
        season: Option<i32>,
        episode: Option<i32>,
        files: Vec<i64>,
        found: BTreeSet<String>,
        wrong: usize,
    }
    let mut leaves: BTreeMap<i64, Leaf> = BTreeMap::new();
    for r in rows {
        let langs: Vec<String> = r
            .release
            .get("languages")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        let dual = r
            .release
            .get("dualAudio")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let l = leaves.entry(r.leaf_id).or_insert(Leaf {
            root: r.root_id,
            season: r.season,
            episode: r.episode,
            files: vec![],
            found: BTreeSet::new(),
            wrong: 0,
        });
        l.files.push(r.file_id);
        if let Verdict::Wrong(f) =
            classify(&r.tracks, &langs, dual, r.orig.as_deref(), &cfg.preferred)
        {
            l.wrong += 1;
            l.found.extend(f);
        }
    }
    // The prefilter only saw titles without a wanted track; leaves with a copy that classifies
    // fine (unknown language, original audio) are dropped here.
    let flagged: Vec<(i64, Leaf)> = leaves
        .into_iter()
        .filter(|(_, l)| l.wrong == l.files.len())
        .collect();
    let mut by: BTreeMap<(i64, Option<i32>), Unit> = BTreeMap::new();
    for (leaf, l) in flagged {
        let u = by.entry((l.root, l.season)).or_insert(Unit {
            root: l.root,
            season: l.season,
            episodes: vec![],
            whole: l.season.is_none(),
            found: vec![],
            files: vec![],
            leaves: vec![],
        });
        u.episodes.extend(l.episode);
        u.files.extend(l.files);
        u.leaves.push(leaf);
        for f in l.found {
            if !u.found.contains(&f) {
                u.found.push(f);
            }
        }
    }
    // Whole season: the flagged episodes are every episode the season has files for.
    let roots: Vec<i64> = by.keys().map(|k| k.0).collect();
    let have: Vec<(i64, i32, i64)> = sqlx::query_as(
        "SELECT se.parent_id, se.season_number, count(DISTINCT e.id) FROM titles se
         JOIN titles e ON e.parent_id = se.id AND e.kind = 'episode'
         WHERE se.kind = 'season' AND se.parent_id = ANY($1) AND se.season_number IS NOT NULL
           AND EXISTS (SELECT 1 FROM files f WHERE f.title_id = e.id AND f.state = 'available')
         GROUP BY 1, 2",
    )
    .bind(&roots)
    .fetch_all(pool)
    .await?;
    let have: HashMap<(i64, i32), i64> = have.into_iter().map(|(r, s, n)| ((r, s), n)).collect();
    let mut out: Vec<Unit> = by.into_values().collect();
    for u in &mut out {
        u.episodes.sort_unstable();
        u.episodes.dedup();
        if let Some(s) = u.season {
            u.whole = have
                .get(&(u.root, s))
                .is_some_and(|n| *n as usize == u.episodes.len());
        }
    }
    Ok(out)
}

#[derive(sqlx::FromRow)]
struct ItemKey {
    id: i64,
    title_id: i64,
    season: Option<i32>,
    status: String,
    file_ids: Vec<i64>,
}

/// Runs detection and brings `language_items` in line: new findings open, replaced ones close
/// (hiding the old copy unless `keep_old`), ones that fixed themselves go away. `manual` marks
/// the findings as raised by an admin (they always go to review). Returns the findings.
pub async fn scan(
    pool: &PgPool,
    cfg: &Config,
    scope: Option<i64>,
    manual: bool,
) -> Result<Vec<Unit>, ApiError> {
    let units = detect(pool, cfg, scope).await?;
    for u in &units {
        sqlx::query(
            "INSERT INTO language_items AS i (title_id, season, episodes, whole, found, file_ids, manual)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT (title_id, (coalesce(season, -1))) DO UPDATE SET
                 status = CASE WHEN i.status = 'closed' OR (i.status = 'ignored' AND EXCLUDED.manual) THEN 'open'
                               WHEN i.status = 'review' AND (i.episodes IS DISTINCT FROM EXCLUDED.episodes) THEN 'open' ELSE i.status END,
                 proposal = CASE WHEN i.status = 'review' AND (i.episodes IS DISTINCT FROM EXCLUDED.episodes) THEN '[]'::jsonb ELSE i.proposal END,
                 attempts = CASE WHEN i.status = 'closed' THEN 0 ELSE i.attempts END,
                 episodes = EXCLUDED.episodes, whole = EXCLUDED.whole, found = EXCLUDED.found,
                 file_ids = ARRAY(SELECT DISTINCT x FROM unnest(i.file_ids || EXCLUDED.file_ids) x),
                 manual = i.manual OR EXCLUDED.manual, updated_at = now()",
        )
        .bind(u.root)
        .bind(u.season)
        .bind(&u.episodes)
        .bind(u.whole)
        .bind(&u.found)
        .bind(&u.files)
        .bind(manual)
        .execute(pool)
        .await?;
    }
    let flagged_leaves: HashSet<i64> = units
        .iter()
        .flat_map(|u| u.leaves.iter().copied())
        .collect();
    let present: HashSet<(i64, i32)> = units
        .iter()
        .map(|u| (u.root, u.season.unwrap_or(-1)))
        .collect();
    let items: Vec<ItemKey> = sqlx::query_as("SELECT id, title_id, season, status, file_ids FROM language_items WHERE ($1::bigint IS NULL OR title_id = $1)").bind(scope).fetch_all(pool).await?;
    for it in items {
        let still = present.contains(&(it.title_id, it.season.unwrap_or(-1)));
        if it.status == "sent" {
            let kept = retire(pool, &it, &flagged_leaves, cfg.keep_old).await?;
            if still {
                sqlx::query("UPDATE language_items SET file_ids = $2 WHERE id = $1")
                    .bind(it.id)
                    .bind(kept)
                    .execute(pool)
                    .await?;
            } else {
                sqlx::query("UPDATE language_items SET status = 'closed', detail = 'Replaced', file_ids = $2, next_try_at = NULL, updated_at = now() WHERE id = $1").bind(it.id).bind(kept).execute(pool).await?;
            }
        } else if !still && it.status != "closed" {
            sqlx::query("DELETE FROM language_items WHERE id = $1")
                .bind(it.id)
                .execute(pool)
                .await?;
        }
    }
    sqlx::query("DELETE FROM language_items WHERE status = 'closed' AND updated_at < now() - interval '14 days'").execute(pool).await?;
    Ok(units)
}

/// Hides the old copies of episodes (or the movie) that now have a right-language copy. Returns
/// the file ids still covered by the item.
async fn retire(
    pool: &PgPool,
    it: &ItemKey,
    flagged_leaves: &HashSet<i64>,
    keep_old: bool,
) -> Result<Vec<i64>, ApiError> {
    let old: Vec<(i64, i64)> =
        sqlx::query_as("SELECT id, title_id FROM files WHERE id = ANY($1) AND state = 'available'")
            .bind(&it.file_ids)
            .fetch_all(pool)
            .await?;
    let mut gone: Vec<i64> = it
        .file_ids
        .iter()
        .filter(|f| !old.iter().any(|(id, _)| id == *f))
        .copied()
        .collect();
    for (file, leaf) in old {
        if flagged_leaves.contains(&leaf) {
            continue;
        }
        let replaced: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM files g WHERE g.title_id = $1 AND g.state = 'available' AND g.id <> ALL($2))").bind(leaf).bind(&it.file_ids).fetch_one(pool).await?;
        if replaced && !keep_old {
            sqlx::query("UPDATE files SET state = 'dead', suppressed = true WHERE id = $1")
                .bind(file)
                .execute(pool)
                .await?;
            gone.push(file);
        }
    }
    Ok(it
        .file_ids
        .iter()
        .filter(|f| !gone.contains(f))
        .copied()
        .collect())
}

// ---- finding and sending replacements --------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Proposed {
    /// "Movie", "S02" (a pack) or "S02E03".
    label: String,
    #[serde(flatten)]
    release: Release,
}

#[derive(sqlx::FromRow)]
struct Item {
    id: i64,
    title_id: i64,
    season: Option<i32>,
    episodes: Vec<i32>,
    whole: bool,
    status: String,
    manual: bool,
    proposal: Value,
    tried: Value,
    attempts: i32,
}

#[derive(sqlx::FromRow)]
struct TitleInfo {
    name: String,
    year: Option<i32>,
    orig_title: Option<String>,
    orig_lang: Option<String>,
    imdb_id: Option<String>,
}

/// Searches the indexer for what an item needs: a movie, a season pack (whole seasons), else
/// single episodes.
async fn find(pool: &PgPool, cfg: &Config, it: &Item) -> Result<Vec<Proposed>, String> {
    let (ix, _, quality) = crate::requests::native_backend(pool)
        .await
        .map_err(|e| e.message)?
        .ok_or("native requests (indexer and download client) are not set up")?;
    let t: TitleInfo = sqlx::query_as("SELECT name, year, metadata->>'originalTitle' AS orig_title, metadata->>'originalLanguage' AS orig_lang, imdb_id FROM titles WHERE id = $1")
        .bind(it.title_id)
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?
        .ok_or("the title is gone")?;
    let alt: Vec<String> = t
        .orig_title
        .iter()
        .filter(|o| **o != t.name && o.is_ascii())
        .cloned()
        .collect();
    let pref = LangPref {
        preferred: cfg.preferred.clone(),
        original: t.orig_lang.as_deref().and_then(norm),
    };
    let tried: Vec<String> = serde_json::from_value(it.tried.clone()).unwrap_or_default();
    let mut out: Vec<Proposed> = Vec::new();
    fn add(out: &mut Vec<Proposed>, label: String, r: &Release) {
        if !out.iter().any(|p| p.release.title == r.title) {
            out.push(Proposed {
                label,
                release: r.clone(),
            });
        }
    }
    let Some(season) = it.season else {
        let want = Want::Movie {
            title: t.name,
            alt,
            year: t.year,
        };
        let rs = crate::fulfil::search_for(&ix, &want, t.imdb_id.as_deref()).await?;
        let (best, why) = pick_with(&rs, &want, &quality, &tried, Some(&pref));
        add(
            &mut out,
            "Movie".into(),
            best.ok_or_else(|| why.unwrap_or_default())?,
        );
        return Ok(out);
    };
    let mut why_not = String::new();
    // A season pack nobody much seeds: only when its episodes can't all be found (as for requests)
    let mut weak: Option<Release> = None;
    if it.whole {
        let want = Want::Season {
            title: t.name.clone(),
            alt: alt.clone(),
            season,
        };
        let rs = crate::fulfil::search_for(&ix, &want, t.imdb_id.as_deref()).await?;
        if let Some(r) = pick_healthy(&rs, &want, &quality, &tried, Some(&pref)) {
            add(&mut out, format!("S{season:02}"), r);
        }
        let (best, why) = pick_with(&rs, &want, &quality, &tried, Some(&pref));
        match best {
            Some(r) => weak = Some(r.clone()),
            None => why_not = why.unwrap_or_default(),
        }
        if !out.is_empty() {
            return Ok(out);
        }
    }
    for (searched, ep) in it.episodes.iter().enumerate() {
        if searched >= MAX_SEARCHES {
            break;
        }
        let want = Want::Episode {
            title: t.name.clone(),
            alt: alt.clone(),
            season,
            episode: *ep,
        };
        let rs = crate::fulfil::search_for(&ix, &want, t.imdb_id.as_deref()).await?;
        let (best, why) = pick_with(&rs, &want, &quality, &tried, Some(&pref));
        match best {
            Some(r) => add(&mut out, format!("S{season:02}E{ep:02}"), r),
            None if why_not.is_empty() => {
                why_not = format!("S{season:02}E{ep:02}: {}", why.unwrap_or_default())
            }
            None => {}
        }
    }
    if let Some(r) = weak.filter(|_| out.len() < it.episodes.len() || out.is_empty()) {
        out.clear();
        add(&mut out, format!("S{season:02}"), &r);
    }
    if out.is_empty() {
        return Err(if why_not.is_empty() {
            "no fitting release".into()
        } else {
            why_not
        });
    }
    Ok(out)
}

/// Sends the proposed releases to the download client; the names sent.
async fn send_all(pool: &PgPool, proposal: &[Proposed]) -> Result<Vec<String>, String> {
    let (_, client, _) = crate::requests::native_backend(pool)
        .await
        .map_err(|e| e.message)?
        .ok_or("native requests (indexer and download client) are not set up")?;
    let mut sent = Vec::new();
    for p in proposal {
        crate::fulfil::send(&client, &p.release).await?;
        sent.push(p.release.title.clone());
    }
    Ok(sent)
}

async fn mark_sent(pool: &PgPool, it: &Item, sent: &[String]) -> Result<(), ApiError> {
    let mut tried: Vec<String> = serde_json::from_value(it.tried.clone()).unwrap_or_default();
    tried.extend(sent.iter().cloned());
    sqlx::query("UPDATE language_items SET status = 'sent', detail = $2, tried = $3, proposal = '[]', next_try_at = now() + make_interval(hours => $4), updated_at = now() WHERE id = $1")
        .bind(it.id)
        .bind(format!("Sent {}", sent.join(", ")).chars().take(500).collect::<String>())
        .bind(json!(tried))
        .bind(ARRIVAL_HOURS)
        .execute(pool)
        .await?;
    Ok(())
}

async fn fail(pool: &PgPool, it: &Item, why: &str) -> Result<(), ApiError> {
    let attempts = it.attempts + 1;
    let wait_h = 2i32.pow((attempts - 1).clamp(0, 5) as u32).min(24);
    let next: Option<i32> = (attempts < MAX_ATTEMPTS).then_some(wait_h);
    sqlx::query("UPDATE language_items SET status = 'open', detail = $2, attempts = $3, next_try_at = CASE WHEN $4::int IS NULL THEN NULL ELSE now() + make_interval(hours => $4::int) END, updated_at = now() WHERE id = $1")
        .bind(it.id)
        .bind(why.chars().take(500).collect::<String>())
        .bind(attempts)
        .bind(next)
        .execute(pool)
        .await?;
    Ok(())
}

/// Searches for one open item, then proposes (ask) or sends (automatic).
async fn work(pool: &PgPool, cfg: &Config, it: &Item) -> Result<(), ApiError> {
    match find(pool, cfg, it).await {
        Ok(found) => {
            if cfg.replace == "automatic" && !it.manual {
                match send_all(pool, &found).await {
                    Ok(sent) => mark_sent(pool, it, &sent).await,
                    Err(e) => fail(pool, it, &e).await,
                }
            } else {
                sqlx::query("UPDATE language_items SET status = 'review', proposal = $2, detail = NULL, next_try_at = NULL, updated_at = now() WHERE id = $1").bind(it.id).bind(json!(found)).execute(pool).await?;
                Ok(())
            }
        }
        Err(e) => fail(pool, it, &e).await,
    }
}

const ITEM_COLS: &str =
    "id, title_id, season, episodes, whole, status, manual, proposal, tried, attempts";

/// One pass of the worker: closes what arrived, re-searches what never did, and works open items.
pub async fn tick(pool: &PgPool) -> Result<(), ApiError> {
    let cfg = config(pool).await?;
    let roots: Vec<i64> = sqlx::query_scalar(
        "SELECT DISTINCT title_id FROM language_items WHERE status = 'sent' LIMIT 20",
    )
    .fetch_all(pool)
    .await?;
    for r in roots {
        scan(pool, &cfg, Some(r), false).await?;
    }
    sqlx::query("UPDATE language_items SET status = 'open', detail = coalesce(detail, 'The release') || ' never arrived', next_try_at = NULL, attempts = attempts + 1 WHERE status = 'sent' AND next_try_at <= now()").execute(pool).await?;
    let items: Vec<Item> = sqlx::query_as(&format!(
        "SELECT {ITEM_COLS} FROM language_items WHERE status = 'open' AND (next_try_at IS NULL OR next_try_at <= now()) AND ($1 OR manual) AND attempts < $2 ORDER BY updated_at LIMIT 3"
    ))
    .bind(cfg.replace != "off")
    .bind(MAX_ATTEMPTS)
    .fetch_all(pool)
    .await?;
    for it in items {
        work(pool, &cfg, &it).await?;
    }
    Ok(())
}

/// Detection daily and whenever the probe backlog empties, and `tick` every minute.
pub fn spawn_worker(pool: PgPool) {
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(45)).await;
        let mut last_scan: Option<std::time::Instant> = None;
        let mut backlog: i64 = 0;
        loop {
            let run = async {
                let cfg = config(&pool).await?;
                if cfg.replace != "off" {
                    let now: i64 = sqlx::query_scalar("SELECT count(*) FROM (SELECT 1 FROM files WHERE state = 'available' AND probed_at IS NULL LIMIT 500) x").fetch_one(&pool).await?;
                    if last_scan
                        .is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(86_400))
                        || (backlog > 0 && now == 0)
                    {
                        scan(&pool, &cfg, None, false).await?;
                        last_scan = Some(std::time::Instant::now());
                    }
                    backlog = now;
                }
                tick(&pool).await
            };
            if let Err::<(), ApiError>(e) = run.await {
                tracing::warn!("languages worker: {}", e.message);
            }
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        }
    });
}

// ---- the admin API ------------------------------------------------------------------------

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/languages/config", get(get_config).put(put_config))
        .route("/languages", get(list))
        .route("/languages/scan", post(rescan))
        .route("/languages/title/:id", get(title_status))
        .route("/languages/title/:id/find", post(title_find))
        .route("/languages/:id/:action", post(act))
}

async fn get_config(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    Ok(Json(config_json(&config(st.catalog.pool()).await?)))
}

async fn put_config(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let c = merged(&config(st.catalog.pool()).await?, &b)?;
    sqlx::query("INSERT INTO settings (key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value").bind(KEY).bind(serde_json::to_value(&c).unwrap_or_default()).execute(st.catalog.pool()).await?;
    Ok(Json(config_json(&c)))
}

/// "Season 2: 10 episodes German only", "German audio only".
pub fn summary(season: Option<i32>, episodes: usize, found: &[String]) -> String {
    let langs = found
        .iter()
        .map(|c| lang_name(c))
        .collect::<Vec<_>>()
        .join(" and ");
    match season {
        None => format!("{langs} audio only"),
        Some(s) => format!(
            "Season {s}: {episodes} episode{} {langs} only",
            if episodes == 1 { "" } else { "s" }
        ),
    }
}

#[derive(sqlx::FromRow)]
struct ListRow {
    id: i64,
    title_id: i64,
    title: String,
    year: Option<i32>,
    kind: String,
    season: Option<i32>,
    episodes: Vec<i32>,
    whole: bool,
    found: Vec<String>,
    status: String,
    manual: bool,
    proposal: Value,
    detail: Option<String>,
    updated_at: chrono::DateTime<chrono::Utc>,
}

fn item_json(r: &ListRow) -> Value {
    json!({
        "id": r.id.to_string(), "titleId": r.title_id.to_string(), "title": r.title, "year": r.year, "kind": r.kind,
        "season": r.season, "episodes": r.episodes, "whole": r.whole,
        "found": r.found.iter().map(|c| json!({"code": c, "name": lang_name(c)})).collect::<Vec<_>>(),
        "summary": summary(r.season, r.episodes.len(), &r.found),
        "status": r.status, "manual": r.manual, "detail": r.detail, "proposal": r.proposal, "updatedAt": r.updated_at,
    })
}

const LIST_SQL: &str = "SELECT i.id, i.title_id, t.name AS title, t.year, t.kind, i.season, i.episodes, i.whole, i.found, i.status, i.manual, i.proposal, i.detail, i.updated_at
    FROM language_items i JOIN titles t ON t.id = i.title_id";

async fn list(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let rows: Vec<ListRow> = sqlx::query_as(&format!(
        "{LIST_SQL} ORDER BY array_position(ARRAY['review','open','sent','ignored','closed'], i.status), t.sort_name, i.season NULLS FIRST LIMIT 500"
    ))
    .fetch_all(st.catalog.pool())
    .await?;
    let count = |s: &str| rows.iter().filter(|r| r.status == s).count();
    Ok(Json(json!({
        "items": rows.iter().map(item_json).collect::<Vec<_>>(),
        "counts": {"review": count("review"), "open": count("open"), "sent": count("sent"), "ignored": count("ignored"), "closed": count("closed")},
    })))
}

async fn rescan(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let cfg = config(st.catalog.pool()).await?;
    let units = scan(st.catalog.pool(), &cfg, None, false).await?;
    Ok(Json(json!({ "found": units.len() })))
}

async fn act(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path((id, action)): Path<(i64, String)>,
) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let cfg = config(pool).await?;
    let it: Item = sqlx::query_as(&format!(
        "SELECT {ITEM_COLS} FROM language_items WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| ApiError::not_found("no such item"))?;
    match action.as_str() {
        "ignore" => {
            sqlx::query("UPDATE language_items SET status = 'ignored', proposal = '[]', next_try_at = NULL, updated_at = now() WHERE id = $1").bind(id).execute(pool).await?;
        }
        "retry" => {
            sqlx::query("UPDATE language_items SET status = 'open', attempts = 0, next_try_at = NULL, manual = true, updated_at = now() WHERE id = $1 AND status <> 'closed'").bind(id).execute(pool).await?;
        }
        "replace" => {
            let proposal: Vec<Proposed> =
                serde_json::from_value(it.proposal.clone()).unwrap_or_default();
            if it.status != "review" || proposal.is_empty() {
                return Err(ApiError::conflict("there is no proposed release to send"));
            }
            let sent = send_all(pool, &proposal)
                .await
                .map_err(|e| ApiError::outside(&e))?;
            mark_sent(pool, &it, &sent).await?;
        }
        "another" => {
            let mut tried: Vec<String> =
                serde_json::from_value(it.tried.clone()).unwrap_or_default();
            let proposal: Vec<Proposed> =
                serde_json::from_value(it.proposal.clone()).unwrap_or_default();
            tried.extend(proposal.into_iter().map(|p| p.release.title));
            sqlx::query("UPDATE language_items SET status = 'open', proposal = '[]', tried = $2, attempts = 0, next_try_at = NULL, manual = true, updated_at = now() WHERE id = $1 AND status <> 'closed'").bind(id).bind(json!(tried)).execute(pool).await?;
            let again: Item = sqlx::query_as(&format!(
                "SELECT {ITEM_COLS} FROM language_items WHERE id = $1"
            ))
            .bind(id)
            .fetch_one(pool)
            .await?;
            if again.status == "open" {
                work(pool, &cfg, &again).await?;
            }
        }
        _ => return Err(ApiError::not_found("unknown action")),
    }
    let r: ListRow = sqlx::query_as(&format!("{LIST_SQL} WHERE i.id = $1"))
        .bind(id)
        .fetch_one(pool)
        .await?;
    Ok(Json(item_json(&r)))
}

/// The movie or show a title page belongs to.
async fn root_of(pool: &PgPool, id: i64) -> Result<i64, ApiError> {
    let r: Option<Option<i64>> = sqlx::query_scalar(
        "SELECT CASE t.kind WHEN 'movie' THEN t.id WHEN 'show' THEN t.id WHEN 'season' THEN t.parent_id
                            WHEN 'episode' THEN (SELECT p.parent_id FROM titles p WHERE p.id = t.parent_id) END FROM titles t WHERE t.id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    r.flatten()
        .ok_or_else(|| ApiError::not_found("no such title"))
}

async fn title_status(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let cfg = config(pool).await?;
    let root = root_of(pool, id).await?;
    let units = detect(pool, &cfg, Some(root)).await?;
    let rows: Vec<ListRow> = sqlx::query_as(&format!(
        "{LIST_SQL} WHERE i.title_id = $1 AND i.status <> 'closed' ORDER BY i.season NULLS FIRST"
    ))
    .bind(root)
    .fetch_all(pool)
    .await?;
    let mut found: Vec<String> = Vec::new();
    for u in &units {
        for f in &u.found {
            if !found.contains(f) {
                found.push(f.clone());
            }
        }
    }
    Ok(Json(json!({
        "flagged": !units.is_empty(),
        "found": found.iter().map(|c| lang_name(c)).collect::<Vec<_>>(),
        "preferred": cfg.preferred.iter().map(|c| lang_name(c)).collect::<Vec<_>>(),
        "lines": units.iter().map(|u| summary(u.season, u.episodes.len(), &u.found)).collect::<Vec<_>>(),
        "items": rows.iter().map(item_json).collect::<Vec<_>>(),
    })))
}

async fn title_find(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let cfg = config(pool).await?;
    let root = root_of(pool, id).await?;
    let units = scan(pool, &cfg, Some(root), true).await?;
    // Search right away so the review item arrives with its proposal.
    let items: Vec<Item> = sqlx::query_as(&format!("SELECT {ITEM_COLS} FROM language_items WHERE title_id = $1 AND status = 'open' ORDER BY season NULLS FIRST")).bind(root).fetch_all(pool).await?;
    for it in items {
        work(pool, &cfg, &it).await?;
    }
    Ok(Json(json!({ "created": units.len() })))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }
    fn en() -> Vec<String> {
        s(&["en"])
    }

    #[test]
    fn language_names_normalise() {
        assert_eq!(norm("eng").as_deref(), Some("en"));
        assert_eq!(norm("GER").as_deref(), Some("de"));
        assert_eq!(norm("deu").as_deref(), Some("de"));
        assert_eq!(norm("pt-BR").as_deref(), Some("pt"));
        assert_eq!(norm("fre").as_deref(), Some("fr"));
        assert_eq!(norm("und"), None);
        assert_eq!(norm(""), None);
        assert_eq!(norm("tgl").as_deref(), Some("tgl"));
    }

    #[test]
    fn dubs_are_wrong_original_audio_is_not() {
        // A German-only copy of an English title is a dub.
        assert_eq!(
            classify(&s(&["ger"]), &[], false, Some("en"), &en()),
            Verdict::Wrong(s(&["de"]))
        );
        assert_eq!(
            classify(&s(&["fre", "ger"]), &[], false, Some("en"), &en()),
            Verdict::Wrong(s(&["fr", "de"]))
        );
        // Any English track is fine.
        assert_eq!(
            classify(&s(&["ger", "eng"]), &[], false, Some("en"), &en()),
            Verdict::Fine
        );
        // A Korean drama in Korean is the original; a German dub of it is not.
        assert_eq!(
            classify(&s(&["kor"]), &[], false, Some("ko"), &en()),
            Verdict::Fine
        );
        assert_eq!(
            classify(&s(&["ger"]), &[], false, Some("ko"), &en()),
            Verdict::Wrong(s(&["de"]))
        );
        assert_eq!(
            classify(&s(&["ger", "kor"]), &[], false, Some("ko"), &en()),
            Verdict::Fine,
            "the original is among the tracks"
        );
        // A German original with German audio is not a dub either.
        assert_eq!(
            classify(&s(&["ger"]), &[], false, Some("de"), &en()),
            Verdict::Fine
        );
        // Unknown track language: an English original passes, whatever the release says nothing about.
        assert_eq!(
            classify(&s(&["und"]), &[], false, Some("en"), &en()),
            Verdict::Fine
        );
        assert_eq!(
            classify(&[], &[], false, Some("en"), &en()),
            Verdict::Fine,
            "never probed, nothing known"
        );
        // ... but the release name speaks up when the track doesn't.
        assert_eq!(
            classify(&s(&["und"]), &s(&["de"]), false, Some("en"), &en()),
            Verdict::Wrong(s(&["de"]))
        );
        assert_eq!(
            classify(&[], &s(&["fr"]), false, Some("en"), &en()),
            Verdict::Wrong(s(&["fr"]))
        );
        assert_eq!(
            classify(&s(&["und"]), &s(&["en"]), false, Some("fr"), &en()),
            Verdict::Fine
        );
        // MULTi and dual audio are acceptable.
        assert_eq!(
            classify(&s(&["und"]), &s(&["multi", "fr"]), false, Some("en"), &en()),
            Verdict::Fine
        );
        assert_eq!(
            classify(&[], &s(&["de"]), true, Some("en"), &en()),
            Verdict::Fine
        );
        // Unknown track of a foreign original: it is taken to be the original audio.
        assert_eq!(
            classify(&s(&["und"]), &[], false, Some("ko"), &en()),
            Verdict::Fine
        );
        // Without a known original language nothing can be called a dub.
        assert_eq!(
            classify(&s(&["ger"]), &[], false, None, &en()),
            Verdict::Fine
        );
        // Other preferred languages.
        assert_eq!(
            classify(&s(&["ger"]), &[], false, Some("en"), &s(&["en", "de"])),
            Verdict::Fine
        );
    }

    #[test]
    fn summaries_read_well() {
        assert_eq!(
            summary(Some(2), 10, &s(&["de"])),
            "Season 2: 10 episodes German only"
        );
        assert_eq!(
            summary(Some(1), 1, &s(&["fr", "de"])),
            "Season 1: 1 episode French and German only"
        );
        assert_eq!(summary(None, 0, &s(&["de"])), "German audio only");
    }

    #[test]
    fn config_merges_and_validates() {
        let c = Config::default();
        assert_eq!(
            (c.replace.as_str(), c.keep_old, c.preferred.clone()),
            ("ask", false, s(&["en"]))
        );
        let m = merged(
            &c,
            &json!({"preferred": ["eng", "German", "de"], "replace": "automatic", "keepOld": true}),
        )
        .unwrap();
        assert_eq!(
            (m.preferred, m.replace.as_str(), m.keep_old),
            (s(&["en", "de"]), "automatic", true)
        );
        assert!(merged(&c, &json!({"preferred": []})).is_err());
        assert!(merged(&c, &json!({"preferred": ["klingon"]})).is_err());
        assert!(merged(&c, &json!({"replace": "sometimes"})).is_err());
    }
}
