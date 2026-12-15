//! Hiding titles that aren't in the owner's languages. A movie or episode is hidden when none of
//! its available copies has audio in a wanted language (a MULTi file with an English track is
//! fine; audio that can't be told is never hidden, only listed for review). Nothing is read from
//! the files: the verdict comes from the cheapest signals in an order of trust (probed tracks,
//! release tags, folder hints, TMDB's original language and origin country, then the other
//! episodes of the season and show; see `file_audio` and `infer`), and records which one decided
//! (`titles.lang_source`) or why none did (`lang_reason`). The verdict is
//! materialised on `titles.lang_hidden` (seasons and shows: everything playable below is hidden)
//! and `files.lang_foreign` (migration 1200), kept current by a background pass over the leaves
//! the `files` triggers marked dirty, so browsing only ever reads a flag.
//!
//! Hidden items are missing as far as requests are concerned (`missing.rs`): they can be
//! requested in English, and when an English copy arrives the next pass unhides them. The
//! foreign copy then stays as another version, or is hidden with it when the admin chose so.
//! English titles whose only copy is a dub can have their English version requested on their own
//! (`auto_request`), and the admin page requests English versions in bulk by language.

use std::collections::{BTreeMap, HashMap};

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::admin::AdminAuthed;
use crate::langsig::display_name;
use crate::languages::{known_code, norm};
use crate::{ApiError, ApiState, Authed};
use tachyon_catalog::TitleId;

const KEY: &str = "languageHiding";
/// Leaves judged per round trip.
const BATCH: i64 = 1000;
/// Rounds per pass; the worker comes back for the rest.
const MAX_ROUNDS: usize = 500;
/// Shows whose episodes are inferred per query.
const SHOW_BATCH: usize = 100;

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
    /// Ask for the English version of English titles whose copy is in another language.
    pub auto_request_english: bool,
    /// Most such requests per hour.
    pub auto_requests_per_hour: u32,
}

impl Default for HideConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            anime: "any".into(),
            anime_languages: vec!["ja".into(), "en".into()],
            libraries: BTreeMap::new(),
            when_replaced: "keep".into(),
            auto_request_english: false,
            auto_requests_per_hour: 20,
        }
    }
}

impl HideConfig {
    /// Whether the rules that decide verdicts differ (the automatic-request settings don't).
    pub fn rules_differ(&self, o: &HideConfig) -> bool {
        (
            self.enabled,
            &self.anime,
            &self.anime_languages,
            &self.libraries,
            &self.when_replaced,
        ) != (
            o.enabled,
            &o.anime,
            &o.anime_languages,
            &o.libraries,
            &o.when_replaced,
        )
    }
}

pub async fn config(pool: &PgPool) -> Result<HideConfig, ApiError> {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
        .bind(KEY)
        .fetch_optional(pool)
        .await?;
    let mut c: HideConfig = v
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    if c.anime_languages.is_empty() {
        c.anime_languages = vec!["ja".into(), "en".into()];
    }
    Ok(c)
}

