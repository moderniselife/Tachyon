//! The bring-your-own-LLM routes: AI subtitle tracks and translation, natural-language search,
//! recaps, the viewer's preferred subtitle language, and the admin side (settings, test
//! connection, usage, the organisation review queue). The logic lives in `tachyon-ai`.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use tachyon_ai::organise::OrgError;
use tachyon_ai::subtitles::{JobState, Track};
use tachyon_ai::{AiError, AiService, Feature, UpdateError};
use tachyon_catalog::ProfileId;
use tachyon_playback::subs::{language_info, LANGS};
use tachyon_playback::PlaybackService;

use crate::admin::AdminAuthed;
use crate::collections::Rules;
use crate::dto::{PlaySession, SubtitleDto};
use crate::{ApiError, ApiState, Authed};

/// The subtitle index of the AI transcription track.
pub const AI_TRACK_INDEX: i32 = 2000;
/// The track index of a dub in `PlaySession.tracks` (`+ 0` with the original under it, `+ 1`
/// voices only).
pub const DUB_TRACK_BASE: i32 = 5000;

fn ai_of(st: &ApiState) -> Result<&Arc<AiService>, ApiError> {
    st.ai
        .as_ref()
        .ok_or_else(|| ApiError::not_found("AI features are not available on this server"))
}

fn ai_err(e: AiError) -> ApiError {
    match e {
        AiError::Off | AiError::FeatureOff(_) | AiError::NotConfigured(_) => {
            ApiError::unavailable(&e.to_string())
        }
        AiError::Budget(_) | AiError::SpendCap(_) => ApiError {
            status: StatusCode::TOO_MANY_REQUESTS,
            code: "budget_exhausted",
            message: e.to_string(),
            retry_after: None,
            data: None,
        },
        AiError::Timeout => ApiError::timeout(&e.to_string()),
        AiError::Http { .. } | AiError::Transport(_) | AiError::Invalid(_) => {
            ApiError::bad_gateway(&e.to_string())
        }
        AiError::Other(m) => ApiError::bad_gateway(&m),
        AiError::Db(_) => ApiError::internal("database error"),
    }
}

fn org_err(e: OrgError) -> ApiError {
    match e {
        OrgError::NotFound => ApiError::not_found("no such proposal"),
        OrgError::Conflict(m) => ApiError::conflict(&m),
        OrgError::Ai(e) => ai_err(e),
    }
}

/// The three-letter code of a profile-preference language (`es` → `spa`).
fn three(two: &str) -> Option<&'static str> {
    language_info(two).map(|l| l.1)
}

pub(crate) fn three_letter(two: &str) -> Option<&'static str> {
    three(two)
}

pub(crate) async fn preferred_language(st: &ApiState, profile: ProfileId) -> Option<String> {
    sqlx::query_scalar::<_, Option<String>>("SELECT subtitle_language FROM profiles WHERE id = $1")
        .bind(profile.0)
        .fetch_optional(st.catalog.pool())
        .await
        .ok()
        .flatten()
        .flatten()
}

fn translation_index(from: i32, lang_pos: usize) -> i32 {
    let slot = if from == AI_TRACK_INDEX {
        49
    } else if from >= 1000 {
        30 + (from - 1000).min(18)
    } else {
        from.clamp(0, 29)
    };
    3000 + lang_pos as i32 * 50 + slot
}

/// Add the "AI subtitles" track to a play session when the viewer has no subtitles in their
/// language (or none at all) and the feature is on. The transcription is made the first time
/// the track is loaded.
pub(crate) async fn add_tracks(
    st: &ApiState,
    profile: ProfileId,
    session: &str,
    play: &mut PlaySession,
) {
    let Some(ai) = &st.ai else { return };
    if !ai.feature_on(Feature::Subtitles) {
        return;
    }
    let Some(pb) = st.hooks.playback() else {
        return;
    };
    let want = preferred_language(st, profile)
        .await
        .and_then(|l| three(&l).map(str::to_owned));
    let has = |code: &str| {
        play.subtitles.iter().any(|s| {
            !s.forced
                && s.language
                    .as_deref()
                    .and_then(tachyon_playback::subs::language_code)
                    .as_deref()
                    == Some(code)
        })
    };
    let needed = match &want {
        Some(code) => !has(code),
        None => play.subtitles.is_empty(),
    };
    if !needed {
        return;
    }
    let Some((source, path)) = pb.session_file(session) else {
        return;
    };
    let ready = tokio::fs::try_exists(ai.track_file(&source, &path, &Track::Transcribe))
        .await
        .unwrap_or(false);
    let spoken = play
        .tracks
        .iter()
        .filter(|t| t.kind == "audio")
        .min_by_key(|t| !t.default)
        .and_then(|t| t.language.clone());
    play.subtitles.push(SubtitleDto {
        index: AI_TRACK_INDEX,
        language: spoken,
        title: Some("AI subtitles".into()),
        codec: "vtt".into(),
        url: format!("/api/v1/ai/subtitles/{session}/ai.vtt"),
        external: true,
        forced: false,
        default: false,
        generated: Some("ai-transcription".into()),
        state: Some(if ready { "ready" } else { "pending" }.into()),
    });
}

