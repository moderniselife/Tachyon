//! The database side of the AI channel features: load the library, call the model, keep the audit log.

use std::collections::HashSet;

use chrono::{Duration, Utc};
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::ai::*;
use crate::catalog;
use crate::model::*;
use crate::service::{preview_entries, GuideEntry};
use crate::store::*;

/// Write the prompts and answers of one AI action to the audit table.
pub async fn audit(
    pool: &PgPool,
    action: &str,
    channel_id: Option<i64>,
    exchanges: &[Exchange],
    ok: bool,
    error: Option<&str>,
) {
    for (i, e) in exchanges.iter().enumerate() {
        let last = i + 1 == exchanges.len();
        let err = e
            .error
            .clone()
            .or_else(|| if last { error.map(str::to_owned) } else { None });
        let _ = sqlx::query("INSERT INTO vchannel_ai_audit (action, channel_id, prompt, response, ok, error) VALUES ($1,$2,$3,$4,$5,$6)")
            .bind(action)
            .bind(channel_id)
            .bind(&e.prompt)
            .bind(&e.response)
            .bind(ok && err.is_none())
            .bind(err)
            .execute(pool)
            .await;
    }
}

pub async fn audit_log(pool: &PgPool, limit: i64) -> Result<Vec<Value>, sqlx::Error> {
    let rows: Vec<(i64, chrono::DateTime<Utc>, String, Option<i64>, String, Option<String>, bool, Option<String>)> =
        sqlx::query_as("SELECT id, at, action, channel_id, prompt, response, ok, error FROM vchannel_ai_audit ORDER BY id DESC LIMIT $1").bind(limit).fetch_all(pool).await?;
    Ok(rows.into_iter().map(|(id, at, action, channel_id, prompt, response, ok, error)| json!({"id": id, "at": at, "action": action, "channelId": channel_id, "prompt": prompt, "response": response, "ok": ok, "error": error})).collect())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftView {
    pub name: String,
    pub classification: String,
    pub template: Template,
    pub notes: Vec<String>,
    /// One planned day of the draft (not saved).
    pub preview: Vec<GuideEntry>,
}

/// Draft a channel from a brief and preview a day of it. Nothing is saved except the audit log.
pub async fn draft_channel(
    pool: &PgPool,
    llm: &dyn Llm,
    brief: &str,
    classification: Option<&str>,
) -> Result<DraftView, ChannelError> {
    if brief.trim().is_empty() {
        return Err(ChannelError::Invalid("a brief is required".into()));
    }
    let settings = load_settings(pool).await;
    let cat = catalog::load(pool, &settings).await?;
    if cat.shows.is_empty() && cat.movies.is_empty() {
        return Err(ChannelError::Invalid(
            "the library is empty: there is nothing to build a channel from".into(),
        ));
    }
    match generate_channel(llm, &cat, &settings, brief, classification).await {
        Ok(d) => {
            audit(pool, "ai.channel", None, &d.exchanges, true, None).await;
            let zone = settings.zone();
            let date =
                zone.broadcast_day(Utc::now(), settings.day_start_time()) + Duration::days(1);
            let plan = preview_template(&cat, &settings, &d.template, &d.classification, date)
                .map_err(ChannelError::Invalid)?;
            let preview = preview_entries(pool, &plan, zone).await?;
            Ok(DraftView {
                name: d.name,
                classification: d.classification,
                template: d.template,
                notes: d.notes,
                preview,
            })
        }
        Err(f) => {
            audit(
                pool,
                "ai.channel",
                None,
                &f.exchanges,
                false,
                Some(&f.message),
            )
            .await;
            Err(ChannelError::Invalid(f.message))
        }
    }
}

/// Propose a lineup of `n` channels. Numbers start at `first_number` and skip taken ones.
pub async fn draft_lineup(
    pool: &PgPool,
    llm: &dyn Llm,
    n: usize,
    first_number: i32,
) -> Result<Vec<Suggestion>, ChannelError> {
    let settings = load_settings(pool).await;
    let cat = catalog::load(pool, &settings).await?;
    if cat.shows.is_empty() && cat.movies.is_empty() {
        return Err(ChannelError::Invalid(
            "the library is empty: there is nothing to build channels from".into(),
        ));
    }
    let existing = list_channels(pool).await?;
    let taken: HashSet<i32> = existing.iter().map(|c| c.number).collect();
    let names: Vec<String> = existing.iter().map(|c| c.name.clone()).collect();
    match suggest_lineup(llm, &cat, &settings, n, &taken, first_number, &names).await {
        Ok((list, ex)) => {
            audit(pool, "ai.lineup", None, &ex, true, None).await;
            Ok(list)
        }
        Err(f) => {
            audit(
                pool,
                "ai.lineup",
                None,
                &f.exchanges,
                false,
                Some(&f.message),
            )
            .await;
            Err(ChannelError::Invalid(f.message))
        }
    }
}