fn codes(v: &Value, what: &str) -> Result<Vec<String>, ApiError> {
    let list: Vec<String> = serde_json::from_value(v.clone())
        .map_err(|_| ApiError::bad_request(&format!("{what} must be a list of languages")))?;
    let mut out: Vec<String> = Vec::new();
    for l in list {
        let c = known_code(&l)
            .ok_or_else(|| ApiError::bad_request(&format!("unknown language {l:?}")))?;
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
    if let Some(a) = b.get("autoRequestEnglish").and_then(Value::as_bool) {
        c.auto_request_english = a;
    }
    if let Some(n) = b.get("autoRequestsPerHour") {
        let n = n
            .as_u64()
            .filter(|n| (1..=1000).contains(n))
            .ok_or_else(|| {
                ApiError::bad_request("autoRequestsPerHour must be between 1 and 1000")
            })?;
        c.auto_requests_per_hour = n as u32;
    }
    if let Some(Value::Object(m)) = b.get("libraries") {
        let mut out = BTreeMap::new();
        for (id, r) in m {
            id.parse::<i64>()
                .map_err(|_| ApiError::bad_request("library ids are numbers"))?;
            let mode = r.get("mode").and_then(Value::as_str).unwrap_or("default");
            if !matches!(mode, "default" | "exempt" | "custom") {
                return Err(ApiError::bad_request(
                    "a library's mode is default, exempt or custom",
                ));
            }
            let languages = match r.get("languages") {
                Some(l) => codes(l, "languages")?,
                None => Vec::new(),
            };
            if mode == "custom" && languages.is_empty() {
                return Err(ApiError::bad_request(
                    "a library with its own languages needs at least one",
                ));
            }
            if mode != "default" {
                out.insert(
                    id.clone(),
                    LibraryRule {
                        mode: mode.into(),
                        languages: if mode == "custom" {
                            languages
                        } else {
                            Vec::new()
                        },
                    },
                );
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
    Some(crate::releases::LangPref {
        preferred: l.preferred,
        original: None,
    })
}

// ---- the decision -------------------------------------------------------------------------

pub use crate::langsig::{Signal, Why};

/// What one copy says about its audio.
#[derive(Debug, Clone, Default)]
pub struct FileLang {
    /// Probed audio track languages as stored (possibly "und", "").
    pub tracks: Vec<String>,
    /// Languages in the release name (`"multi"` for MULTi).
    pub release_langs: Vec<String>,
    pub dual: bool,
    pub dubbed: bool,
    /// VOSTFR / SUBBED / "English subtitles": the audio is the original.
    pub subbed: bool,
    /// Languages implied by folders (`kdrama/`).
    pub folder_langs: Vec<String>,
    pub anime_folder: bool,
    /// Someone marked this copy as the wrong language: it is foreign, whatever else says.
    pub marked: bool,
}

/// What TMDB says about the title (a movie, or a show for its episodes).
#[derive(Debug, Clone, Default)]
pub struct TitleLang {
    pub original: Option<String>,
    pub spoken: Vec<String>,
    pub countries: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Audio {
    /// A signal says the audio has a wanted language.
    Wanted(Signal),
    /// Known audio, none of it wanted: these languages (ISO 639-1).
    Foreign(Vec<String>, Signal),
    /// Can't tell.
    Unknown(Why),
}

fn wanted_in(codes: &[String], wanted: &[String]) -> bool {
    codes.iter().any(|c| wanted.contains(c))
}

/// Judges one copy from the cheap signals, in this order of trust:
///
/// 1. probed audio tracks (`audio`): a wanted language is fine, labelled tracks with none are
///    foreign;
/// 2. tags in the release name (`release`): a wanted language, MULTi / dual audio (usually with
///    the original and English), a named language (iTA, GER, VFF ...), SUBBED / VOSTFR (the
///    audio is the original language);
/// 3. folder hints (`folder`): `kdrama/`, `cdrama/` ...;
/// 4. TMDB's original language (`tmdb`): an untagged file is the original audio, so an English
///    original is English and a Korean one is Korean (unless the title also speaks a wanted
///    language: then it can't be told);
/// 5. TMDB's origin country (`country`), when there is no original language.
///
/// Whatever is left is `Unknown`, with the reason.
pub fn file_audio(f: &FileLang, t: &TitleLang, wanted: &[String]) -> Audio {
    let orig = t.original.as_deref().and_then(crate::langsig::code_of);
    let orig_wanted = orig.as_ref().is_some_and(|o| wanted.contains(o));

    // 0. A person said so.
    if f.marked {
        return Audio::Foreign(Vec::new(), Signal::Manual);
    }

    // 1. Probed tracks.
    let mut known: Vec<String> = Vec::new();
    for t in &f.tracks {
        if let Some(c) = crate::langsig::code_of(t) {
            if !known.contains(&c) {
                known.push(c);
            }
        }
    }
    if wanted_in(&known, wanted) {
        return Audio::Wanted(Signal::Audio);
    }
    if !known.is_empty()
        && f.tracks
            .iter()
            .all(|t| crate::langsig::code_of(t).is_some())
    {
        // Every track is labelled and none is wanted.
        return Audio::Foreign(known, Signal::Audio);
    }

    // 2. The release name.
    let named: Vec<String> = f
        .release_langs
        .iter()
        .filter(|l| *l != "multi")
        .filter_map(|l| crate::langsig::code_of(l))
        .collect();
    if wanted_in(&named, wanted) {
        return Audio::Wanted(Signal::Release);
    }
    let multi = f.dual || f.release_langs.iter().any(|l| l == "multi");
    if multi {
        // MULTi / dual audio carries the original and usually English.
        return if orig_wanted || named.is_empty() {
            Audio::Wanted(Signal::Release)
        } else {
            Audio::Unknown(Why::MultiUnproven)
        };
    }
    if !named.is_empty() {
        let had_known = !known.is_empty();
        let mut all = known;
        for c in named {
            if !all.contains(&c) {
                all.push(c);
            }
        }
        return Audio::Foreign(
            all,
            if had_known {
                Signal::Audio
            } else {
                Signal::Release
            },
        );
    }
    if !known.is_empty() {
        // Some tracks are labelled (none wanted), the others aren't: no better than that.
        return Audio::Foreign(known, Signal::Audio);
    }
    if f.subbed {
        if let Some(o) = &orig {
            return if wanted.contains(o) {
                Audio::Wanted(Signal::Release)
            } else {
                Audio::Foreign(vec![o.clone()], Signal::Release)
            };
        }
    }

    // 3. Folders.
    let folder: Vec<String> = f
        .folder_langs
        .iter()
        .filter_map(|l| crate::langsig::code_of(l))
        .collect();
    if !folder.is_empty() {
        return if wanted_in(&folder, wanted) {
            Audio::Wanted(Signal::Folder)
        } else {
            Audio::Foreign(folder, Signal::Folder)
        };
    }
    if f.dubbed {
        return Audio::Unknown(Why::DubbedUnnamed);
    }

    // 4. TMDB's original language: the untagged file is the original audio.
    if let Some(o) = orig {
        if orig_wanted {
            return Audio::Wanted(Signal::Tmdb);
        }
        if t.spoken
            .iter()
            .filter_map(|l| crate::langsig::code_of(l))
            .any(|c| wanted.contains(&c))
        {
            return Audio::Unknown(Why::MixedLanguages);
        }
        return Audio::Foreign(vec![o], Signal::Tmdb);
    }

    // 5. TMDB's origin country.
    if let Some(l) = crate::langsig::countries_language(&t.countries) {
        return if wanted.contains(&l) {
            Audio::Wanted(Signal::Country)
        } else {
            Audio::Foreign(vec![l], Signal::Country)
        };
    }
    Audio::Unknown(if f.tracks.is_empty() {
        Why::NoSignal
    } else {
        Why::UnlabelledTracks
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Verdict {
    pub hidden: bool,
    pub unknown: bool,
    pub found: Vec<String>,
    /// The signal that decided (the most trusted of the copies that agree); `None` when unknown.
    pub source: Option<Signal>,
    /// Why it can't be told (only when `unknown`).
    pub reason: Option<Why>,
    /// Per copy (in the order given): has no wanted audio.
    pub foreign: Vec<bool>,
}

/// A movie or episode from its copies: fine when any copy is wanted, hidden when every copy is
/// foreign, unknown when none is wanted but one can't be told. No copies: nothing to say.
pub fn decide(files: &[FileLang], t: &TitleLang, wanted: &[String]) -> Verdict {
    let audio: Vec<Audio> = files.iter().map(|f| file_audio(f, t, wanted)).collect();
    let foreign: Vec<bool> = audio
        .iter()
        .map(|a| matches!(a, Audio::Foreign(..)))
        .collect();
    if audio.is_empty() {
        return Verdict {
            foreign,
            ..Verdict::default()
        };
    }
    let best = audio
        .iter()
        .filter_map(|a| {
            if let Audio::Wanted(s) = a {
                Some(*s)
            } else {
                None
            }
        })
        .min();
    if best.is_some() {
        return Verdict {
            source: best,
            foreign,
            ..Verdict::default()
        };
    }
    if let Some(why) = audio.iter().find_map(|a| {
        if let Audio::Unknown(w) = a {
            Some(*w)
        } else {
            None
        }
    }) {
        return Verdict {
            unknown: true,
            reason: Some(why),
            foreign,
            ..Verdict::default()
        };
    }
    let mut found: Vec<String> = Vec::new();
    let mut source: Option<Signal> = None;
    for a in &audio {
        if let Audio::Foreign(l, s) = a {
            source = Some(source.map_or(*s, |x| x.min(*s)));
            for c in l {
                if !found.contains(c) {
                    found.push(c.clone());
                }
            }
        }
    }
    Verdict {
        hidden: true,
        found,
        source,
        foreign,
        ..Verdict::default()
    }
}

/// What the rules need to know about a movie or show.
#[derive(Debug, Clone, Default)]
pub struct Ctx {
    pub exempt: bool,
    pub library: Option<i64>,
    pub library_kind: Option<String>,
    pub original: Option<String>,
    pub genres: Vec<String>,
    /// One of its copies lives in an `anime/` folder.
    pub anime_folder: bool,
}

pub fn is_anime(c: &Ctx) -> bool {
    c.library_kind.as_deref() == Some("anime")
        || c.anime_folder
        // TMDB's "anime" keyword (genres here include the keywords); stored genres can lack Animation
        || c.genres.iter().any(|g| g.eq_ignore_ascii_case("anime"))
        || (c.original.as_deref().and_then(norm).as_deref() == Some("ja") && c.genres.iter().any(|g| g.eq_ignore_ascii_case("animation")))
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
        return if cfg.anime == "only" {
            Some(cfg.anime_languages.clone())
        } else {
            None
        };
    }
    match rule {
        Some(r) if r.mode == "custom" && !r.languages.is_empty() => Some(r.languages.clone()),
        _ => Some(preferred.to_vec()),
    }
}

// ---- inferring from siblings ---------------------------------------------------------------

/// An episode as the inference sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeafState {
    pub id: i64,
    pub season: i64,
    pub hidden: bool,
    pub unknown: bool,
    pub source: Option<Signal>,
    pub found: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inferred {
    pub id: i64,
    pub hidden: bool,
    pub found: Vec<String>,
    /// `Season` or `Show`.
    pub source: Signal,
}

fn majority(evidence: &[&LeafState]) -> Option<(bool, Vec<String>)> {
    let hidden = evidence.iter().filter(|l| l.hidden).count();
    let fine = evidence.len() - hidden;
    if hidden == fine {
        return None;
    }
    if hidden < fine {
        return Some((false, Vec::new()));
    }
    let mut n: BTreeMap<&str, usize> = BTreeMap::new();
    for l in evidence.iter().filter(|l| l.hidden) {
        for c in &l.found {
            *n.entry(c.as_str()).or_default() += 1;
        }
    }
    let top = n
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
        .map(|(c, _)| (*c).to_string());
    Some((true, top.into_iter().collect()))
}

/// An episode that no signal of its own decided takes the verdict of the decided episodes of its
/// season (when they have a clear majority), else of its show. Only evidence from the files
/// themselves counts (probed audio, release tags, folders), never an earlier inference. Episodes
/// already inferred are recomputed, so they follow the evidence. The leaves are one show's.
pub fn infer(leaves: &[LeafState]) -> Vec<Inferred> {
    let evidence: Vec<&LeafState> = leaves
        .iter()
        .filter(|l| !l.unknown && l.source.is_some_and(Signal::is_evidence))
        .collect();
    let mut out = Vec::new();
    for l in leaves
        .iter()
        .filter(|l| l.unknown || matches!(l.source, Some(Signal::Season | Signal::Show)))
    {
        let in_season: Vec<&LeafState> = evidence
            .iter()
            .copied()
            .filter(|e| e.season == l.season)
            .collect();
        let verdict = majority(&in_season)
            .map(|v| (v, Signal::Season))
            .or_else(|| majority(&evidence).map(|v| (v, Signal::Show)));
        if let Some(((hidden, found), source)) = verdict {
            out.push(Inferred {
                id: l.id,
                hidden,
                found,
                source,
            });
        }
    }
    out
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
    spoken: Option<Value>,
    countries: Option<Value>,
}

#[derive(sqlx::FromRow)]
struct FileRow {
    title_id: i64,
    id: i64,
    path: String,
    tracks: Vec<String>,
    marked: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Pass {
    pub judged: usize,
    pub hidden: usize,
    pub unhidden: usize,
    /// Episodes that took the verdict of their season or show.
    pub inferred: usize,
}

/// Runs `sql` (with `$1` the lowest id, exclusive, and `$2` the highest, inclusive) over the title
/// ids in slices, so no statement holds a lock on the whole table.
async fn in_id_slices(pool: &PgPool, sql: &str) -> Result<(), ApiError> {
    const SLICE: i64 = 20_000;
    let max: Option<i64> = sqlx::query_scalar("SELECT max(id) FROM titles")
        .fetch_one(pool)
        .await?;
    let mut lo = 0;
    while lo < max.unwrap_or(0) {
        sqlx::query(sql)
            .bind(lo)
            .bind(lo + SLICE)
            .execute(pool)
            .await?;
        lo += SLICE;
    }
    Ok(())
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
    let mut shows: Vec<i64> = Vec::new();
    for _ in 0..MAX_ROUNDS {
        let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM titles WHERE lang_dirty AND kind IN ('movie', 'episode') ORDER BY id LIMIT $1").bind(BATCH).fetch_all(pool).await?;
        if ids.is_empty() {
            break;
        }
        let p = judge(pool, &cfg, &preferred, &ids).await?;
        pass.judged += p.judged;
        pass.hidden += p.hidden;
        pass.unhidden += p.unhidden;
        let of: Vec<i64> = sqlx::query_scalar("SELECT DISTINCT se.parent_id FROM titles e JOIN titles se ON se.id = e.parent_id WHERE e.id = ANY($1) AND e.kind = 'episode'").bind(&ids).fetch_all(pool).await?;
        shows.extend(of);
    }
    shows.sort_unstable();
    shows.dedup();
    // Episodes with no signal of their own take their season's or show's verdict. An episode
    // whose inference no longer holds is judged on its own again (and then stays unknown).
    for chunk in shows.chunks(SHOW_BATCH) {
        let (n, redo) = infer_shows(pool, chunk).await?;
        pass.inferred += n;
        if redo > 0 {
            let ids: Vec<i64> = sqlx::query_scalar("SELECT id FROM titles WHERE lang_dirty AND kind = 'episode' ORDER BY id LIMIT 100000").fetch_all(pool).await?;
            for c in ids.chunks(BATCH as usize) {
                judge(pool, &cfg, &preferred, c).await?;
            }
        }
    }
    Ok(pass)
}

/// Hiding is off: nothing is hidden, and everything is judged again when it is turned on.
async fn clear(pool: &PgPool) -> Result<(), ApiError> {
    in_id_slices(
        pool,
        "UPDATE titles SET lang_hidden = false, lang_unknown = false, lang_found = '{}', lang_source = NULL, lang_reason = NULL
         WHERE id > $1 AND id <= $2 AND (lang_hidden OR lang_unknown OR cardinality(lang_found) > 0 OR lang_source IS NOT NULL)",
    )
    .await?;
    sqlx::query("UPDATE files SET lang_foreign = false WHERE lang_foreign")
        .execute(pool)
        .await?;
    in_id_slices(pool, "UPDATE titles SET lang_dirty = true WHERE id > $1 AND id <= $2 AND kind IN ('movie', 'episode') AND NOT lang_dirty").await?;
    Ok(())
}

/// Judges `ids`. Their dirty marks are cleared first, so a change made while this runs marks
/// them again; if judging fails they are marked again too.
async fn judge(
    pool: &PgPool,
    cfg: &HideConfig,
    preferred: &[String],
    ids: &[i64],
) -> Result<Pass, ApiError> {
    sqlx::query("UPDATE titles SET lang_dirty = false WHERE id = ANY($1) AND lang_dirty")
        .bind(ids)
        .execute(pool)
        .await?;
    match judge_clean(pool, cfg, preferred, ids).await {
        Ok(p) => Ok(p),
        Err(e) => {
            let _ = sqlx::query("UPDATE titles SET lang_dirty = true WHERE id = ANY($1)")
                .bind(ids)
                .execute(pool)
                .await;
            Err(e)
        }
    }
}

fn str_list(v: Option<&Value>) -> Vec<String> {
    v.and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

async fn judge_clean(
    pool: &PgPool,
    cfg: &HideConfig,
    preferred: &[String],
    ids: &[i64],
) -> Result<Pass, ApiError> {
    let leaves: Vec<LeafRow> = sqlx::query_as(
        "SELECT t.id, t.lang_hidden AS was_hidden, root.lang_exempt AS root_exempt, root.library_id, lib.kind AS library_kind,
                root.metadata->>'originalLanguage' AS original, COALESCE(root.metadata->'genres', '[]'::jsonb) || COALESCE(root.metadata->'keywords', '[]'::jsonb) AS genres,
                root.metadata->'spokenLanguages' AS spoken, root.metadata->'originCountry' AS countries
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
        "SELECT f.title_id, f.id, f.path,
                COALESCE((SELECT array_agg(lower(coalesce(s.language, '')) ORDER BY s.idx) FROM streams s WHERE s.file_id = f.id AND s.kind = 'audio'), '{}') AS tracks,
                EXISTS (SELECT 1 FROM lang_wrong_files w WHERE w.file_id = f.id) AS marked
         FROM files f WHERE f.title_id = ANY($1) AND f.state = 'available' AND NOT f.suppressed",
    )
    .bind(ids)
    .fetch_all(pool)
    .await?;
    let mut by_leaf: HashMap<i64, Vec<(i64, FileLang)>> = HashMap::new();
    for f in files {
        let n = crate::langsig::name_signals(&f.path);
        let mut release_langs = n.langs;
        if n.multi {
            release_langs.push("multi".into());
        }
        by_leaf.entry(f.title_id).or_default().push((
            f.id,
            FileLang {
                tracks: f.tracks,
                release_langs,
                dual: n.multi,
                dubbed: n.dubbed,
                subbed: n.subbed,
                folder_langs: n.folder_langs,
                anime_folder: n.anime_folder,
                marked: f.marked,
            },
        ));
    }
    let mut pass = Pass {
        judged: leaves.len(),
        ..Pass::default()
    };
    let (
        mut set_id,
        mut set_hidden,
        mut set_unknown,
        mut set_found,
        mut set_source,
        mut set_reason,
    ) = (
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    let (mut foreign_on, mut foreign_off): (Vec<i64>, Vec<i64>) = (Vec::new(), Vec::new());
    let mut retire: Vec<i64> = Vec::new();
    for l in &leaves {
        let copies = by_leaf.get(&l.id).map(Vec::as_slice).unwrap_or_default();
        let ctx = Ctx {
            exempt: l.root_exempt,
            library: l.library_id,
            library_kind: l.library_kind.clone(),
            original: l.original.clone(),
            genres: str_list(l.genres.as_ref()),
            anime_folder: copies.iter().any(|c| c.1.anime_folder),
        };
        let title = TitleLang {
            original: l.original.clone(),
            spoken: str_list(l.spoken.as_ref()),
            countries: str_list(l.countries.as_ref()),
        };
        // A copy marked as the wrong language counts even where the rules allow any language
        // (anime, an exempt title): the person asked for it.
        let marked = copies.iter().any(|c| c.1.marked);
        let wanted =
            wanted_for(cfg, preferred, &ctx).or_else(|| marked.then(|| preferred.to_vec()));
        let v = match wanted {
            Some(w) if cfg.enabled || marked => decide(
                &copies.iter().map(|c| c.1.clone()).collect::<Vec<_>>(),
                &title,
                &w,
            ),
            _ => Verdict {
                foreign: vec![false; copies.len()],
                ..Verdict::default()
            },
        };
        for ((id, _), f) in copies.iter().zip(&v.foreign) {
            if *f {
                foreign_on.push(*id)
            } else {
                foreign_off.push(*id)
            }
        }
        // A title that was hidden and now has a copy it wants: the foreign copies can go.
        if l.was_hidden && !v.hidden && cfg.when_replaced == "remove" {
            retire.extend(
                copies
                    .iter()
                    .zip(&v.foreign)
                    .filter(|(_, f)| **f)
                    .map(|(c, _)| c.0),
            );
        }
        pass.hidden += usize::from(v.hidden && !l.was_hidden);
        pass.unhidden += usize::from(!v.hidden && l.was_hidden);
        set_id.push(l.id);
        set_hidden.push(v.hidden);
        set_unknown.push(v.unknown);
        set_found.push(v.found.join(","));
        set_source.push(v.source.map(|s| s.as_str().to_string()).unwrap_or_default());
        set_reason.push(v.reason.map(|s| s.as_str().to_string()).unwrap_or_default());
    }
    sqlx::query(
        "UPDATE titles t SET lang_hidden = u.h, lang_unknown = u.k, lang_found = CASE WHEN u.f = '' THEN '{}' ELSE string_to_array(u.f, ',') END,
                lang_source = NULLIF(u.s, ''), lang_reason = NULLIF(u.r, '')
         FROM unnest($1::bigint[], $2::bool[], $3::bool[], $4::text[], $5::text[], $6::text[]) AS u(id, h, k, f, s, r) WHERE t.id = u.id",
    )
    .bind(&set_id)
    .bind(&set_hidden)
    .bind(&set_unknown)
    .bind(&set_found)
    .bind(&set_source)
    .bind(&set_reason)
    .execute(pool)
    .await?;
    sqlx::query("UPDATE files SET lang_foreign = true WHERE title_id = ANY($2) AND id = ANY($1) AND NOT lang_foreign").bind(&foreign_on).bind(&set_id).execute(pool).await?;
    sqlx::query("UPDATE files SET lang_foreign = false WHERE title_id = ANY($2) AND id = ANY($1) AND lang_foreign").bind(&foreign_off).bind(&set_id).execute(pool).await?;
    if !retire.is_empty() {
        sqlx::query("UPDATE files SET state = 'dead', suppressed = true WHERE title_id = ANY($2) AND id = ANY($1)").bind(&retire).bind(&set_id).execute(pool).await?;
    }
    sqlx::query("SELECT tachyon_refresh_lang_hidden($1)")
        .bind(&set_id)
        .execute(pool)
        .await?;
    Ok(pass)
}

#[derive(sqlx::FromRow)]
struct EpRow {
    id: i64,
    season: i64,
    show: i64,
    hidden: bool,
    unknown: bool,
    source: Option<String>,
    found: Vec<String>,
}

/// Applies `infer` to the episodes of these shows. Returns how many episodes took a verdict, and
/// how many earlier inferences no longer hold (those are marked for judging again).
async fn infer_shows(pool: &PgPool, shows: &[i64]) -> Result<(usize, usize), ApiError> {
    let rows: Vec<EpRow> = sqlx::query_as(
        "SELECT e.id, e.parent_id AS season, se.parent_id AS show, e.lang_hidden AS hidden, e.lang_unknown AS unknown, e.lang_source AS source, e.lang_found AS found
         FROM titles se JOIN titles e ON e.parent_id = se.id AND e.kind = 'episode' AND e.playable
         WHERE se.parent_id = ANY($1) AND se.kind = 'season'
           AND EXISTS (SELECT 1 FROM titles x JOIN titles s2 ON s2.id = x.parent_id WHERE s2.parent_id = se.parent_id AND x.kind = 'episode' AND (x.lang_unknown OR x.lang_source IN ('season', 'show')))",
    )
    .bind(shows)
    .fetch_all(pool)
    .await?;
    let mut by_show: BTreeMap<i64, Vec<LeafState>> = BTreeMap::new();
    for r in rows {
        by_show.entry(r.show).or_default().push(LeafState {
            id: r.id,
            season: r.season,
            hidden: r.hidden,
            unknown: r.unknown,
            source: r.source.as_deref().and_then(Signal::parse),
            found: r.found,
        });
    }
    let (mut id, mut hidden, mut source, mut found) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut redo: Vec<i64> = Vec::new();
    for leaves in by_show.values() {
        let got = infer(leaves);
        for l in leaves
            .iter()
            .filter(|l| matches!(l.source, Some(Signal::Season | Signal::Show)))
        {
            if !got.iter().any(|g| g.id == l.id) {
                redo.push(l.id);
            }
        }
        for g in got {
            let cur = leaves.iter().find(|l| l.id == g.id);
            if cur.is_some_and(|c| {
                !c.unknown
                    && c.hidden == g.hidden
                    && c.source == Some(g.source)
                    && c.found == g.found
            }) {
                continue;
            }
            id.push(g.id);
            hidden.push(g.hidden);
            source.push(g.source.as_str().to_string());
            found.push(g.found.join(","));
        }
    }
    if !id.is_empty() {
        sqlx::query(
            "UPDATE titles t SET lang_hidden = u.h, lang_unknown = false, lang_reason = NULL, lang_source = u.s,
                    lang_found = CASE WHEN u.f = '' THEN '{}' ELSE string_to_array(u.f, ',') END
             FROM unnest($1::bigint[], $2::bool[], $3::text[], $4::text[]) AS u(id, h, s, f) WHERE t.id = u.id",
        )
        .bind(&id)
        .bind(&hidden)
        .bind(&source)
        .bind(&found)
        .execute(pool)
        .await?;
        let on: Vec<i64> = id
            .iter()
            .zip(&hidden)
            .filter(|x| *x.1)
            .map(|x| *x.0)
            .collect();
        let off: Vec<i64> = id
            .iter()
            .zip(&hidden)
            .filter(|x| !*x.1)
            .map(|x| *x.0)
            .collect();
        sqlx::query(
            "UPDATE files SET lang_foreign = true WHERE title_id = ANY($1) AND NOT lang_foreign",
        )
        .bind(&on)
        .execute(pool)
        .await?;
        sqlx::query(
            "UPDATE files SET lang_foreign = false WHERE title_id = ANY($1) AND lang_foreign",
        )
        .bind(&off)
        .execute(pool)
        .await?;
        sqlx::query("SELECT tachyon_refresh_lang_hidden($1)")
            .bind(&id)
            .execute(pool)
            .await?;
    }
    if !redo.is_empty() {
        sqlx::query("UPDATE titles SET lang_dirty = true WHERE id = ANY($1)")
            .bind(&redo)
            .execute(pool)
            .await?;
    }
    Ok((id.len(), redo.len()))
}

/// Marks every movie and episode for judging again (in slices, so it never locks the table).
pub async fn mark_all(pool: &PgPool) -> Result<(), ApiError> {
    in_id_slices(pool, "UPDATE titles SET lang_dirty = true WHERE id > $1 AND id <= $2 AND kind IN ('movie', 'episode') AND NOT lang_dirty").await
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

/// Bumped when the way verdicts are reached changes: every title is then judged again once.
const LOGIC_VERSION: i64 = 3;

async fn logic_is_current(pool: &PgPool) -> Result<bool, ApiError> {
    let v: Option<Value> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'languageHidingLogic'")
            .fetch_optional(pool)
            .await?;
    Ok(v.and_then(|v| v.as_i64())
        .is_some_and(|v| v >= LOGIC_VERSION))
}

async fn logic_done(pool: &PgPool) -> Result<(), ApiError> {
    sqlx::query("INSERT INTO settings (key, value) VALUES ('languageHidingLogic', $1) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value").bind(json!(LOGIC_VERSION)).execute(pool).await?;
    Ok(())
}

/// Judges what ingest, a probe or a scan touched (cheap when nothing is dirty), every 20 seconds,
/// then asks for English versions when that is on.
pub fn spawn_worker(pool: PgPool) {
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(30)).await;
        loop {
            let run = async {
                let cfg = config(&pool).await?;
                if cfg.enabled {
                    if !logic_is_current(&pool).await? {
                        mark_all(&pool).await?;
                        logic_done(&pool).await?;
                    }
                    let dirty: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM titles WHERE lang_dirty AND kind IN ('movie', 'episode'))").fetch_one(&pool).await?;
                    if dirty {
                        apply(&pool).await?;
                    }
                    if cfg.auto_request_english {
                        auto_request(&pool, &cfg).await?;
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

// ---- asking for English versions -------------------------------------------------------------

/// A hidden movie, or a show with hidden episodes, as the requests see it.
#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct Hidden {
    pub id: i64,
    pub kind: String,
    pub tmdb_id: Option<i64>,
    pub name: String,
    pub year: Option<i32>,
    pub poster: Option<String>,
    /// The language most of it is in (ISO 639-1; empty when not known).
    pub lang: String,
    pub episodes: i64,
    pub requested: bool,
}

/// Request statuses that count as "already asked for".
const OPEN_REQUEST: &str = "('pending', 'approved', 'searching', 'sent')";

fn hidden_sql(extra: &str) -> String {
    format!(
        "WITH h AS (
           SELECT t.id, t.kind, t.tmdb_id, t.name, t.year, t.metadata->>'posterPath' AS poster, COALESCE(t.lang_found[1], '') AS lang, 1::bigint AS episodes,
                  t.metadata->>'originalLanguage' AS original, t.lang_source AS source
           FROM titles t WHERE t.lang_hidden AND t.kind = 'movie' AND NOT t.lang_kept AND NOT t.lang_exempt
           UNION ALL
           SELECT sh.id, sh.kind, sh.tmdb_id, sh.name, sh.year, sh.metadata->>'posterPath', COALESCE(mode() WITHIN GROUP (ORDER BY e.lang_found[1]), ''), count(*),
                  sh.metadata->>'originalLanguage', mode() WITHIN GROUP (ORDER BY e.lang_source)
           FROM titles e JOIN titles se ON se.id = e.parent_id JOIN titles sh ON sh.id = se.parent_id
           WHERE e.lang_hidden AND e.kind = 'episode' AND NOT sh.lang_kept AND NOT sh.lang_exempt
           GROUP BY sh.id, sh.kind, sh.tmdb_id, sh.name, sh.year, sh.metadata->>'posterPath', sh.metadata->>'originalLanguage'
         )
         SELECT h.*, EXISTS (SELECT 1 FROM media_requests m WHERE m.tmdb_id = h.tmdb_id AND m.media_type = CASE h.kind WHEN 'movie' THEN 'movie' ELSE 'tv' END AND m.status IN {OPEN_REQUEST}) AS requested
         FROM h {extra}"
    )
}

pub(crate) async fn hidden_titles(pool: &PgPool) -> Result<Vec<Hidden>, ApiError> {
    Ok(sqlx::query_as(&hidden_sql("ORDER BY h.name"))
        .fetch_all(pool)
        .await?)
}

async fn hidden_episodes(pool: &PgPool, show: i64) -> Result<Vec<crate::missing::Ep>, ApiError> {
    let eps: Vec<(i32, i32)> = sqlx::query_as(
        "SELECT se.season_number, e.episode_number FROM titles se JOIN titles e ON e.parent_id = se.id AND e.lang_hidden
         WHERE se.parent_id = $1 AND se.season_number IS NOT NULL ORDER BY 1, 2",
    )
    .bind(show)
    .fetch_all(pool)
    .await?;
    Ok(eps
        .into_iter()
        .map(|(season, episode)| crate::missing::Ep { season, episode })
        .collect())
}

/// Asks for the English version of a hidden movie or show (its hidden episodes) as `user`.
async fn request_hidden(
    pool: &PgPool,
    user: i64,
    profile: Option<i64>,
    status: &str,
    h: &Hidden,
    auto: bool,
) -> Result<i64, ApiError> {
    let tmdb_id = h.tmdb_id.ok_or_else(|| {
        ApiError::bad_request("this title has no TMDB match, so it can't be requested")
    })?;
    let (media_type, episodes) = if h.kind == "movie" {
        ("movie", Vec::new())
    } else {
        ("tv", hidden_episodes(pool, h.id).await?)
    };
    request_english(
        pool,
        user,
        profile,
        status,
        media_type,
        tmdb_id,
        &h.name,
        h.year,
        h.poster.as_deref(),
        episodes,
        auto,
    )
    .await
}

/// How many titles the server asked an English version of on its own in the last hour.
async fn auto_requests_last_hour(pool: &PgPool) -> Result<i64, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM lang_auto_requests WHERE created_at > now() - interval '1 hour'",
    )
    .fetch_one(pool)
    .await?)
}

/// Titles hidden because their file is in another language while the title itself is English get
/// their English version requested (once each, at most `auto_requests_per_hour` per hour), as the
/// first admin, through the normal request system: the admin's permissions, quota and approval
/// rules apply, so a request that needs approval waits for it. Requests carry `want_audio = en`,
/// so fulfilment rules out other languages' releases and prefers ones that say English.
/// Returns how many were made.
pub async fn auto_request(pool: &PgPool, cfg: &HideConfig) -> Result<usize, ApiError> {
    static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = LOCK.lock().await;
    if !cfg.enabled || !cfg.auto_request_english || !crate::requests::native_mode(pool).await? {
        return Ok(0);
    }
    let budget = i64::from(cfg.auto_requests_per_hour) - auto_requests_last_hour(pool).await?;
    if budget <= 0 {
        return Ok(0);
    }
    let Some((owner, profile)) = owner(pool).await? else {
        return Ok(0);
    };
    let perms = crate::reqperm::perms_of(pool, owner).await?;
    let sql = hidden_sql(&format!(
        "WHERE lower(split_part(coalesce(h.original, ''), '-', 1)) IN ('en', 'eng', 'english') AND h.tmdb_id IS NOT NULL
           AND coalesce(h.source, '') NOT IN ('tmdb', 'country')
           AND NOT EXISTS (SELECT 1 FROM lang_auto_requests a WHERE a.title_id = h.id)
           AND NOT EXISTS (SELECT 1 FROM media_requests m WHERE m.tmdb_id = h.tmdb_id AND m.media_type = CASE h.kind WHEN 'movie' THEN 'movie' ELSE 'tv' END
                           AND m.status IN ('pending', 'approved', 'searching', 'sent', 'failed', 'declined'))
         ORDER BY h.id LIMIT {}",
        budget.min(200)
    ));
    let todo: Vec<Hidden> = sqlx::query_as(&sql).fetch_all(pool).await?;
    let mut made = 0;
    for h in todo {
        let media_type = if h.kind == "movie" { "movie" } else { "tv" };
        if !perms.can_request(media_type) {
            continue;
        }
        let episodes = if media_type == "tv" {
            hidden_episodes(pool, h.id).await?
        } else {
            Vec::new()
        };
        if let Some(q) = perms.quota_for(media_type) {
            let eps: Vec<(i32, i32)> = episodes.iter().map(|e| (e.season, e.episode)).collect();
            let cost = crate::reqperm::cost(media_type, None, &eps);
            if crate::reqperm::used(pool, owner, profile, media_type, q.days).await? + cost
                > q.limit
            {
                continue;
            }
        }
        let status = if crate::requests::starts_approved(pool, &perms, media_type).await? {
            "approved"
        } else {
            "pending"
        };
        let id = request_hidden(pool, owner, profile, status, &h, true).await?;
        sqlx::query("INSERT INTO lang_auto_requests (title_id, request_id) VALUES ($1, $2) ON CONFLICT DO NOTHING").bind(h.id).bind(id).execute(pool).await?;
        if status == "pending" {
            crate::requests::notify_request(pool, id, "request_pending", Some(owner), None).await;
        }
        made += 1;
    }
    Ok(made)
}

/// The first admin (`permissions.admin`, as `admin::is_admin` reads it) and their first profile: who
/// the server's own requests are made as.
async fn owner(pool: &PgPool) -> Result<Option<(i64, Option<i64>)>, ApiError> {
    let id: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM users WHERE permissions->>'admin' = 'true' ORDER BY id LIMIT 1",
    )
    .fetch_optional(pool)
    .await?;
    let Some(id) = id else { return Ok(None) };
    let profile: Option<i64> =
        sqlx::query_scalar("SELECT id FROM profiles WHERE user_id = $1 ORDER BY id LIMIT 1")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    Ok(Some((id, profile)))
}

/// What the request pipeline needs for a request that wants English audio: other languages'
/// releases are ruled out and ones that say English come first, whether or not hiding is on.
pub fn english_pref(audio: &str) -> crate::releases::LangPref {
    crate::releases::LangPref {
        preferred: vec![audio.to_string()],
        original: None,
    }
}

// ---- marking a copy as the wrong language ------------------------------------------------------

/// `POST|DELETE /titles/{id}/wrong-language` for anyone who can see the title: a movie, an
/// episode, a season or a whole show.
pub fn user_router() -> Router<ApiState> {
    Router::new().route(
        "/titles/:id/wrong-language",
        post(mark_wrong).delete(unmark_wrong),
    )
}

/// The movie or show at the top of `id`, with what a request needs.
#[derive(sqlx::FromRow)]
struct Root {
    id: i64,
    kind: String,
    tmdb_id: Option<i64>,
    name: String,
    year: Option<i32>,
    poster: Option<String>,
}

async fn root_of(pool: &PgPool, id: i64) -> Result<Root, ApiError> {
    sqlx::query_as(
        "WITH RECURSIVE up AS (SELECT id, parent_id, 0 AS d FROM titles WHERE id = $1
                                UNION ALL SELECT t.id, t.parent_id, up.d + 1 FROM titles t JOIN up ON t.id = up.parent_id WHERE up.d < 3)
         SELECT t.id, t.kind, t.tmdb_id, t.name, t.year, t.metadata->>'posterPath' AS poster
         FROM up JOIN titles t ON t.id = up.id WHERE up.parent_id IS NULL LIMIT 1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| ApiError::not_found("no such title"))
}

/// The available copies of the movies and episodes under `id` (itself, a season's episodes, a
/// show's episodes).
const COPIES_UNDER: &str = "SELECT f.id FROM files f JOIN titles t ON t.id = f.title_id LEFT JOIN titles se ON se.id = t.parent_id
     WHERE f.state = 'available' AND t.kind IN ('movie', 'episode') AND (t.id = $1 OR t.parent_id = $1 OR se.parent_id = $1)";

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct MarkBody {
    /// Ask for the English version too (default yes).
    request: Option<bool>,
}

/// Marks every copy under the title as the wrong language (so the title is hidden until a copy in
/// a wanted language arrives) and asks for the English version through the request system, as
/// the caller: their request permissions, quota and approval rules apply.
async fn mark_wrong(
    State(st): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
    body: Option<Json<MarkBody>>,
) -> Result<Json<Value>, ApiError> {
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such title"))?;
    let pool = st.catalog.pool();
    st.qa(&a).await?.check_title(TitleId(id)).await?;
    let root = root_of(pool, id).await?;
    let marked = sqlx::query(&format!("INSERT INTO lang_wrong_files (file_id, marked_by) SELECT id, $2 FROM ({COPIES_UNDER}) c ON CONFLICT DO NOTHING"))
        .bind(id)
        .bind(a.user)
        .execute(pool)
        .await?
        .rows_affected();
    mark_root(pool, root.id).await?;
    apply(pool).await?;

    let want = body.and_then(|b| b.0.request).unwrap_or(true);
    let media_type = if root.kind == "movie" { "movie" } else { "tv" };
    let mut requested = Value::Null;
    if want {
        requested = match root.tmdb_id {
            None => {
                json!({ "made": false, "why": "This title has no TMDB match, so it can't be requested." })
            }
            Some(tmdb) => {
                let perms = crate::reqperm::perms_of(pool, a.user).await?;
                if !perms.can_request(media_type) {
                    json!({ "made": false, "why": "Your account can't make requests." })
                } else {
                    let episodes: Vec<crate::missing::Ep> = if media_type == "tv" {
                        let eps: Vec<(i32, i32)> = sqlx::query_as(
                            "SELECT se.season_number, t.episode_number FROM titles t JOIN titles se ON se.id = t.parent_id
                             WHERE t.kind = 'episode' AND se.season_number IS NOT NULL AND t.episode_number IS NOT NULL
                               AND (t.id = $1 OR t.parent_id = $1 OR se.parent_id = $1) ORDER BY 1, 2",
                        )
                        .bind(id)
                        .fetch_all(pool)
                        .await?;
                        eps.into_iter()
                            .map(|(season, episode)| crate::missing::Ep { season, episode })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    let status =
                        if crate::requests::starts_approved(pool, &perms, media_type).await? {
                            "approved"
                        } else {
                            "pending"
                        };
                    let rid = request_english(
                        pool,
                        a.user,
                        Some(a.profile.0),
                        status,
                        media_type,
                        tmdb,
                        &root.name,
                        root.year,
                        root.poster.as_deref(),
                        episodes,
                        false,
                    )
                    .await?;
                    if status == "pending" {
                        crate::requests::notify_request(
                            pool,
                            rid,
                            "request_pending",
                            Some(a.user),
                            None,
                        )
                        .await;
                    }
                    json!({ "made": true, "id": rid.to_string(), "status": status })
                }
            }
        };
    }
    let hidden: bool = sqlx::query_scalar("SELECT lang_hidden FROM titles WHERE id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap_or(false);
    Ok(Json(
        json!({ "marked": marked, "hidden": hidden, "request": requested }),
    ))
}

/// Takes the marks off every copy under the title.
async fn unmark_wrong(
    State(st): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id: i64 = id
        .parse()
        .map_err(|_| ApiError::not_found("no such title"))?;
    let pool = st.catalog.pool();
    // A marked title is usually hidden for its language: taking the mark off is the way back,
    // so it is allowed on a hidden title (library access is still checked).
    let mut q = st.qa(&a).await?;
    q.show_hidden = true;
    q.check_title(TitleId(id)).await?;
    let root = root_of(pool, id).await?;
    let n = sqlx::query(&format!(
        "DELETE FROM lang_wrong_files WHERE file_id IN ({COPIES_UNDER})"
    ))
    .bind(id)
    .execute(pool)
    .await?
    .rows_affected();
    mark_root(pool, root.id).await?;
    apply(pool).await?;
    Ok(Json(json!({ "unmarked": n })))
}

// ---- the admin API ------------------------------------------------------------------------

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/language-hiding", get(get_all).put(put_config))
        .route("/language-hiding/recheck", post(recheck))
        .route("/language-hiding/titles", get(titles))
        .route("/language-hiding/by-language", get(by_language))
        .route("/language-hiding/request-all", post(request_all))
        .route("/language-hiding/title/:id/:action", post(title_action))
}

async fn counts(pool: &PgPool) -> Result<Value, ApiError> {
    let (episodes, films, shows, unknown, exempt, pending): (i64, i64, i64, i64, i64, i64) =
        sqlx::query_as(
            "SELECT (SELECT count(*) FROM titles WHERE lang_hidden AND kind = 'episode'),
                (SELECT count(*) FROM titles WHERE lang_hidden AND kind = 'movie'),
                (SELECT count(*) FROM titles WHERE lang_hidden AND kind = 'show'),
                (SELECT count(*) FROM titles WHERE lang_unknown AND kind IN ('movie', 'episode')),
                (SELECT count(*) FROM titles WHERE lang_exempt),
                (SELECT count(*) FROM titles WHERE lang_dirty AND kind IN ('movie', 'episode'))",
        )
        .fetch_one(pool)
        .await?;
    let reasons: Vec<(Option<String>, i64)> = sqlx::query_as("SELECT lang_reason, count(*) FROM titles WHERE lang_unknown AND kind IN ('movie', 'episode') GROUP BY 1").fetch_all(pool).await?;
    let mut unknown_reasons = serde_json::Map::new();
    for w in Why::ALL {
        unknown_reasons.insert(
            w.as_str().into(),
            json!(reasons
                .iter()
                .filter(|r| r.0.as_deref() == Some(w.as_str()))
                .map(|r| r.1)
                .sum::<i64>()),
        );
    }
    let sources: Vec<(String, i64)> = sqlx::query_as("SELECT lang_source, count(*) FROM titles WHERE lang_source IS NOT NULL AND kind IN ('movie', 'episode') GROUP BY 1").fetch_all(pool).await?;
    let mut by_source = serde_json::Map::new();
    for (s, n) in sources {
        by_source.insert(s, json!(n));
    }
    Ok(json!({
        "episodes": episodes, "films": films, "shows": shows, "unknown": unknown, "exempt": exempt, "pending": pending,
        "unknownReasons": unknown_reasons, "sources": by_source,
    }))
}

async fn all_json(pool: &PgPool) -> Result<Value, ApiError> {
    let c = config(pool).await?;
    let l = crate::languages::config(pool).await?;
    let libs: Vec<(i64, String, String)> =
        sqlx::query_as("SELECT id, name, kind FROM libraries ORDER BY id")
            .fetch_all(pool)
            .await?;
    let mut v = serde_json::to_value(&c).unwrap_or_default();
    v["preferred"] = json!(l.preferred);
    v["languages"] = json!(crate::languages::language_list());
    v["libraryList"] = json!(libs
        .iter()
        .map(|(id, name, kind)| json!({"id": id.to_string(), "name": name, "kind": kind}))
        .collect::<Vec<_>>());
    v["counts"] = counts(pool).await?;
    v["autoRequestsLastHour"] = json!(auto_requests_last_hour(pool).await?);
    v["requestsNative"] = json!(crate::requests::native_mode(pool).await?);
    Ok(v)
}

async fn get_all(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    Ok(Json(all_json(st.catalog.pool()).await?))
}

/// Saves the settings and judges everything again in the background when a rule changed.
async fn put_config(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let cur = config(pool).await?;
    let new = merged(&cur, &b)?;
    let langs = crate::languages::config(pool).await?;
    let mut changed = new.rules_differ(&cur);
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
    source: Option<String>,
    reason: Option<String>,
    requested: bool,
}

fn list_json(r: &ListRow) -> Value {
    json!({
        "id": r.id.to_string(), "kind": r.kind, "title": r.name, "year": r.year, "tmdbId": r.tmdb_id,
        "found": r.found.iter().map(|c| json!({"code": c, "name": display_name(c)})).collect::<Vec<_>>(),
        "summary": crate::missing::only_in(&r.found), "kept": r.kept, "exempt": r.exempt, "hiddenEpisodes": r.hidden_episodes,
        "source": r.source, "reason": r.reason, "requested": r.requested,
    })
}

const LIST_COLS: &str =
    "t.id, t.kind, t.name, t.year, t.tmdb_id, t.lang_kept AS kept, t.lang_exempt AS exempt";
const REQUESTED: &str = "EXISTS (SELECT 1 FROM media_requests m WHERE m.tmdb_id = t.tmdb_id AND m.media_type = CASE t.kind WHEN 'movie' THEN 'movie' ELSE 'tv' END AND m.status IN ('pending', 'approved', 'searching', 'sent'))";

#[derive(sqlx::FromRow)]
struct UnknownShow {
    id: i64,
    name: String,
    year: Option<i32>,
    n: i64,
    why: Option<String>,
}

/// The "Not in your language" list: hidden movies and shows (with how each was decided), the
/// exempt ones, and what could not be judged (with why).
async fn titles(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let hidden: Vec<ListRow> = sqlx::query_as(&format!(
        "SELECT {LIST_COLS}, t.lang_found AS found, 0::bigint AS hidden_episodes, t.lang_source AS source, NULL::text AS reason, {REQUESTED} AS requested
         FROM titles t WHERE t.lang_hidden AND t.kind = 'movie'
         UNION ALL
         SELECT {LIST_COLS}, x.found, x.n AS hidden_episodes, x.src AS source, NULL::text AS reason, {REQUESTED} AS requested
         FROM (SELECT se.parent_id AS show_id, COALESCE(array_agg(DISTINCT l) FILTER (WHERE l IS NOT NULL), '{{}}') AS found, count(DISTINCT e.id) AS n,
                      mode() WITHIN GROUP (ORDER BY e.lang_source) AS src
               FROM titles e JOIN titles se ON se.id = e.parent_id LEFT JOIN LATERAL unnest(e.lang_found) l ON true
               WHERE e.lang_hidden AND e.kind = 'episode' GROUP BY se.parent_id) x
         JOIN titles t ON t.id = x.show_id
         ORDER BY 3 LIMIT 1000"
    ))
    .fetch_all(pool)
    .await?;
    let exempt: Vec<ListRow> = sqlx::query_as(&format!(
        "SELECT {LIST_COLS}, t.lang_found AS found, 0::bigint AS hidden_episodes, t.lang_source AS source, NULL::text AS reason, false AS requested FROM titles t WHERE t.lang_exempt ORDER BY t.sort_name LIMIT 500"
    ))
    .fetch_all(pool)
    .await?;
    let unknown: Vec<ListRow> = sqlx::query_as(&format!(
        "SELECT {LIST_COLS}, '{{}}'::text[] AS found, 0::bigint AS hidden_episodes, NULL::text AS source, t.lang_reason AS reason, false AS requested
         FROM titles t WHERE t.lang_unknown AND t.kind = 'movie' ORDER BY t.sort_name LIMIT 200"
    ))
    .fetch_all(pool)
    .await?;
    let unknown_shows: Vec<UnknownShow> = sqlx::query_as(
        "SELECT sh.id, sh.name, sh.year, count(*) AS n, mode() WITHIN GROUP (ORDER BY e.lang_reason) AS why
         FROM titles e JOIN titles se ON se.id = e.parent_id JOIN titles sh ON sh.id = se.parent_id
         WHERE e.lang_unknown AND e.kind = 'episode' GROUP BY sh.id, sh.name, sh.year ORDER BY sh.name LIMIT 200",
    )
    .fetch_all(pool)
    .await?;
    Ok(Json(json!({
        "hidden": hidden.iter().map(list_json).collect::<Vec<_>>(),
        "exempt": exempt.iter().map(list_json).collect::<Vec<_>>(),
        "unknown": unknown.iter().map(list_json).chain(unknown_shows.iter().map(|u| json!({"id": u.id.to_string(), "kind": "show", "title": u.name, "year": u.year, "unknownEpisodes": u.n, "reason": u.why}))).collect::<Vec<_>>(),
        "counts": counts(pool).await?,
    })))
}

/// Hidden titles grouped by the language they are in: how many there are, how many could be
/// requested (not asked for already, with a TMDB match), for "Request all in <language>".
async fn by_language(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let all = hidden_titles(st.catalog.pool()).await?;
    let mut groups: BTreeMap<String, Vec<&Hidden>> = BTreeMap::new();
    for h in &all {
        groups.entry(h.lang.clone()).or_default().push(h);
    }
    let mut out: Vec<Value> = groups
        .iter()
        .map(|(code, hs)| {
            let todo = hs.iter().filter(|h| h.tmdb_id.is_some() && !h.requested).count();
            json!({
                "code": code,
                "name": if code.is_empty() { "Language not known".to_string() } else { display_name(code) },
                "titles": hs.len(), "movies": hs.iter().filter(|h| h.kind == "movie").count(),
                "episodes": hs.iter().filter(|h| h.kind == "show").map(|h| h.episodes).sum::<i64>(),
                "requestable": todo, "requested": hs.iter().filter(|h| h.requested).count(),
                "noTmdb": hs.iter().filter(|h| h.tmdb_id.is_none()).count(),
            })
        })
        .collect();
    out.sort_by(|a, b| b["titles"].as_u64().cmp(&a["titles"].as_u64()));
    Ok(Json(json!({ "languages": out })))
}

/// Most titles one "Request all" asks for.
const REQUEST_ALL_MAX: usize = 1000;

/// "Request all in <language>": the English version of every hidden title in that language that
/// isn't requested yet (approved: the admin asked). Returns how many were requested.
async fn request_all(
    State(st): State<ApiState>,
    a: AdminAuthed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let code = b
        .get("language")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::bad_request("language is required"))?;
    let all = hidden_titles(pool).await?;
    let todo: Vec<&Hidden> = all
        .iter()
        .filter(|h| h.lang == code && h.tmdb_id.is_some() && !h.requested)
        .take(REQUEST_ALL_MAX)
        .collect();
    for h in &todo {
        request_hidden(pool, a.0.user, Some(a.0.profile.0), "approved", h, false).await?;
    }
    Ok(Json(
        json!({ "requested": todo.len(), "counts": counts(pool).await? }),
    ))
}

/// Request English / Keep / Mark as fine, for a hidden movie or show.
async fn title_action(
    State(st): State<ApiState>,
    a: AdminAuthed,
    Path((id, action)): Path<(i64, String)>,
) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let exists: Option<i64> =
        sqlx::query_scalar("SELECT id FROM titles WHERE id = $1 AND kind IN ('movie', 'show')")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    exists.ok_or_else(|| ApiError::not_found("no such movie or show"))?;
    match action.as_str() {
        "keep" | "unkeep" => {
            sqlx::query("UPDATE titles SET lang_kept = $2 WHERE id = $1")
                .bind(id)
                .bind(action == "keep")
                .execute(pool)
                .await?;
        }
        "exempt" | "unexempt" => {
            sqlx::query("UPDATE titles SET lang_exempt = $2 WHERE id = $1")
                .bind(id)
                .bind(action == "exempt")
                .execute(pool)
                .await?;
            mark_root(pool, id).await?;
            apply(pool).await?;
        }
        "request" => {
            let h = sqlx::query_as::<_, Hidden>(
                "SELECT id, kind, tmdb_id, name, year, metadata->>'posterPath' AS poster, ''::text AS lang, 0::bigint AS episodes, false AS requested
                 FROM titles WHERE id = $1",
            )
            .bind(id)
            .fetch_one(pool)
            .await?;
            request_hidden(pool, a.0.user, Some(a.0.profile.0), "approved", &h, false).await?;
            sqlx::query("UPDATE titles SET lang_kept = false WHERE id = $1")
                .bind(id)
                .execute(pool)
                .await?;
        }
        _ => return Err(ApiError::not_found("unknown action")),
    }
    Ok(Json(json!({ "ok": true, "counts": counts(pool).await? })))
}

/// Files a request for the episodes or movie that are only in another language, wanting English
/// audio; the normal pipeline then searches for an English release. Admin-made requests are
/// approved (`status`), the server's own follow the request rules. Returns the request's id.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn request_english(
    pool: &PgPool,
    user: i64,
    profile: Option<i64>,
    status: &str,
    media_type: &str,
    tmdb_id: i64,
    title: &str,
    year: Option<i32>,
    poster: Option<&str>,
    episodes: Vec<crate::missing::Ep>,
    auto: bool,
) -> Result<i64, ApiError> {
    let (seasons, eps) = if media_type == "tv" {
        let old: Option<(Option<Value>, Option<Value>)> = sqlx::query_as("SELECT seasons, episodes FROM media_requests WHERE media_type = 'tv' AND tmdb_id = $1 AND user_id = $2 AND status NOT IN ('available', 'declined', 'failed')")
            .bind(tmdb_id)
            .bind(user)
            .fetch_optional(pool)
            .await?;
        let old = old.map(|(s, e)| {
            (
                s.and_then(|v| serde_json::from_value::<Vec<i32>>(v).ok()),
                e.and_then(|v| serde_json::from_value::<Vec<crate::missing::Ep>>(v).ok())
                    .unwrap_or_default(),
            )
        });
        crate::missing::merge_parts(old, None, episodes)
    } else {
        (None, Vec::new())
    };
    let row: (i64,) = sqlx::query_as(
        "INSERT INTO media_requests (user_id, profile_id, media_type, tmdb_id, title, year, poster_path, seasons, backend, status, episodes, detail, want_audio)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'native', $9, $10, $11, 'en')
         ON CONFLICT (media_type, tmdb_id, user_id, (coalesce(profile_id, 0))) DO UPDATE SET seasons = EXCLUDED.seasons, episodes = EXCLUDED.episodes, backend = 'native', want_audio = 'en',
             status = CASE WHEN media_requests.status IN ('declined', 'failed', 'available', 'pending') THEN EXCLUDED.status ELSE media_requests.status END,
             attempts = CASE WHEN media_requests.status IN ('declined', 'failed', 'available') THEN 0 ELSE media_requests.attempts END,
             fulfilled = CASE WHEN media_requests.status IN ('declined', 'failed', 'available') THEN '[]'::jsonb ELSE media_requests.fulfilled END,
             next_try_at = CASE WHEN media_requests.status IN ('declined', 'failed', 'available') THEN NULL ELSE media_requests.next_try_at END, updated_at = now()
         RETURNING id",
    )
    .bind(user)
    .bind(profile)
    .bind(media_type)
    .bind(tmdb_id)
    .bind(title)
    .bind(year)
    .bind(poster)
    .bind(seasons.as_ref().map(|v| json!(v)))
    .bind(status)
    .bind((!eps.is_empty()).then(|| json!(eps)))
    .bind(if auto { "English copy wanted (automatic)" } else { "English copy wanted" })
    .fetch_one(pool)
    .await?;
    Ok(row.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }
    fn file(tracks: &[&str], rel: &[&str]) -> FileLang {
        FileLang {
            tracks: s(tracks),
            release_langs: s(rel),
            dual: rel.contains(&"multi"),
            ..FileLang::default()
        }
    }
    fn en() -> Vec<String> {
        s(&["en"])
    }
    fn title(orig: Option<&str>) -> TitleLang {
        TitleLang {
            original: orig.map(str::to_owned),
            ..TitleLang::default()
        }
    }
    fn audio(f: &FileLang, t: &TitleLang) -> Audio {
        file_audio(f, t, &en())
    }

    #[test]
    fn probed_tracks_come_first() {
        // A German dub of an English film: the tracks win over everything the name or TMDB say.
        let mut f = file(&["ger"], &["en"]);
        f.folder_langs = s(&["en"]);
        assert_eq!(
            audio(&f, &title(Some("en"))),
            Audio::Foreign(s(&["de"]), Signal::Audio)
        );
        // An English track is fine whatever the name says.
        assert_eq!(
            audio(&file(&["ger", "eng"], &["it"]), &title(Some("ko"))),
            Audio::Wanted(Signal::Audio)
        );
        // MULTi whose probed tracks hold no English is a foreign copy all the same.
        let v = decide(
            &[file(&["ger", "fre"], &["multi"])],
            &title(Some("en")),
            &en(),
        );
        assert!(v.hidden);
        assert_eq!((v.found, v.source), (s(&["de", "fr"]), Some(Signal::Audio)));
    }

    #[test]
    fn release_tags_come_second() {
        let t = title(Some("en"));
        assert_eq!(
            audio(&file(&[], &["it"]), &t),
            Audio::Foreign(s(&["it"]), Signal::Release)
        );
        assert_eq!(
            audio(&file(&["und"], &["de"]), &t),
            Audio::Foreign(s(&["de"]), Signal::Release)
        );
        // An English tag rescues unlabelled audio.
        assert_eq!(
            audio(&file(&["und"], &["en"]), &title(Some("fr"))),
            Audio::Wanted(Signal::Release)
        );
        // MULTi / dual audio carry English (of an English original, or when no other language is named) ...
        assert_eq!(
            audio(&file(&[], &["multi"]), &t),
            Audio::Wanted(Signal::Release)
        );
        assert_eq!(
            audio(&file(&[], &["multi"]), &title(Some("ko"))),
            Audio::Wanted(Signal::Release)
        );
        assert_eq!(
            audio(&file(&[], &["multi", "fr"]), &t),
            Audio::Wanted(Signal::Release)
        );
        // ... but MULTi.FRENCH of a Korean original proves nothing.
        assert_eq!(
            audio(&file(&[], &["multi", "fr"]), &title(Some("ko"))),
            Audio::Unknown(Why::MultiUnproven)
        );
        // SUBBED / VOSTFR: the audio is the original.
        let mut subbed = file(&[], &[]);
        subbed.subbed = true;
        assert_eq!(audio(&subbed, &t), Audio::Wanted(Signal::Release));
        assert_eq!(
            audio(&subbed, &title(Some("ja"))),
            Audio::Foreign(s(&["ja"]), Signal::Release)
        );
        assert_eq!(audio(&subbed, &title(None)), Audio::Unknown(Why::NoSignal));
        // DUBBED without a language: can't tell.
        let mut dubbed = file(&[], &[]);
        dubbed.dubbed = true;
        assert_eq!(audio(&dubbed, &t), Audio::Unknown(Why::DubbedUnnamed));
        assert_eq!(
            audio(&dubbed, &title(None)),
            Audio::Unknown(Why::DubbedUnnamed)
        );
    }

    #[test]
    fn folders_then_tmdb_then_country() {
        // kdrama/ without any tag.
        let mut f = file(&[], &[]);
        f.folder_langs = s(&["ko"]);
        assert_eq!(
            audio(&f, &title(None)),
            Audio::Foreign(s(&["ko"]), Signal::Folder)
        );
        // A release tag beats the folder.
        let mut g = file(&[], &["en"]);
        g.folder_langs = s(&["ko"]);
        assert_eq!(audio(&g, &title(None)), Audio::Wanted(Signal::Release));
        // The folder beats TMDB.
        assert_eq!(
            audio(&f, &title(Some("en"))),
            Audio::Foreign(s(&["ko"]), Signal::Folder)
        );
        // TMDB: an untagged, never probed file is the original audio.
        assert_eq!(
            audio(&file(&[], &[]), &title(Some("en"))),
            Audio::Wanted(Signal::Tmdb)
        );
        assert_eq!(
            audio(&file(&["und"], &[]), &title(Some("en"))),
            Audio::Wanted(Signal::Tmdb)
        );
        assert_eq!(
            audio(&file(&[], &[]), &title(Some("ko"))),
            Audio::Foreign(s(&["ko"]), Signal::Tmdb)
        );
        // ... unless the title speaks English too.
        let mixed = TitleLang {
            original: Some("ko".into()),
            spoken: s(&["ko", "en"]),
            ..TitleLang::default()
        };
        assert_eq!(
            audio(&file(&[], &[]), &mixed),
            Audio::Unknown(Why::MixedLanguages)
        );
        // Country, only when TMDB names no original language.
        let by_country = |c: &[&str]| TitleLang {
            countries: s(c),
            ..TitleLang::default()
        };
        assert_eq!(
            audio(&file(&[], &[]), &by_country(&["US"])),
            Audio::Wanted(Signal::Country)
        );
        assert_eq!(
            audio(&file(&[], &[]), &by_country(&["KR"])),
            Audio::Foreign(s(&["ko"]), Signal::Country)
        );
        assert_eq!(
            audio(&file(&[], &[]), &by_country(&["US", "FR"])),
            Audio::Unknown(Why::NoSignal)
        );
        // Nothing at all, probed or not.
        assert_eq!(
            audio(&file(&[], &[]), &title(None)),
            Audio::Unknown(Why::NoSignal)
        );
        assert_eq!(
            audio(&file(&["und"], &[]), &title(None)),
            Audio::Unknown(Why::UnlabelledTracks)
        );
    }

    #[test]
    fn hidden_only_when_every_copy_is_foreign() {
        let t = title(Some("en"));
        let v = decide(&[file(&["ger"], &[]), file(&["fre"], &[])], &t, &en());
        assert!(v.hidden);
        assert_eq!(v.foreign, vec![true, true]);
        // One English copy brings it back, and the German one is flagged as foreign (not the default).
        let v = decide(&[file(&["ger"], &[]), file(&["eng"], &[])], &t, &en());
        assert!(!v.hidden);
        assert_eq!(
            (v.foreign, v.source),
            (vec![true, false], Some(Signal::Audio))
        );
        // An undecidable copy beside a foreign one: not hidden, with the reason.
        let v = decide(&[file(&["ger"], &[]), file(&[], &[])], &title(None), &en());
        assert!(!v.hidden && v.unknown);
        assert_eq!(v.reason, Some(Why::NoSignal));
        assert!(!decide(&[], &t, &en()).hidden);
        // A foreign original is hidden too: this is not about dubs.
        assert!(decide(&[file(&["fre"], &[])], &title(Some("fr")), &en()).hidden);
        // The most trusted signal among agreeing copies is the one recorded.
        let v = decide(&[file(&[], &["de"]), file(&["ger"], &[])], &t, &en());
        assert_eq!(v.source, Some(Signal::Audio));
        // An untagged copy of an English original is English, so it keeps the title visible beside a German dub.
        let v = decide(&[file(&["ger"], &[]), file(&[], &[])], &t, &en());
        assert!(!v.hidden && !v.unknown);
        assert_eq!(v.source, Some(Signal::Tmdb));
    }

    fn leaf(
        id: i64,
        season: i64,
        hidden: bool,
        unknown: bool,
        source: Option<Signal>,
    ) -> LeafState {
        LeafState {
            id,
            season,
            hidden,
            unknown,
            source,
            found: if hidden { s(&["de"]) } else { vec![] },
        }
    }

    #[test]
    fn episodes_without_a_signal_take_their_season_then_their_show() {
        let ev = |id, season, hidden| leaf(id, season, hidden, false, Some(Signal::Release));
        let un = |id, season| leaf(id, season, false, true, None);
        // Season 1: two German episodes decide the unknown one. Season 2 has no evidence: the show's majority (German) applies.
        let got = infer(&[
            ev(1, 10, true),
            ev(2, 10, true),
            ev(3, 10, false),
            un(4, 10),
            un(5, 20),
            ev(6, 30, true),
        ]);
        assert_eq!(got.len(), 2);
        assert_eq!(
            got[0],
            Inferred {
                id: 4,
                hidden: true,
                found: s(&["de"]),
                source: Signal::Season
            }
        );
        assert_eq!(
            got[1],
            Inferred {
                id: 5,
                hidden: true,
                found: s(&["de"]),
                source: Signal::Show
            }
        );
        // An English majority makes the unknown episode fine.
        let got = infer(&[
            ev(1, 10, false),
            ev(2, 10, false),
            ev(3, 10, true),
            un(4, 10),
        ]);
        assert_eq!(
            got,
            [Inferred {
                id: 4,
                hidden: false,
                found: vec![],
                source: Signal::Season
            }]
        );
        // A tie decides nothing; no evidence decides nothing.
        assert!(infer(&[ev(1, 10, true), ev(2, 10, false), un(3, 10)]).is_empty());
        assert!(infer(&[un(1, 10), un(2, 10)]).is_empty());
        // TMDB-derived verdicts and earlier inferences are not evidence.
        assert!(infer(&[
            leaf(1, 10, true, false, Some(Signal::Tmdb)),
            leaf(2, 10, true, false, Some(Signal::Show)),
            un(3, 10)
        ])
        .is_empty());
        // An episode inferred earlier follows the evidence (here it is re-decided; with none it is left to be judged again).
        let got = infer(&[
            ev(1, 10, false),
            ev(2, 10, false),
            leaf(3, 10, true, false, Some(Signal::Season)),
        ]);
        assert_eq!(
            got,
            [Inferred {
                id: 3,
                hidden: false,
                found: vec![],
                source: Signal::Season
            }]
        );
    }

    #[test]
    fn english_requests_rule_out_other_languages_and_prefer_english() {
        use crate::releases::{lang_fit, words, LangFit};
        let pref = english_pref("en");
        let fit = |n: &str| lang_fit(&words(n), &pref);
        assert_eq!(
            fit("1080p WEB GERMAN"),
            LangFit::Reject("only German audio")
        );
        assert_eq!(fit("1080p WEB ENGLISH"), LangFit::Preferred);
        assert_eq!(fit("1080p WEB"), LangFit::Neutral);
    }

    #[test]
    fn anime_rules() {
        let mut cfg = HideConfig::default();
        let anime = Ctx {
            library_kind: Some("anime".into()),
            ..Ctx::default()
        };
        let tagged = Ctx {
            original: Some("ja".into()),
            genres: s(&["Animation", "Drama"]),
            ..Ctx::default()
        };
        let plain = Ctx {
            original: Some("ja".into()),
            genres: s(&["Drama"]),
            ..Ctx::default()
        };
        let folder = Ctx {
            anime_folder: true,
            ..Ctx::default()
        };
        let keyword = Ctx {
            original: Some("ja".into()),
            genres: s(&["Romance", "Comedy", "based on manga", "anime"]),
            ..Ctx::default()
        };
        assert!(
            is_anime(&anime)
                && is_anime(&tagged)
                && is_anime(&folder)
                && is_anime(&keyword)
                && !is_anime(&plain)
        );
        // Allowed in any language by default.
        assert_eq!(wanted_for(&cfg, &en(), &anime), None);
        assert_eq!(wanted_for(&cfg, &en(), &tagged), None);
        assert_eq!(wanted_for(&cfg, &en(), &folder), None);
        assert_eq!(wanted_for(&cfg, &en(), &plain), Some(en()));
        // Only Japanese and English: a German dub of an anime is hidden, a Japanese one is not.
        cfg.anime = "only".into();
        let w = wanted_for(&cfg, &en(), &anime).unwrap();
        assert_eq!(w, s(&["ja", "en"]));
        assert!(decide(&[file(&["ger"], &[])], &title(Some("ja")), &w).hidden);
        assert!(!decide(&[file(&["jpn"], &[])], &title(Some("ja")), &w).hidden);
        assert_eq!(
            wanted_for(&cfg, &en(), &plain),
            Some(en()),
            "only anime follows the anime rule"
        );
    }

    #[test]
    fn library_and_title_overrides() {
        let mut cfg = HideConfig::default();
        cfg.libraries.insert(
            "7".into(),
            LibraryRule {
                mode: "exempt".into(),
                languages: vec![],
            },
        );
        cfg.libraries.insert(
            "8".into(),
            LibraryRule {
                mode: "custom".into(),
                languages: s(&["fr", "en"]),
            },
        );
        let in_lib = |l| Ctx {
            library: Some(l),
            ..Ctx::default()
        };
        assert_eq!(
            wanted_for(&cfg, &en(), &in_lib(7)),
            None,
            "World cinema is exempt"
        );
        assert_eq!(wanted_for(&cfg, &en(), &in_lib(8)), Some(s(&["fr", "en"])));
        assert_eq!(wanted_for(&cfg, &en(), &in_lib(9)), Some(en()));
        assert_eq!(
            wanted_for(
                &cfg,
                &en(),
                &Ctx {
                    exempt: true,
                    ..in_lib(9)
                }
            ),
            None,
            "marked as fine"
        );
    }

    #[test]
    fn settings_validate() {
        let c = HideConfig::default();
        assert!(!c.enabled, "off until the owner turns it on");
        assert_eq!(c.anime, "any");
        assert!(!c.auto_request_english && c.auto_requests_per_hour == 20);
        let n = merged(&c, &json!({"enabled": true, "anime": "only", "animeLanguages": ["Japanese", "eng"], "libraries": {"3": {"mode": "exempt"}, "4": {"mode": "default"}}})).unwrap();
        assert!(n.enabled);
        assert_eq!(n.anime_languages, s(&["ja", "en"]));
        assert_eq!(n.libraries.len(), 1, "default rules are not stored");
        assert!(merged(&c, &json!({"anime": "some"})).is_err());
        assert!(merged(&c, &json!({"animeLanguages": []})).is_err());
        assert!(merged(&c, &json!({"animeLanguages": ["klingon"]})).is_err());
        assert!(merged(&c, &json!({"libraries": {"x": {"mode": "exempt"}}})).is_err());
        assert!(merged(&c, &json!({"libraries": {"1": {"mode": "custom"}}})).is_err());
        let a = merged(
            &c,
            &json!({"autoRequestEnglish": true, "autoRequestsPerHour": 5}),
        )
        .unwrap();
        assert!(a.auto_request_english && a.auto_requests_per_hour == 5);
        assert!(
            !a.rules_differ(&c),
            "the automatic-request settings don't re-judge anything"
        );
        assert!(n.rules_differ(&c));
        assert!(merged(&c, &json!({"autoRequestsPerHour": 0})).is_err());
        assert!(merged(&c, &json!({"autoRequestsPerHour": 5000})).is_err());
    }
}