// ---- AI dubbing ---------------------------------------------------------------------------

/// What a profile may be dubbed into right now: its language and mix, the voice, and the
/// settings. None when dubbing is off, the profile has no dub language, the language is not on
/// the owner's list or has no voice, or the profile is a children's one and the owner keeps
/// dubbing from those.
pub(crate) struct DubWant {
    pub lang: String,
    pub mix: tachyon_ai::dub::Mix,
    pub voice: String,
}

async fn profile_dub(st: &ApiState, profile: ProfileId) -> (Option<String>, tachyon_ai::dub::Mix) {
    let row: Option<(Option<String>, String)> =
        sqlx::query_as("SELECT dub_language, dub_mix FROM profiles WHERE id = $1")
            .bind(profile.0)
            .fetch_optional(st.catalog.pool())
            .await
            .ok()
            .flatten();
    let (l, m) = row.unwrap_or((None, "duck".into()));
    (
        l.filter(|l| !l.trim().is_empty()),
        tachyon_ai::dub::Mix::parse(&m)
            .filter(|m| *m != tachyon_ai::dub::Mix::Original)
            .unwrap_or(tachyon_ai::dub::Mix::Duck),
    )
}

/// Children's profiles are the ones with a rating limit.
async fn is_kids(st: &ApiState, a: &Authed) -> bool {
    let perms = crate::admin_queries::permissions_of(st.catalog.pool(), a.user)
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    crate::parental::limit_for(st.catalog.pool(), &perms, a.profile.0)
        .await
        .ok()
        .flatten()
        .is_some()
}

fn allowed_voice(s: &tachyon_ai::Settings, lang: &str) -> Option<String> {
    let lang = tachyon_ai::tts::normalise_lang(lang);
    s.dubbing
        .languages
        .iter()
        .any(|l| l.eq_ignore_ascii_case(&lang))
        .then(|| s.dubbing.voice_for(&lang).map(str::to_owned))
        .flatten()
}

/// The dub this caller may have, for `lang` (their saved language when None).
pub(crate) async fn dub_for(st: &ApiState, a: &Authed, lang: Option<&str>) -> Option<DubWant> {
    let ai = st.ai.as_ref()?;
    st.hooks.playback()?;
    ai.dubbing()?;
    if !ai.feature_on(Feature::Dubbing) {
        return None;
    }
    let (saved, mix) = profile_dub(st, a.profile).await;
    let lang = lang.map(str::to_owned).or(saved)?;
    let s = ai.settings();
    let voice = allowed_voice(&s, &lang)?;
    if !s.dubbing.kids_profiles && is_kids(st, a).await {
        return None;
    }
    Some(DubWant {
        lang: tachyon_ai::tts::normalise_lang(&lang),
        mix,
        voice,
    })
}

