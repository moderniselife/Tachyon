//! The AI match assistant: titles TMDB search found nothing for (odd release names, year-split
//! folders, translated titles) are shown to the configured language model with their file
//! paths. It suggests what the title really is; TMDB is searched with that; the model then picks
//! one of the real TMDB results (or none). Sure answers are applied: the title is matched, or
//! merged into the title that already is that film or show. Runs with AI organisation.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;

use serde_json::{json, Value};
use sqlx::PgPool;
use tachyon_ai::reviewer::AskTitle;
use tachyon_ai::{AiError, AiService, Feature};
use tachyon_metadata::tmdb::SearchHit;
use tachyon_metadata::Enricher;

use crate::admin_hooks::Tasks;

/// Titles taken from the database at a time; they are worked through side by side, as many at
/// once as the model's pacing allows.
const BATCH: i64 = 48;
/// The first pass starts this long after the server does (not after the last pass: a restart
/// must not push it back).
const START_AFTER: Duration = Duration::from_secs(30);
/// Nothing to do, or switched off: look again after this.
const IDLE: Duration = Duration::from_secs(10 * 60);
/// The monthly spending cap is used up: look again after this (the month may have turned).
const CAPPED: Duration = Duration::from_secs(15 * 60);
/// The provider or network failed: try again after this.
const RETRY: Duration = Duration::from_secs(5 * 60);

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
        "Works through titles TMDB found nothing for and the To review list, all the time and as fast as the model's rate limits allow: shows each title to the language model, searches TMDB with what it suggests and applies the matches it is sure of. Stops for the month when the spending cap is used up. Runs while AI organisation is on.",
        "continuous",
        None,
        false,
    );
    tokio::spawn(async move {
        tokio::time::sleep(START_AFTER).await;
        loop {
            let s = ai.settings();
            let wait = if !(s.reviewer_enabled && ai.feature_on(Feature::Organise)) {
                IDLE
            } else {
                tasks.start("ai-match");
                let c = cycle(&ai, &enricher, &pool).await;
                let text = c.text();
                ai.note_run(&text).await;
                tasks.finish("ai-match", text);
                c.wait()
            };
            tasks.schedule_at(
                "ai-match",
                chrono::Utc::now() + chrono::Duration::from_std(wait).unwrap_or_default(),
            );
            tokio::time::sleep(wait).await;
        }
    });
}

#[derive(Default)]
struct Cycle {
    looked: usize,
    matched: usize,
    merged: usize,
    unsure: usize,
    retry_later: usize,
    files: usize,
    proposals: u64,
    /// Why it stopped early, and whether that is the spending cap.
    stopped: Option<(String, bool)>,
}

impl Cycle {
    fn text(&self) -> String {
        let mut t = format!(
            "looked at {}, matched {}, merged {}, {} left for you",
            self.looked, self.matched, self.merged, self.unsure
        );
        if self.files > 0 {
            t += &format!(", reviewed {} files", self.files);
        }
        if self.proposals > 0 {
            t += &format!(", applied {} proposals", self.proposals);
        }
        if self.retry_later > 0 {
            t += &format!(", {} to retry", self.retry_later);
        }
        if let Some((why, _)) = &self.stopped {
            t += &format!("; stopped: {why}");
        }
        t
    }

    /// How long to wait before the next pass.
    fn wait(&self) -> Duration {
        match &self.stopped {
            Some((_, true)) => CAPPED,
            Some(_) => RETRY,
            None if self.looked == 0 && self.files == 0 => IDLE,
            None if self.looked > 0 && self.retry_later >= self.looked => RETRY,
            None => Duration::from_secs(2),
        }
    }
}

