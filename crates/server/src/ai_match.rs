//! The AI match assistant: titles TMDB search found nothing for (odd release names, year-split
//! folders, translated titles) are shown to the configured language model with their file
//! paths. It suggests what the title really is; TMDB is searched with that; the model then picks
//! one of the real TMDB results (or none). Sure answers are applied: the title is matched, or
//! merged into the title that already is that film or show. Runs with AI organisation.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use sqlx::PgPool;
use tachyon_ai::{AiService, Feature};
use tachyon_metadata::tmdb::SearchHit;
use tachyon_metadata::Enricher;

use crate::admin_hooks::Tasks;

const EVERY: Duration = Duration::from_secs(20 * 60);
const BATCH: i64 = 40;
/// Applied at or above this confidence (the model's own, checked against TMDB's results).
const APPLY_AT: f64 = 0.85;

const GUESS_SYSTEM: &str = "You identify films and TV shows from messy media-library folder and file names. \
Answer with JSON only: {\"title\": string, \"year\": number|null, \"kind\": \"movie\"|\"show\", \"alternatives\": [string]}. \
title is the official English (or original) title to search TMDB with, without release tags, resolution, groups or season markers. \
year is the original release year (for a show, the year it first aired, not a season's year). alternatives are up to 3 other names it is known by.";

const PICK_SYSTEM: &str = "You decide which TMDB search result a media-library title is. \
Answer with JSON only: {\"tmdbId\": number|null, \"confidence\": number, \"reason\": string}. \
tmdbId must be one of the candidates' ids, or null if none fits. confidence is 0 to 1; use 0.9+ only when name, year and kind clearly agree with the files.";

pub fn spawn(ai: Arc<AiService>, enricher: Enricher, pool: PgPool, tasks: Arc<Tasks>) {
    tasks.register(
        "ai-match",
        "AI match assistant",
        "Shows titles TMDB found nothing for to the language model, searches TMDB with what it suggests, and applies the matches it is sure of. Runs while AI organisation is on.",
        "interval",
        Some(EVERY),
        false,
    );
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(300)).await;
        loop {
            if ai.feature_on(Feature::Organise) {
                tasks.start("ai-match");
                let r = match pass(&ai, &enricher, &pool).await {
                    Ok((looked, matched, merged)) => {
                        format!("looked at {looked}, matched {matched}, merged {merged}")
                    }
                    Err(e) => format!("stopped: {e}"),
                };
                tasks.finish("ai-match", r);
            }
            tokio::time::sleep(EVERY).await;
        }
    });
}

#[derive(sqlx::FromRow)]
struct Unmatched {
    id: i64,
    kind: String,
    name: String,
    year: Option<i32>,
    library: Option<String>,
    paths: Vec<String>,
}

async fn pass(
    ai: &AiService,
    e: &Enricher,
    pool: &PgPool,
) -> anyhow::Result<(usize, usize, usize)> {
    // Most files first: one fix there is worth the most. Each title is asked about once a month.
    let rows: Vec<Unmatched> = sqlx::query_as(&format!(
        "SELECT t.id, t.kind, t.name, t.year, l.name AS library,
                ARRAY(SELECT f.path FROM files f WHERE f.state = 'available' AND f.title_id IN (
                        SELECT t.id UNION ALL SELECT e.id FROM titles s JOIN titles e ON e.parent_id = s.id WHERE s.parent_id = t.id)
                      ORDER BY f.path LIMIT 4) AS paths
         FROM titles t LEFT JOIN libraries l ON l.id = t.library_id
         WHERE t.kind IN ('movie', 'show') AND t.tmdb_id IS NULL AND t.playable
           AND t.metadata->>'tmdbMatched' = 'false' AND NOT (t.metadata ? 'matchReviewed')
           AND NOT ('tmdbId' = ANY(t.locked_fields)) AND {}
           AND coalesce((t.metadata->>'aiMatchAt')::timestamptz, 'epoch') < now() - interval '30 days'
         ORDER BY (SELECT count(*) FROM files f WHERE f.title_id = t.id) DESC, t.id
         LIMIT $1",
        tachyon_catalog::in_a_library("t")
    ))
    .bind(BATCH)
    .fetch_all(pool)
    .await?;
    let (mut matched, mut merged) = (0, 0);
    let looked = rows.len();
    for t in rows {
        let outcome = match one(ai, e, pool, &t).await {
            Ok(o) => o,
            Err(err) => {
                let msg = err.to_string();
                // Out of budget, switched off, the model unreachable: stop the pass, try later.
                if msg.contains("budget")
                    || msg.contains("switched off")
                    || msg.contains("not set up")
                {
                    anyhow::bail!(msg);
                }
                tracing::info!(title = t.id, "AI match: {msg}");
                json!({ "error": msg })
            }
        };
        match outcome.get("applied").and_then(Value::as_str) {
            Some("matched") => matched += 1,
            Some("merged") => merged += 1,
            _ => {}
        }
        let mut note = outcome;
        note["at"] = json!(chrono::Utc::now().to_rfc3339());
        sqlx::query("UPDATE titles SET metadata = metadata || jsonb_build_object('aiMatchAt', now(), 'aiMatch', $2::jsonb) WHERE id = $1")
            .bind(t.id)
            .bind(&note)
            .execute(pool)
            .await
            .ok();
    }
    Ok((looked, matched, merged))
}