/// Offer the dub in a play session (`tracks` entries and the audio group in the master
/// playlist). The session must have been started with HLS (`PlayRequest.force_hls`).
pub(crate) async fn add_dub_tracks(
    st: &ApiState,
    want: &DubWant,
    session: &str,
    play: &mut PlaySession,
) {
    let (Some(ai), Some(pb)) = (&st.ai, st.hooks.playback()) else {
        return;
    };
    let (Some(dub), Some(total)) = (ai.dubbing(), play.duration_ms.filter(|d| *d > 0)) else {
        return;
    };
    if !pb.is_hls_session(session) {
        return;
    }
    let Some((source, path)) = pb.session_file(session) else {
        return;
    };
    let spoken = play
        .tracks
        .iter()
        .filter(|t| t.kind == "audio")
        .find(|t| Some(t.index) == pb.session_audio_index(session))
        .or_else(|| {
            play.tracks
                .iter()
                .filter(|t| t.kind == "audio")
                .min_by_key(|t| !t.default)
        })
        .and_then(|t| t.language.clone())
        .and_then(|l| language_info(&l).map(|i| i.0.to_owned()));
    dub.register(
        session,
        tachyon_ai::dub::hook::DubSession::new(
            &source,
            &path,
            pb.session_audio_index(session),
            total as f64 / 1000.0,
            spoken,
            &want.lang,
            &want.voice,
            want.mix,
        ),
    );
    // The first seconds are made now, before the person picks the track, so that picking it
    // starts at once (only profiles with a dub language get here).
    dub.warm(session, play.start_ms.max(0) as f64 / 1000.0);
    let name = tachyon_ai::dub::hook::language_name(&want.lang);
    for (k, title) in [format!("{name} (dub)"), format!("{name} (dub, voice only)")]
        .into_iter()
        .enumerate()
    {
        play.tracks.push(crate::dto::Track {
            index: DUB_TRACK_BASE + k as i32,
            kind: "audio".into(),
            codec: "aac".into(),
            language: Some(want.lang.clone()),
            title: Some(title),
            default: false,
            generated: Some("ai-dub".into()),
            state: Some("pending".into()),
        });
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DubStart {
    session: String,
    language: String,
    #[serde(default)]
    mix: Option<String>,
    /// Where the viewer is, when the app knows (seconds into the film are taken from the video
    /// requests otherwise).
    #[serde(default)]
    position_ms: Option<i64>,
}

fn dub_status_json(
    st: &tachyon_ai::dub::DubStatus,
    lang: &str,
    mix: tachyon_ai::dub::Mix,
) -> Value {
    json!({
        "state": st.state,
        "leadSecs": st.lead_secs,
        "etaSecs": st.eta_secs,
        "error": st.error,
        "language": lang,
        "mix": mix.as_str(),
    })
}

/// `GET /ai/dub/languages`: what this profile can be dubbed into. Off (an empty list) when
/// dubbing is off or not set up, or this is a children's profile and the owner keeps dubbing
/// from those.
async fn dub_languages(State(st): State<ApiState>, a: Authed) -> Json<Value> {
    let (saved, mix) = profile_dub(&st, a.profile).await;
    let mut out = json!({
        "enabled": false, "languages": [], "preferred": { "language": saved, "mix": mix.as_str() },
        "mixes": [
            { "id": "duck", "name": "With the original sound underneath" },
            { "id": "voice", "name": "Voices only" },
        ],
    });
    let Some(ai) = &st.ai else { return Json(out) };
    if !ai.feature_on(Feature::Dubbing) || ai.dubbing().is_none() {
        return Json(out);
    }
    let s = ai.settings();
    if !s.dubbing.kids_profiles && is_kids(&st, &a).await {
        out["kidsBlocked"] = json!(true);
        return Json(out);
    }
    let list: Vec<Value> = s
        .dubbing
        .languages
        .iter()
        .filter_map(|l| {
            let voice = allowed_voice(&s, l)?;
            Some(json!({ "code": l, "name": tachyon_ai::dub::hook::language_name(l), "voice": voice }))
        })
        .collect();
    out["enabled"] = json!(!list.is_empty());
    out["languages"] = Value::Array(list);
    Json(out)
}

/// `POST /ai/dub/start {session, language, mix?, positionMs?}`: start (or join) the dub of a
/// play session. The first seconds are made at once, the rest a little ahead of the viewer.
async fn dub_start(
    State(st): State<ApiState>,
    a: Authed,
    Json(b): Json<DubStart>,
) -> Result<Json<Value>, ApiError> {
    let ai = ai_of(&st)?;
    ai.gate(Feature::Dubbing).map_err(ai_err)?;
    let pb = st
        .hooks
        .playback()
        .ok_or_else(|| ApiError::unavailable("dubbing needs playback"))?;
    let dub = ai
        .dubbing()
        .ok_or_else(|| ApiError::unavailable("dubbing is not connected to playback"))?;
    let s = crate::session_for(&st, &a, &b.session).await?;
    let s_ai = ai.settings();
    let lang = tachyon_ai::tts::normalise_lang(&b.language);
    let voice = allowed_voice(&s_ai, &lang)
        .ok_or_else(|| ApiError::bad_request("that language is not available for dubbing"))?;
    if !s_ai.dubbing.kids_profiles && is_kids(&st, &a).await {
        return Err(ApiError::forbidden(
            "Dubbing is not available on children's profiles on this server.",
        ));
    }
    if !pb.is_hls_session(&b.session) {
        return Err(ApiError::conflict(
            "This playback can't carry dubbed audio. Start it again with dubbing on.",
        ));
    }
    let (_, saved_mix) = profile_dub(&st, a.profile).await;
    let mix = match b.mix.as_deref() {
        None => saved_mix,
        Some(m) => tachyon_ai::dub::Mix::parse(m)
            .filter(|m| *m != tachyon_ai::dub::Mix::Original)
            .ok_or_else(|| ApiError::bad_request("mix must be duck or voice"))?,
    };
    let (source, path) = pb
        .session_file(&b.session)
        .ok_or_else(|| ApiError::not_found("no such session"))?;
    let total = s
        .duration_ms
        .filter(|d| *d > 0)
        .ok_or_else(|| ApiError::conflict("this file's length is not known"))?;
    let before = dub.session(&b.session);
    let reload = before.as_ref().is_some_and(|d| d.lang != lang);
    let spoken = before.as_ref().and_then(|d| d.source_lang.clone());
    dub.register(
        &b.session,
        tachyon_ai::dub::hook::DubSession::new(
            &source,
            &path,
            pb.session_audio_index(&b.session),
            total as f64 / 1000.0,
            spoken,
            &lang,
            &voice,
            mix,
        ),
    );
    let pos = b.position_ms.unwrap_or(0).max(0) as f64 / 1000.0;
    dub.start(&b.session, pos)
        .ok_or_else(|| ApiError::unavailable("dubbing could not start"))?;
    let status = dub
        .status(&b.session)
        .unwrap_or(tachyon_ai::dub::DubStatus {
            state: "idle",
            lead_secs: 0.0,
            eta_secs: None,
            error: None,
        });
    let mut out = dub_status_json(&status, &lang, mix);
    out["reloadPlaylist"] = json!(reload);
    Ok(Json(out))
}

/// `GET /ai/dub/:session/status`: how far the dub is. While `preparing` the original sound
/// plays; `stopped` means the monthly budget ran out, `failed` that a provider did.
async fn dub_status(
    State(st): State<ApiState>,
    a: Authed,
    Path(session): Path<String>,
) -> Result<Json<Value>, ApiError> {
    crate::session_for(&st, &a, &session).await?;
    let dub = st
        .ai
        .as_ref()
        .and_then(|ai| ai.dubbing())
        .ok_or_else(|| ApiError::not_found("dubbing is not available on this server"))?;
    let Some(ds) = dub.session(&session) else {
        return Ok(Json(
            json!({ "state": "off", "leadSecs": 0, "etaSecs": null, "error": null }),
        ));
    };
    let status = dub.status(&session).unwrap();
    Ok(Json(dub_status_json(&status, &ds.lang, ds.mix)))
}

// ---- viewer routes ------------------------------------------------------------------------

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/ai/status", get(status))
        .route("/ai/search", post(search))
        .route("/ai/subtitles/translate", post(translate))
        .route("/ai/subtitles/:session/:file", get(subtitle_vtt))
        .route("/ai/dub/languages", get(dub_languages))
        .route("/ai/dub/start", post(dub_start))
        .route("/ai/dub/:session/status", get(dub_status))
        .route("/titles/:id/recap", get(recap))
        .route("/preferences", get(get_preferences).put(put_preferences))
}

fn language_list() -> Value {
    Value::Array(
        LANGS
            .iter()
            .map(|(two, three, name)| json!({ "code": two, "iso3": three, "name": name }))
            .collect(),
    )
}

/// What the player and the search box need to know: which features are on, and the languages
/// that can be chosen (also when AI is off: the preferred subtitle language is a plain setting).
async fn status(State(st): State<ApiState>, _a: Authed) -> Json<Value> {
    let Some(ai) = &st.ai else {
        return Json(json!({ "enabled": false, "features": {}, "languages": language_list() }));
    };
    let s = ai.settings();
    let on =
        |f: Feature| s.feature_on(f) && !(f == Feature::Subtitles && st.hooks.playback().is_none());
    let translation = on(Feature::Translation) && st.hooks.playback().is_some();
    let dubbing = on(Feature::Dubbing) && st.hooks.playback().is_some() && ai.dubbing().is_some();
    let enabled = dubbing
        || [
            Feature::Subtitles,
            Feature::Translation,
            Feature::Search,
            Feature::Recap,
        ]
        .iter()
        .any(|f| on(*f));
    Json(json!({
        "enabled": enabled,
        "features": { "subtitles": on(Feature::Subtitles), "translation": translation, "search": on(Feature::Search), "recap": on(Feature::Recap), "dubbing": dubbing },
        "languages": language_list(),
    }))
}

async fn auto_subtitles(st: &ApiState, profile: ProfileId) -> bool {
    sqlx::query_scalar::<_, bool>("SELECT auto_subtitles FROM profiles WHERE id = $1")
        .bind(profile.0)
        .fetch_optional(st.catalog.pool())
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

async fn no_kids(st: &ApiState, profile: ProfileId) -> bool {
    sqlx::query_scalar::<_, bool>("SELECT no_kids FROM profiles WHERE id = $1")
        .bind(profile.0)
        .fetch_optional(st.catalog.pool())
        .await
        .ok()
        .flatten()
        .unwrap_or(false)
}

async fn preferences_json(st: &ApiState, profile: ProfileId) -> Value {
    let (dub_language, dub_mix) = profile_dub(st, profile).await;
    json!({
        "subtitleLanguage": preferred_language(st, profile).await,
        "autoSubtitles": auto_subtitles(st, profile).await,
        "noKids": no_kids(st, profile).await,
        "dubLanguage": dub_language,
        "dubMix": dub_mix.as_str(),
    })
}

async fn get_preferences(State(st): State<ApiState>, a: Authed) -> Result<Json<Value>, ApiError> {
    Ok(Json(preferences_json(&st, a.profile).await))
}

/// `{"subtitleLanguage": "es"}` sets the preferred subtitle language (ISO 639-1 or a language
/// name), `null` or `""` clears it. `{"autoSubtitles": true}` turns subtitles on in that
/// language for everything, fetching them from OpenSubtitles when a file has none.
/// `{"noKids": true}`: recommendations for grown-ups only (children's titles in the history
/// don't count and none are suggested). `{"dubLanguage": "ar-EG"}` (a language tag, `null` clears)
/// and `{"dubMix": "duck" | "voice"}`: the AI dub this profile wants offered in what it plays.
async fn put_preferences(
    State(st): State<ApiState>,
    a: Authed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    if let Some(v) = b.get("subtitleLanguage") {
        let code: Option<&str> = match v {
            Value::Null => None,
            Value::String(s) if s.trim().is_empty() => None,
            Value::String(s) => Some(
                language_info(s)
                    .ok_or_else(|| ApiError::bad_request("unknown language"))?
                    .0,
            ),
            _ => {
                return Err(ApiError::bad_request(
                    "subtitleLanguage must be text or null",
                ))
            }
        };
        sqlx::query("UPDATE profiles SET subtitle_language = $2 WHERE id = $1")
            .bind(a.profile.0)
            .bind(code)
            .execute(st.catalog.pool())
            .await?;
    }
    if let Some(v) = b.get("autoSubtitles") {
        let on = v
            .as_bool()
            .ok_or_else(|| ApiError::bad_request("autoSubtitles must be true or false"))?;
        sqlx::query("UPDATE profiles SET auto_subtitles = $2 WHERE id = $1")
            .bind(a.profile.0)
            .bind(on)
            .execute(st.catalog.pool())
            .await?;
    }
    if let Some(v) = b.get("noKids") {
        let on = v
            .as_bool()
            .ok_or_else(|| ApiError::bad_request("noKids must be true or false"))?;
        sqlx::query("UPDATE profiles SET no_kids = $2 WHERE id = $1")
            .bind(a.profile.0)
            .bind(on)
            .execute(st.catalog.pool())
            .await?;
    }
    if let Some(v) = b.get("dubLanguage") {
        let code: Option<String> = match v {
            Value::Null => None,
            Value::String(s) if s.trim().is_empty() => None,
            Value::String(s) => {
                let t = tachyon_ai::tts::normalise_lang(s);
                let ok = (2..=3).contains(&t.split('-').next().unwrap_or("").len())
                    && t.len() <= 16
                    && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
                if !ok {
                    return Err(ApiError::bad_request("unknown language"));
                }
                Some(t)
            }
            _ => return Err(ApiError::bad_request("dubLanguage must be text or null")),
        };
        sqlx::query("UPDATE profiles SET dub_language = $2 WHERE id = $1")
            .bind(a.profile.0)
            .bind(code)
            .execute(st.catalog.pool())
            .await?;
    }
    if let Some(v) = b.get("dubMix") {
        let m = v
            .as_str()
            .filter(|m| matches!(*m, "duck" | "voice"))
            .ok_or_else(|| ApiError::bad_request("dubMix must be duck or voice"))?;
        sqlx::query("UPDATE profiles SET dub_mix = $2 WHERE id = $1")
            .bind(a.profile.0)
            .bind(m)
            .execute(st.catalog.pool())
            .await?;
    }
    Ok(Json(preferences_json(&st, a.profile).await))
}

fn typed_rules_check(v: &Value) -> Result<(), String> {
    let r: Rules = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
    r.validate()
}

async fn top_genres(st: &ApiState) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT g FROM (SELECT g, count(*) n FROM titles t, jsonb_array_elements_text(CASE WHEN jsonb_typeof(t.metadata->'genres') = 'array' THEN t.metadata->'genres' ELSE '[]'::jsonb END) g
         WHERE t.kind IN ('movie', 'show') GROUP BY g ORDER BY n DESC LIMIT 40) x",
    )
    .fetch_all(st.catalog.pool())
    .await
    .unwrap_or_default()
}

