//! Admin routes for the built-in TV channels (`/api/v1/admin/channels/*`): channels, schedule
//! previews, replanning, Tunarr and Syndicate imports, and the AI channel drafts. The logic lives
//! in `tachyon-channels`. Viewers reach channels and the guide through the Live TV routes.

use std::sync::Arc;

use async_trait::async_trait;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{NaiveDate, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use tachyon_ai::provider::LlmRequest;
use tachyon_ai::{AiService, Feature};
use tachyon_channels::ai::Llm;
use tachyon_channels::import_tunarr::{import_tunarr, HttpTunarr, TunarrOptions};
use tachyon_channels::store::{self, ChannelError, ChannelPatch, NewChannel};
use tachyon_channels::{aiops, import_syndicate, service};

use crate::admin::AdminAuthed;
use crate::{ApiError, ApiState};

impl From<ChannelError> for ApiError {
    fn from(e: ChannelError) -> Self {
        match e {
            ChannelError::NotFound => ApiError::not_found("no such channel"),
            ChannelError::Invalid(m) => ApiError::bad_request(&m),
            ChannelError::Conflict(m) => ApiError::conflict(&m),
            ChannelError::Db(e) => ApiError::from(e),
        }
    }
}

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/channels", get(list).post(create))
        .route("/channels/settings", get(get_settings).put(put_settings))
        .route("/channels/filler-lists", get(filler_lists))
        .route("/channels/replan", post(replan_all))
        .route("/channels/import/tunarr", post(import_tunarr_route))
        .route("/channels/import/syndicate", post(import_syndicate_route))
        .route("/channels/import/report", get(import_report))
        .route("/channels/ai/channel", post(ai_channel))
        .route("/channels/ai/lineup", post(ai_lineup))
        .route("/channels/ai/audit", get(ai_audit))
        .route(
            "/channels/:id",
            get(get_one).patch(update).put(update).delete(remove),
        )
        .route("/channels/:id/schedule", get(schedule))
        .route("/channels/:id/replan", post(replan_one))
}

/// The configured language model as the channels' [`Llm`].
struct AiLlm(Arc<AiService>);

#[async_trait]
impl Llm for AiLlm {
    async fn complete(&self, system: &str, user: &str, max_tokens: u32) -> Result<String, String> {
        self.0
            .complete(
                Feature::Organise,
                &LlmRequest {
                    system,
                    user,
                    max_tokens,
                    json: true,
                    images: &[],
                },
            )
            .await
            .map(|c| c.text)
            .map_err(|e| e.to_string())
    }
}

fn llm(st: &ApiState) -> Result<AiLlm, ApiError> {
    let ai = st
        .ai
        .clone()
        .ok_or_else(|| ApiError::not_found("AI features are not available on this server"))?;
    if !ai.feature_on(Feature::Organise) {
        return Err(ApiError::unavailable(
            "AI is not configured: turn on the organisation assistant under Settings, AI",
        ));
    }
    Ok(AiLlm(ai))
}

/// Every channel with what it is airing right now (`nowPlaying`: title, label, startsAt, endsAt, or null).
async fn list(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let channels = store::list_channels(pool).await?;
    let now = Utc::now();
    let mut items = Vec::with_capacity(channels.len());
    for c in channels {
        let on_air = service::guide(pool, c.id, now, now + chrono::Duration::seconds(1))
            .await
            .unwrap_or_default()
            .into_iter()
            .find(|e| e.kind == "content" && e.starts_at <= now && e.ends_at > now);
        let mut v = serde_json::to_value(&c).unwrap_or_default();
        // nothing to air: only flex or missing programmes (a manual channel), or the library has nothing for it
        let empty = c.is_empty();
        v["empty"] = json!(empty);
        v["emptyNote"] = if empty {
            json!("empty \u{2014} add content")
        } else {
            Value::Null
        };
        v["nowPlaying"] = on_air.map(|e| json!({"title": e.title, "label": e.label, "startsAt": e.starts_at, "endsAt": e.ends_at})).unwrap_or(Value::Null);
        items.push(v);
    }
    Ok(Json(json!({ "items": items })))
}

/// Filler lists (made by imports), for the channel form.
async fn filler_lists(
    State(st): State<ApiState>,
    _a: AdminAuthed,
) -> Result<Json<Value>, ApiError> {
    let rows: Vec<(i64, String, i64)> = sqlx::query_as("SELECT l.id, l.name, (SELECT count(*) FROM vchannel_filler_items i WHERE i.list_id = l.id) FROM vchannel_filler_lists l ORDER BY l.name").fetch_all(st.catalog.pool()).await?;
    Ok(Json(
        json!({ "items": rows.into_iter().map(|(id, name, items)| json!({"id": id, "name": name, "items": items})).collect::<Vec<_>>() }),
    ))
}