fn hit_json(h: &SearchHit) -> Value {
    json!({
        "id": h.id,
        "name": h.names().first().copied().unwrap_or(""),
        "originalName": h.original_title.as_deref().or(h.original_name.as_deref()),
        "year": h.year(),
        "overview": h.overview.as_deref().map(|o| o.chars().take(180).collect::<String>()),
    })
}

/// Asks about one title and applies a sure answer. Returns what happened, for the title's notes.
async fn one(ai: &AiService, e: &Enricher, pool: &PgPool, t: &Unmatched) -> anyhow::Result<Value> {
    let user = json!({ "libraryTitle": t.name, "year": t.year, "kind": t.kind, "library": t.library, "files": t.paths }).to_string();
    let guess = ai
        .complete_json(Feature::Organise, GUESS_SYSTEM, &user, 1024, 2, |v| {
            let title = v
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("title is missing")?;
            Ok((
                title.to_owned(),
                v.get("year").and_then(Value::as_i64).map(|y| y as i32),
                v.get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                v.get("alternatives")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .take(3)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default(),
            ))
        })
        .await?;
    let (title, year, kind, alts) = guess;
    // The library decides movie or show; the model's kind only matters when it agrees.
    let is_show = t.kind == "show";
    if !kind.is_empty() && (kind == "show") != is_show {
        return Ok(
            json!({ "guess": title, "skipped": format!("the model thinks it is a {kind}") }),
        );
    }
    let tmdb = e.tmdb();
    let mut hits: Vec<SearchHit> = Vec::new();
    for q in std::iter::once(&title).chain(alts.iter()) {
        for y in [year, None] {
            let found = if is_show {
                tmdb.search_tv(q, y).await
            } else {
                tmdb.search_movie(q, y).await
            }
            .unwrap_or_default();
            for h in found.into_iter().take(5) {
                if !hits.iter().any(|x| x.id == h.id) {
                    hits.push(h);
                }
            }
            if hits.len() >= 8 {
                break;
            }
        }
    }
    hits.truncate(8);
    if hits.is_empty() {
        return Ok(json!({ "guess": title, "skipped": "TMDB has nothing under that name" }));
    }
    let cands: Vec<Value> = hits.iter().map(hit_json).collect();
    let ids: Vec<i64> = hits.iter().map(|h| h.id).collect();
    let user = json!({ "libraryTitle": t.name, "year": t.year, "kind": t.kind, "files": t.paths, "candidates": cands }).to_string();
    let (pick, confidence, reason) = ai
        .complete_json(Feature::Organise, PICK_SYSTEM, &user, 1024, 2, |v| {
            let id = v.get("tmdbId").and_then(Value::as_i64);
            if let Some(id) = id {
                if !ids.contains(&id) {
                    return Err(format!("{id} is not one of the candidates"));
                }
            }
            let c = v
                .get("confidence")
                .and_then(Value::as_f64)
                .ok_or("confidence is missing")?;
            Ok((
                id,
                c.clamp(0.0, 1.0),
                v.get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .chars()
                    .take(300)
                    .collect::<String>(),
            ))
        })
        .await?;
    let mut note = json!({ "guess": title, "tmdbId": pick, "confidence": confidence, "reason": reason, "model": ai.settings().llm.model });
    let Some(tmdb_id) = pick.filter(|_| confidence >= APPLY_AT) else {
        return Ok(note);
    };
    // Already another title's match: this is that film or show.
    let owner: Option<i64> = sqlx::query_scalar(
        "SELECT o.id FROM titles o JOIN titles t ON t.id = $1 WHERE o.kind = t.kind AND o.tmdb_id = $2 AND o.id <> t.id AND (t.library_id IS NULL OR o.library_id IS NOT DISTINCT FROM t.library_id) LIMIT 1",
    )
    .bind(t.id)
    .bind(tmdb_id)
    .fetch_optional(pool)
    .await?;
    if let Some(into) = owner {
        let mut tx = pool.begin().await?;
        tachyon_catalog::merge_titles(&mut tx, t.id, into).await?;
        tx.commit().await?;
        tracing::info!(
            title = t.id,
            into,
            "AI match: \"{}\" is the same as title {into}; merged",
            t.name
        );
        note["applied"] = json!("merged");
        return Ok(note);
    }
    e.rematch(t.id, tmdb_id).await?;
    sqlx::query("UPDATE titles SET metadata = metadata || jsonb_build_object('matchSource', 'ai', 'matchConfidence', $2::float8) WHERE id = $1")
        .bind(t.id)
        .bind(confidence)
        .execute(pool)
        .await?;
    tracing::info!(
        title = t.id,
        tmdb_id,
        confidence,
        "AI match: \"{}\" matched",
        t.name
    );
    note["applied"] = json!("matched");
    Ok(note)
}