#[derive(Deserialize)]
struct SearchInput {
    query: String,
}

/// Natural-language search: the sentence becomes smart-collection rules (validated), which are
/// evaluated for this profile. Any trouble falls back to the plain text search.
async fn search(
    State(st): State<ApiState>,
    a: Authed,
    Json(b): Json<SearchInput>,
) -> Result<Json<Value>, ApiError> {
    let ai = ai_of(&st)?;
    let query = b.query.trim().to_owned();
    if query.is_empty() {
        return Err(ApiError::bad_request("query is empty"));
    }
    if !ai.feature_on(Feature::Search) {
        return Err(ApiError::unavailable(
            "natural-language search is turned off",
        ));
    }
    let q = st.qa(&a).await?;
    let genres = top_genres(&st).await;
    match ai
        .sentence_to_rules(Feature::Search, &query, &genres, &typed_rules_check)
        .await
    {
        Ok(nl) => {
            let mut rules: Rules = serde_json::from_value(nl.rules.clone())
                .map_err(|e| ApiError::bad_gateway(&e.to_string()))?;
            rules.limit.get_or_insert(60);
            let ids = q.evaluate(&rules, "added", a.profile).await?;
            let items = q.cards(&ids, a.profile).await?;
            Ok(Json(
                json!({ "mode": "ai", "rules": nl.rules, "explanation": nl.explanation, "items": items }),
            ))
        }
        Err(e) => {
            tracing::info!("natural-language search fell back to text search: {e}");
            let hits = st.catalog.search(&query, 40).await?;
            let ids = q
                .visible(hits.iter().map(|h| h.title.id.0).collect())
                .await?;
            let items = q.cards(&ids, a.profile).await?;
            Ok(Json(
                json!({ "mode": "text", "fallback": true, "reason": e.to_string(), "items": items }),
            ))
        }
    }
}