/// Plans the given channels (all with `None`) and mirrors them into the built-in tuner at once,
/// so a change shows in the guide without a manual replan and tuner refresh. Planning problems
/// are logged, not returned: the change itself already happened.
async fn plan_and_mirror(st: &ApiState, only: Option<Vec<i64>>) {
    if let Err(e) = service::replan(st.catalog.pool(), only, Utc::now()).await {
        tracing::warn!("planning channels after a change: {e}");
    }
    if let Some(tv) = &st.livetv {
        tv.refresh_virtual().await;
    }
}

/// A channel of kind `ai` created without a template gets one from the model (the brief is required).
async fn create(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(mut n): Json<NewChannel>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let pool = st.catalog.pool();
    if n.kind.as_deref() == Some("ai") && n.template.is_none() {
        let brief = n.brief.clone().unwrap_or_default();
        let draft =
            aiops::draft_channel(pool, &llm(&st)?, &brief, n.classification.as_deref()).await?;
        n.classification = Some(draft.classification);
        n.template = serde_json::to_value(&draft.template).ok();
    }
    let c = store::create_channel(pool, n).await?;
    plan_and_mirror(&st, Some(vec![c.id])).await;
    let c = store::get_channel(pool, c.id).await?;
    Ok((
        StatusCode::CREATED,
        Json(serde_json::to_value(c).unwrap_or_default()),
    ))
}

async fn get_one(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        serde_json::to_value(store::get_channel(st.catalog.pool(), id).await?).unwrap_or_default(),
    ))
}

async fn update(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<i64>,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let map = b
        .as_object()
        .cloned()
        .ok_or_else(|| ApiError::bad_request("expected a JSON object"))?;
    let c = store::update_channel(st.catalog.pool(), id, &ChannelPatch(map)).await?;
    plan_and_mirror(&st, Some(vec![id])).await;
    let c = store::get_channel(st.catalog.pool(), c.id).await?;
    Ok(Json(serde_json::to_value(c).unwrap_or_default()))
}