/// One round: apply what the To review list already holds, then ask about the next batch of
/// titles (side by side, at the pace the model allows) and about a batch of unmatched files.
async fn cycle(ai: &Arc<AiService>, e: &Enricher, pool: &PgPool) -> Cycle {
    let mut c = Cycle::default();
    let s = ai.settings();
    // Proposals already waiting need no model call: apply the sure ones even when the cap is used up.
    match ai.apply_sure_proposals(s.reviewer_threshold, 500).await {
        Ok(n) => c.proposals += n,
        Err(err) => tracing::warn!("AI reviewer: applying proposals failed: {err}"),
    }
    let rows = match ai.next_titles(BATCH).await {
        Ok(r) => r,
        Err(err) => {
            c.stopped = Some((err.to_string(), false));
            return c;
        }
    };
    let apply_lock = tokio::sync::Mutex::new(());
    let stop = AtomicBool::new(false);
    let mut results = futures::stream::iter(rows)
        .map(|t| {
            let (stop, apply_lock) = (&stop, &apply_lock);
            async move {
                if stop.load(Ordering::Relaxed) {
                    return Item::Skipped;
                }
                let outcome = match one(ai, e, pool, apply_lock, &t).await {
                    Ok(o) => o,
                    Err(err) => {
                        if let Some(ae) = err.downcast_ref::<AiError>() {
                            if ae.is_stop() {
                                stop.store(true, Ordering::Relaxed);
                                let cap = matches!(ae, AiError::SpendCap(_));
                                return Item::Stopped(ae.to_string(), cap);
                            }
                            // The provider or the network failed: ask again next round, not next month.
                            if ae.is_transient() {
                                tracing::info!(title = t.id, "AI match: {ae}");
                                return Item::Retry;
                            }
                        }
                        let msg = err.to_string();
                        tracing::info!(title = t.id, "AI match: {msg}");
                        json!({ "error": msg })
                    }
                };
                let applied = outcome
                    .get("applied")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                let mut note = outcome;
                note["at"] = json!(chrono::Utc::now().to_rfc3339());
                // a merged title is gone: only a surviving one keeps its note
                sqlx::query("UPDATE titles SET metadata = metadata || jsonb_build_object('aiMatchAt', now(), 'aiMatch', $2::jsonb) WHERE id = $1")
                    .bind(t.id)
                    .bind(&note)
                    .execute(pool)
                    .await
                    .ok();
                Item::Done(applied)
            }
        })
        .buffer_unordered(tachyon_ai::pacer::MAX_PARALLEL);
    while let Some(item) = results.next().await {
        match item {
            Item::Done(applied) => {
                c.looked += 1;
                match applied.as_deref() {
                    Some("matched") => c.matched += 1,
                    Some("merged") => c.merged += 1,
                    _ => c.unsure += 1,
                }
            }
            Item::Retry => {
                c.looked += 1;
                c.retry_later += 1;
            }
            Item::Stopped(why, cap) => {
                c.stopped.get_or_insert((why, cap));
            }
            Item::Skipped => {}
        }
    }
    drop(results);
    ai.note_matched(c.matched as i64, c.merged as i64, 0).await;
    // Unmatched and mis-filed files get proposals; the sure ones are applied just below.
    if c.stopped.is_none() {
        match ai.scan(50).await {
            Ok(v) => {
                c.files = v["reviewed"].as_u64().unwrap_or(0) as usize;
                if let Some(why) = v["stopped"].as_str() {
                    c.stopped = Some((why.to_owned(), why.contains("cap")));
                }
            }
            // another scan (the admin's button) is running: it will do the same work
            Err(AiError::Other(_)) => {}
            Err(err) if err.is_stop() => {
                c.stopped = Some((err.to_string(), matches!(err, AiError::SpendCap(_))));
            }
            Err(err) => tracing::warn!("AI reviewer: reviewing files failed: {err}"),
        }
        match ai.apply_sure_proposals(s.reviewer_threshold, 500).await {
            Ok(n) => {
                c.proposals += n;
                ai.note_matched(0, 0, n as i64).await;
            }
            Err(err) => tracing::warn!("AI reviewer: applying proposals failed: {err}"),
        }
    }
    c
}

enum Item {
    Done(Option<String>),
    Retry,
    Stopped(String, bool),
    Skipped,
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
async fn one(
    ai: &AiService,
    e: &Enricher,
    pool: &PgPool,
    apply_lock: &tokio::sync::Mutex<()>,
    t: &AskTitle,
) -> anyhow::Result<Value> {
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
    let Some(tmdb_id) = pick.filter(|_| confidence >= ai.settings().reviewer_threshold) else {
        return Ok(note);
    };
    // One title is applied at a time: two of a batch may be the same film, and the second then
    // finds the first as its owner and merges into it.
    let _applying = apply_lock.lock().await;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_pass_waits_as_long_as_it_has_to() {
        let busy = Cycle {
            looked: 40,
            matched: 30,
            ..Default::default()
        };
        assert_eq!(busy.wait(), Duration::from_secs(2), "more to do: carry on");
        assert_eq!(Cycle::default().wait(), IDLE, "nothing to do");
        let capped = Cycle {
            looked: 3,
            stopped: Some(("cap".into(), true)),
            ..Default::default()
        };
        assert_eq!(capped.wait(), CAPPED);
        let down = Cycle {
            looked: 3,
            stopped: Some(("provider".into(), false)),
            ..Default::default()
        };
        assert_eq!(down.wait(), RETRY);
        let all_failed = Cycle {
            looked: 5,
            retry_later: 5,
            ..Default::default()
        };
        assert_eq!(
            all_failed.wait(),
            RETRY,
            "do not hammer a provider that is failing"
        );
    }

    #[test]
    fn the_task_line_says_what_happened() {
        let c = Cycle {
            looked: 10,
            matched: 6,
            merged: 1,
            unsure: 3,
            files: 4,
            proposals: 2,
            retry_later: 1,
            stopped: Some(("the monthly spending cap of $10.00 is used up".into(), true)),
        };
        assert_eq!(
            c.text(),
            "looked at 10, matched 6, merged 1, 3 left for you, reviewed 4 files, applied 2 proposals, 1 to retry; stopped: the monthly spending cap of $10.00 is used up"
        );
    }
}