/// "Previously on": built from the episodes this profile has watched, cached per episode.
async fn recap(
    State(st): State<ApiState>,
    a: Authed,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let id = crate::parse_id(&id)?;
    st.qa(&a).await?.check_title(id).await?;
    let Some(ai) = &st.ai else {
        return Ok(Json(json!({ "available": false })));
    };
    if !ai.feature_on(Feature::Recap) {
        return Ok(Json(json!({ "available": false })));
    }
    match ai.recap(a.profile.0, id.0).await {
        Ok(Some((text, cached))) => Ok(Json(
            json!({ "available": true, "text": text, "cached": cached }),
        )),
        Ok(None) => Ok(Json(json!({ "available": false }))),
        Err(e @ (AiError::Budget(_) | AiError::SpendCap(_))) => {
            Ok(Json(json!({ "available": false, "reason": e.to_string() })))
        }
        Err(e) => Err(ai_err(e)),
    }
}

// ---- subtitles ----------------------------------------------------------------------------

async fn source_vtt(
    pb: &PlaybackService,
    ai: &AiService,
    session: &str,
    file: &(String, String),
    from: i32,
) -> Result<String, ApiError> {
    if from == AI_TRACK_INDEX {
        ai.cached_transcript(&file.0, &file.1).await.ok_or_else(|| {
            ApiError::conflict(
                "the AI subtitles are not finished yet; translate them once they are",
            )
        })
    } else {
        pb.subtitle_vtt(session, from)
            .await
            .map_err(crate::fetch_err)
    }
}