async fn remove(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    store::delete_channel(st.catalog.pool(), id).await?;
    if let Some(tv) = &st.livetv {
        tv.refresh_virtual().await;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ScheduleQuery {
    from: Option<NaiveDate>,
    days: Option<i64>,
}

/// Planned days (stored ones as they are, others as a preview that is not saved).
async fn schedule(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<i64>,
    Query(q): Query<ScheduleQuery>,
) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let ch = store::get_channel(pool, id).await?;
    // nothing to air: no planning loop over days of gaps
    if ch.kind == "manual" && ch.is_empty() {
        return Ok(Json(
            json!({ "channelId": ch.id, "number": ch.number, "name": ch.name, "days": [], "empty": true, "emptyNote": "empty \u{2014} add content" }),
        ));
    }
    let settings = store::load_settings(pool).await;
    let from = q.from.unwrap_or_else(|| {
        settings
            .zone()
            .broadcast_day(Utc::now(), settings.day_start_time())
    });
    let days = q.days.unwrap_or(3).clamp(1, 14);
    let view = service::schedule_view(pool, &ch, from, days).await?;
    Ok(Json(
        json!({ "channelId": ch.id, "number": ch.number, "name": ch.name, "days": view }),
    ))
}

async fn replan_all(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let r = service::replan(st.catalog.pool(), None, Utc::now()).await?;
    if let Some(tv) = &st.livetv {
        tv.refresh_virtual().await;
    }
    Ok(Json(serde_json::to_value(r).unwrap_or_default()))
}

async fn replan_one(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Path(id): Path<i64>,
) -> Result<Json<Value>, ApiError> {
    store::get_channel(st.catalog.pool(), id).await?;
    let r = service::replan(st.catalog.pool(), Some(vec![id]), Utc::now()).await?;
    if let Some(tv) = &st.livetv {
        tv.refresh_virtual().await;
    }
    Ok(Json(serde_json::to_value(r).unwrap_or_default()))
}

async fn get_settings(State(st): State<ApiState>, _a: AdminAuthed) -> Json<Value> {
    Json(serde_json::to_value(store::load_settings(st.catalog.pool()).await).unwrap_or_default())
}

async fn put_settings(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let s: tachyon_channels::model::Settings =
        serde_json::from_value(b).map_err(|e| ApiError::bad_request(&format!("settings: {e}")))?;
    if tachyon_channels::model::parse_hm(&s.day_start).is_none()
        || tachyon_channels::model::parse_hm(&s.run_at).is_none()
    {
        return Err(ApiError::bad_request("dayStart and runAt are HH:MM"));
    }
    store::save_settings(st.catalog.pool(), &s).await?;
    Ok(Json(serde_json::to_value(s).unwrap_or_default()))
}

// ---- imports -------------------------------------------------------------------------------

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct TunarrBody {
    base_url: String,
    own_servers: Vec<String>,
    allow_friend_servers: bool,
}

/// `{"baseUrl": "http://host:8010", "ownServers": ["My Plex"], "allowFriendServers": false}`.
async fn import_tunarr_route(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    body: Option<Json<TunarrBody>>,
) -> Result<Json<Value>, ApiError> {
    let b = body.map(|j| j.0).unwrap_or_default();
    let api = HttpTunarr::new(&b.base_url);
    let opts = TunarrOptions {
        base_url: b.base_url,
        own_servers: b.own_servers,
        allow_friend_servers: b.allow_friend_servers,
        art: st.art.clone(),
    };
    let sum = import_tunarr(st.catalog.pool(), &api, &opts).await?;
    plan_and_mirror(&st, Some(sum.channel_ids.clone())).await;
    Ok(Json(serde_json::to_value(sum).unwrap_or_default()))
}

/// The body is the `channels.toml` text.
async fn import_syndicate_route(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    body: String,
) -> Result<Json<Value>, ApiError> {
    let sum = import_syndicate::import_syndicate(st.catalog.pool(), &body).await?;
    plan_and_mirror(&st, None).await;
    Ok(Json(serde_json::to_value(sum).unwrap_or_default()))
}

#[derive(Deserialize)]
struct ReportQuery {
    run: Option<i64>,
    source: Option<String>,
}

/// The latest import run's summary and report (`?run=` for an earlier one, `?source=tunarr|syndicate`).
/// Items are `matched`, `friend_server` (kept as remote references), `unmatched`, `warning`, `created`, `updated`, `skipped`.
#[allow(clippy::type_complexity)]
async fn import_report(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Query(q): Query<ReportQuery>,
) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let row: Option<(i64, String, chrono::DateTime<Utc>, Option<chrono::DateTime<Utc>>, Option<bool>, Value, Value)> = match (q.run, q.source) {
        (Some(id), _) => sqlx::query_as("SELECT id, source, started_at, finished_at, ok, summary, report FROM vchannel_import_runs WHERE id = $1").bind(id).fetch_optional(pool).await?,
        (None, Some(s)) => sqlx::query_as("SELECT id, source, started_at, finished_at, ok, summary, report FROM vchannel_import_runs WHERE source = $1 ORDER BY id DESC LIMIT 1").bind(s).fetch_optional(pool).await?,
        _ => sqlx::query_as("SELECT id, source, started_at, finished_at, ok, summary, report FROM vchannel_import_runs ORDER BY id DESC LIMIT 1").fetch_optional(pool).await?,
    };
    let (id, source, started, finished, ok, summary, report) =
        row.ok_or_else(|| ApiError::not_found("no import has run yet"))?;
    let items = report.as_array().cloned().unwrap_or_default();
    let by = |s: &str| {
        items
            .iter()
            .filter(|x| x["status"] == s)
            .cloned()
            .collect::<Vec<_>>()
    };
    Ok(Json(json!({
        "id": id, "source": source, "startedAt": started, "finishedAt": finished, "ok": ok, "summary": summary,
        "matched": by("matched"), "friendServer": by("friend_server"), "unmatched": by("unmatched"), "warnings": by("warning"),
        "channels": items.iter().filter(|x| ["created", "updated", "skipped"].contains(&x["status"].as_str().unwrap_or(""))).cloned().collect::<Vec<_>>(),
    })))
}

// ---- AI ------------------------------------------------------------------------------------

#[derive(Deserialize)]
struct AiChannelBody {
    brief: String,
    #[serde(default)]
    classification: Option<String>,
}

/// A draft template made from a brief, validated and repaired, with a planned day to look at.
/// Nothing is saved: post it to `/channels` (kind `ai`, with the brief and template) to keep it.
async fn ai_channel(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<AiChannelBody>,
) -> Result<Json<Value>, ApiError> {
    let draft = aiops::draft_channel(
        st.catalog.pool(),
        &llm(&st)?,
        &b.brief,
        b.classification.as_deref(),
    )
    .await?;
    Ok(Json(serde_json::to_value(draft).unwrap_or_default()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AiLineupBody {
    #[serde(default)]
    count: Option<usize>,
    #[serde(default)]
    first_number: Option<i32>,
}

/// Propose a lineup of channels for the library. Nothing is saved.
async fn ai_lineup(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<AiLineupBody>,
) -> Result<Json<Value>, ApiError> {
    let list = aiops::draft_lineup(
        st.catalog.pool(),
        &llm(&st)?,
        b.count.unwrap_or(8),
        b.first_number.unwrap_or(800),
    )
    .await?;
    Ok(Json(json!({ "items": list })))
}

async fn ai_audit(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    Ok(Json(
        json!({ "items": aiops::audit_log(st.catalog.pool(), 100).await? }),
    ))
}