#[derive(Deserialize)]
struct TranslateInput {
    session: String,
    /// The subtitle index to translate (`subtitles[].index`; 2000 is the AI transcription).
    from: i32,
    /// The target language: ISO 639-1 code or English name.
    language: String,
}

/// Start (or find the cached) translation of a subtitle track; the answer is the new track.
async fn translate(
    State(st): State<ApiState>,
    a: Authed,
    Json(b): Json<TranslateInput>,
) -> Result<Json<SubtitleDto>, ApiError> {
    let ai = ai_of(&st)?;
    let pb = st
        .hooks
        .playback()
        .ok_or_else(|| ApiError::unavailable("playback is not set up on this server"))?;
    crate::session_for(&st, &a, &b.session).await?;
    let (two, _, name) =
        language_info(&b.language).ok_or_else(|| ApiError::bad_request("unknown language"))?;
    let file = pb
        .session_file(&b.session)
        .ok_or_else(|| ApiError::not_found("no such session"))?;
    let vtt = source_vtt(&pb, ai, &b.session, &file, b.from).await?;
    let t = Track::Translate {
        source_vtt: vtt,
        source_name: None,
        target_name: name.to_owned(),
        target_code: two.to_owned(),
    };
    let ready = tokio::fs::try_exists(ai.track_file(&file.0, &file.1, &t))
        .await
        .unwrap_or(false);
    if !ready {
        ai.track(&pb, &file.0, &file.1, t).await.map_err(ai_err)?; // starts the job
    }
    let pos = LANGS.iter().position(|l| l.0 == two).unwrap_or(0);
    Ok(Json(SubtitleDto {
        index: translation_index(b.from, pos),
        language: three(two).map(str::to_owned),
        title: Some(format!("AI translation ({name})")),
        codec: "vtt".into(),
        url: format!(
            "/api/v1/ai/subtitles/{}/tr-{}-{}.vtt",
            b.session, b.from, two
        ),
        external: true,
        forced: false,
        default: false,
        generated: Some("ai-translation".into()),
        state: Some(if ready { "ready" } else { "pending" }.into()),
    }))
}

/// A generated track as WebVTT, as far as it is made. The first request starts the job; the
/// `X-Tachyon-Ai-State` (`running`, `done`, `failed`) and `X-Tachyon-Ai-Progress` (0..1)
/// headers say how far it is, so a client can reload the track while it grows. The session id
/// is the credential, as for embedded subtitles.
async fn subtitle_vtt(
    State(st): State<ApiState>,
    Path((session, file)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let ai = ai_of(&st)?;
    let pb = st
        .hooks
        .playback()
        .ok_or_else(|| ApiError::not_found("no such session"))?;
    let key = file
        .strip_suffix(".vtt")
        .ok_or_else(|| ApiError::not_found("no such file"))?;
    let loc = pb
        .session_file(&session)
        .ok_or_else(|| ApiError::not_found("no such session"))?;
    let track = if key == "ai" {
        Track::Transcribe
    } else {
        let rest = key
            .strip_prefix("tr-")
            .ok_or_else(|| ApiError::not_found("no such file"))?;
        let (from, two) = rest
            .split_once('-')
            .ok_or_else(|| ApiError::not_found("no such file"))?;
        let from: i32 = from
            .parse()
            .map_err(|_| ApiError::not_found("no such file"))?;
        let (two, _, name) =
            language_info(two).ok_or_else(|| ApiError::not_found("no such file"))?;
        let vtt = source_vtt(&pb, ai, &session, &loc, from).await?;
        Track::Translate {
            source_vtt: vtt,
            source_name: None,
            target_name: name.to_owned(),
            target_code: two.to_owned(),
        }
    };
    let r = ai.track(&pb, &loc.0, &loc.1, track).await.map_err(ai_err)?;
    let cache = if r.state == JobState::Done {
        "private, max-age=3600"
    } else {
        "no-store"
    };
    let mut res = (
        [
            (header::CONTENT_TYPE, "text/vtt; charset=utf-8"),
            (header::CACHE_CONTROL, cache),
        ],
        r.vtt,
    )
        .into_response();
    let h = res.headers_mut();
    h.insert(
        "x-tachyon-ai-state",
        HeaderValue::from_static(r.state.as_str()),
    );
    h.insert(
        "x-tachyon-ai-progress",
        HeaderValue::from_str(&format!("{:.3}", r.progress))
            .unwrap_or(HeaderValue::from_static("0")),
    );
    if let Some(e) = r.error {
        let clean: String = e
            .chars()
            .filter(|c| c.is_ascii() && !c.is_control())
            .take(200)
            .collect();
        if let Ok(v) = HeaderValue::from_str(&clean) {
            h.insert("x-tachyon-ai-error", v);
        }
    }
    Ok(res)
}

// ---- admin --------------------------------------------------------------------------------

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/ai/config", get(admin_config).put(admin_put_config))
        .route("/ai/test", post(admin_test))
        .route(
            "/ai/dub/cache",
            get(admin_dub_cache).delete(admin_dub_purge),
        )
        .route("/ai/dub/voices", get(admin_dub_voices))
        .route("/ai/dub/predub", get(admin_dub_predub))
        .route("/ai/proposals", get(admin_proposals))
        .route("/ai/proposals/:id/accept", post(admin_accept))
        .route("/ai/proposals/:id/reject", post(admin_reject))
        .route("/ai/proposals/:id/undo", post(admin_undo))
        .route("/ai/organise/scan", post(admin_scan))
        .route("/ai/organise/status", get(admin_scan_status))
        .route("/ai/reviewer", get(admin_reviewer))
        .route("/ai/audit", get(admin_audit))
        .route("/ai/collection-rules", post(admin_collection_rules))
}

/// `GET /admin/ai/reviewer`: what the match assistant has done and still has to do, and what it
/// has cost this month (the progress line on Review).
async fn admin_reviewer(
    State(st): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(ai_of(&st)?.reviewer_status().await.map_err(ai_err)?))
}

async fn config_view(ai: &AiService) -> Result<Value, ApiError> {
    Ok(json!({
        "config": ai.settings().public(),
        "usage": ai.usage_report().await.map_err(ai_err)?,
        "proposals": ai.proposal_counts().await.map_err(ai_err)?,
    }))
}

async fn admin_config(
    State(st): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(config_view(ai_of(&st)?).await?))
}

async fn admin_put_config(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let ai = ai_of(&st)?;
    match ai.update(&b).await {
        Ok(()) => {}
        Err(UpdateError::Invalid(m)) => return Err(ApiError::bad_request(&m)),
        Err(UpdateError::Db(e)) => return Err(e.into()),
    }
    Ok(Json(config_view(ai).await?))
}

async fn admin_dub_cache(
    State(st): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    let ai = ai_of(&st)?;
    let (files, bytes) = ai.dub_cache_stats().await.map_err(ai_err)?;
    let voices = ai.cloned_voice_count().await.map_err(ai_err)?;
    Ok(Json(
        json!({ "files": files, "bytes": bytes, "limitGb": ai.settings().dubbing.cache_gb, "clonedVoices": voices }),
    ))
}

/// Where pre-dubbing is: what it is doing now, what the last pass did and how many dubs are
/// ready ahead of time.
async fn admin_dub_predub(
    State(st): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    let ai = ai_of(&st)?;
    let s = ai.settings();
    let ready = ai.pre_dubbed_count().await.map_err(ai_err)?;
    let mut p = serde_json::to_value(ai.pre_dub_progress()).unwrap_or_default();
    // before the first pass: off or waiting, by the settings
    if p["state"] == "off" && s.dubbing.pre_dub.enabled {
        p["state"] = json!("waiting");
    }
    Ok(Json(json!({
        "enabled": s.dubbing.pre_dub.enabled,
        "popularCount": s.dubbing.pre_dub.popular_count,
        "schedule": s.dubbing.pre_dub.schedule,
        "readyDubs": ready,
        "progress": p,
    })))
}

/// Throw away every dubbed chunk (files and index rows).
async fn admin_dub_purge(
    State(st): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    let ai = ai_of(&st)?;
    let (files, bytes) = ai.purge_dub_cache().await.map_err(ai_err)?;
    Ok(Json(json!({ "files": files, "bytes": bytes })))
}

#[derive(Deserialize)]
struct VoiceQuery {
    lang: Option<String>,
}

/// The voices the text-to-speech provider offers for a language.
async fn admin_dub_voices(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Query(q): Query<VoiceQuery>,
) -> Result<Json<Value>, ApiError> {
    let ai = ai_of(&st)?;
    let v = ai
        .tts_voices(q.lang.as_deref().unwrap_or(""))
        .await
        .map_err(ai_err)?;
    Ok(Json(json!({ "voices": v })))
}

/// Try a configuration, saved or not: `{"target": "llm" | "stt" | "tts" | "posters" | "all", ...the same fields as PUT}`.
async fn admin_test(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let ai = ai_of(&st)?;
    let target = b
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or("all")
        .to_owned();
    if !["llm", "stt", "tts", "posters", "all"].contains(&target.as_str()) {
        return Err(ApiError::bad_request(
            "target must be llm, stt, tts, posters or all",
        ));
    }
    // the tts test says one phrase: `{"text": ..., "voice": ..., "lang": ...}` (all optional)
    let say = |k: &str| {
        b.get(k)
            .and_then(Value::as_str)
            .map(|t| t.trim().chars().take(200).collect::<String>())
            .unwrap_or_default()
    };
    let phrase = (
        Some(say("text"))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| {
                "Hello, this is Tachyon. This is how your dubbed shows will sound.".into()
            }),
        say("voice"),
        say("lang"),
    );
    let s = ai
        .candidate(&b)
        .await
        .map_err(|m| ApiError::bad_request(&m))?;
    Ok(Json(ai.test(&s, &target, phrase).await))
}

#[derive(Deserialize)]
struct ProposalQuery {
    status: Option<String>,
    limit: Option<i64>,
    offset: Option<i64>,
}

async fn admin_proposals(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Query(q): Query<ProposalQuery>,
) -> Result<Json<Value>, ApiError> {
    let ai = ai_of(&st)?;
    let status = q.status.filter(|s| !s.is_empty() && s != "all");
    if status
        .as_deref()
        .is_some_and(|s| !["pending", "accepted", "rejected", "undone"].contains(&s))
    {
        return Err(ApiError::bad_request(
            "status must be pending, accepted, rejected, undone or all",
        ));
    }
    let items = ai
        .proposals(
            status.as_deref(),
            q.limit.unwrap_or(50).clamp(1, 200),
            q.offset.unwrap_or(0).max(0),
        )
        .await
        .map_err(ai_err)?;
    Ok(Json(
        json!({ "items": items, "counts": ai.proposal_counts().await.map_err(ai_err)? }),
    ))
}

async fn admin_accept(
    State(st): State<ApiState>,
    AdminAuthed(a): AdminAuthed,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        ai_of(&st)?
            .accept(id, Some(a.user), false)
            .await
            .map_err(org_err)?,
    ))
}

async fn admin_reject(
    State(st): State<ApiState>,
    AdminAuthed(a): AdminAuthed,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    ai_of(&st)?
        .reject(id, Some(a.user))
        .await
        .map_err(org_err)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn admin_undo(
    State(st): State<ApiState>,
    AdminAuthed(a): AdminAuthed,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        ai_of(&st)?.undo(id, Some(a.user)).await.map_err(org_err)?,
    ))
}

#[derive(Deserialize, Default)]
struct ScanQuery {
    /// Wait for the scan to finish instead of running it in the background.
    wait: Option<bool>,
    limit: Option<i64>,
}

async fn admin_scan(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Query(q): Query<ScanQuery>,
) -> Result<Response, ApiError> {
    let ai = ai_of(&st)?.clone();
    ai.gate(Feature::Organise).map_err(ai_err)?;
    if ai.scan_status()["running"].as_bool().unwrap_or(false) {
        return Err(ApiError::conflict("a scan is already running"));
    }
    let limit = q.limit.unwrap_or(20);
    if q.wait.unwrap_or(false) {
        let summary = ai.scan(limit).await.map_err(ai_err)?;
        return Ok(Json(summary).into_response());
    }
    tokio::spawn(async move {
        if let Err(e) = ai.scan(limit).await {
            tracing::warn!("organisation scan failed: {e}");
        }
    });
    Ok((StatusCode::ACCEPTED, Json(json!({ "started": true }))).into_response())
}

async fn admin_scan_status(
    State(st): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(ai_of(&st)?.scan_status()))
}

async fn admin_audit(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        json!({ "items": ai_of(&st)?.audit_log(100).await.map_err(ai_err)? }),
    ))
}

#[derive(Deserialize)]
struct SentenceInput {
    sentence: String,
}

/// A smart collection from a sentence: the rules, a suggested name, and how many titles match.
async fn admin_collection_rules(
    State(st): State<ApiState>,
    AdminAuthed(a): AdminAuthed,
    Json(b): Json<SentenceInput>,
) -> Result<Json<Value>, ApiError> {
    let ai = ai_of(&st)?;
    if b.sentence.trim().is_empty() {
        return Err(ApiError::bad_request(
            "describe the collection in a sentence",
        ));
    }
    if !ai.feature_on(Feature::Search) {
        return Err(ApiError::unavailable(
            "natural-language features are turned off",
        ));
    }
    let nl = ai
        .sentence_to_rules(
            Feature::Search,
            &b.sentence,
            &top_genres(&st).await,
            &typed_rules_check,
        )
        .await
        .map_err(ai_err)?;
    let rules: Rules = serde_json::from_value(nl.rules.clone())
        .map_err(|e| ApiError::bad_gateway(&e.to_string()))?;
    let ids = st
        .qa(&a)
        .await?
        .evaluate(&rules, "added", a.profile)
        .await?;
    Ok(Json(
        json!({ "rules": nl.rules, "name": nl.name, "explanation": nl.explanation, "count": ids.len() }),
    ))
}
