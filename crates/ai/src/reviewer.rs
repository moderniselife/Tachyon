//! The match assistant's bookkeeping: which titles it still has to look at, what it has
//! achieved so far, what it costs, and applying what it is sure of in the "To review" queue.
//! The loop that does the asking lives in the server (`ai_match`).

use serde_json::{json, Value};
use sqlx::Row;

use crate::config::Feature;
use crate::error::Result;
use crate::service::{month_key, AiService};

/// A title is asked about again after this long.
pub const ASK_AGAIN_DAYS: i64 = 30;

/// SQL (for titles aliased `alias`): films and shows TMDB found nothing for, in a library, that
/// nobody has settled by hand. No time condition: see [`still_to_ask`] and [`left_for_you`].
fn unmatched(alias: &str) -> String {
    format!(
        "{a}.kind IN ('movie', 'show') AND {a}.tmdb_id IS NULL AND {a}.playable
         AND {a}.metadata->>'tmdbMatched' = 'false' AND NOT ({a}.metadata ? 'matchReviewed')
         AND NOT ('tmdbId' = ANY({a}.locked_fields)) AND {lib}",
        a = alias,
        lib = tachyon_catalog::in_a_library(alias)
    )
}

/// The titles the assistant has not asked about yet (or not for a month).
pub fn still_to_ask(alias: &str) -> String {
    format!(
        "{} AND coalesce(({a}.metadata->>'aiMatchAt')::timestamptz, 'epoch') < now() - interval '{ASK_AGAIN_DAYS} days'",
        unmatched(alias),
        a = alias
    )
}

/// The titles it asked about lately and could not settle: they wait on the Needs a match list.
pub fn left_for_you(alias: &str) -> String {
    format!(
        "{} AND coalesce(({a}.metadata->>'aiMatchAt')::timestamptz, 'epoch') >= now() - interval '{ASK_AGAIN_DAYS} days'",
        unmatched(alias),
        a = alias
    )
}

/// A title to ask the model about, with what it needs to know.
pub struct AskTitle {
    pub id: i64,
    pub kind: String,
    pub name: String,
    pub year: Option<i32>,
    pub library: Option<String>,
    /// A few of its file paths (a show's episodes included).
    pub paths: Vec<String>,
}

impl AiService {
    /// The next `limit` titles to ask about: those with the most files first, since one fix there
    /// is worth the most. Titles in no library never come up.
    pub async fn next_titles(&self, limit: i64) -> Result<Vec<AskTitle>> {
        let rows = sqlx::query(&format!(
            "SELECT t.id, t.kind, t.name, t.year, l.name AS library,
                    ARRAY(SELECT f.path FROM files f WHERE f.state = 'available' AND f.title_id IN (
                            SELECT t.id UNION ALL SELECT e.id FROM titles s JOIN titles e ON e.parent_id = s.id WHERE s.parent_id = t.id)
                          ORDER BY f.path LIMIT 4) AS paths
             FROM titles t LEFT JOIN libraries l ON l.id = t.library_id
             WHERE {}
             ORDER BY (SELECT count(*) FROM files f WHERE f.title_id = t.id) DESC, t.id
             LIMIT $1",
            still_to_ask("t")
        ))
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| AskTitle {
                id: r.get("id"),
                kind: r.get("kind"),
                name: r.get("name"),
                year: r.get("year"),
                library: r.get("library"),
                paths: r.get("paths"),
            })
            .collect())
    }

    /// One title's outcome, remembered (a merged title is deleted, so it cannot be counted later).
    pub async fn note_matched(&self, matched: i64, merged: i64, proposals: i64) {
        let _ = sqlx::query(
            "UPDATE ai_match_progress SET matched = matched + $1, merged = merged + $2, proposals = proposals + $3 WHERE id = 1",
        )
        .bind(matched)
        .bind(merged)
        .bind(proposals)
        .execute(&self.pool)
        .await;
    }

    /// A pass ended: when, and what it did.
    pub async fn note_run(&self, result: &str) {
        let _ = sqlx::query(
            "UPDATE ai_match_progress SET last_run_at = now(), last_result = $1 WHERE id = 1",
        )
        .bind(result)
        .execute(&self.pool)
        .await;
    }

    /// The numbers behind "AI checked 1,200 of 4,300; matched 950; 250 need you".
    pub async fn reviewer_status(&self) -> Result<Value> {
        let s = self.settings();
        let row = sqlx::query(
            "SELECT matched, merged, proposals, since, last_run_at, last_result FROM ai_match_progress WHERE id = 1",
        )
        .fetch_one(&self.pool)
        .await?;
        let (matched, merged, proposals): (i64, i64, i64) =
            (row.get("matched"), row.get("merged"), row.get("proposals"));
        let remaining: i64 = sqlx::query_scalar(&format!(
            "SELECT count(*) FROM titles t WHERE {}",
            still_to_ask("t")
        ))
        .fetch_one(&self.pool)
        .await?;
        let need_you: i64 = sqlx::query_scalar(&format!(
            "SELECT count(*) FROM titles t WHERE {}",
            left_for_you("t")
        ))
        .fetch_one(&self.pool)
        .await?;
        let to_review: i64 =
            sqlx::query_scalar("SELECT count(*) FROM ai_proposals WHERE status = 'pending'")
                .fetch_one(&self.pool)
                .await?;
        let spent = self.spend_micro(&month_key()).await?;
        let capped = s
            .spend_cap_usd
            .is_some_and(|c| spent as f64 >= c * 1_000_000.0);
        let applied = matched + merged;
        let checked = applied + need_you;
        Ok(json!({
            "enabled": s.reviewer_enabled && s.feature_on(Feature::Organise),
            "threshold": s.reviewer_threshold,
            "checked": checked,
            "total": checked + remaining,
            "matched": applied,
            "needYou": need_you,
            "toReview": to_review,
            "proposalsApplied": proposals,
            "since": row.get::<chrono::DateTime<chrono::Utc>, _>("since"),
            "lastRunAt": row.get::<Option<chrono::DateTime<chrono::Utc>>, _>("last_run_at"),
            "lastResult": row.get::<Option<String>, _>("last_result"),
            "spendUsd": spent as f64 / 1_000_000.0,
            "capUsd": s.spend_cap_usd,
            "capReached": capped,
            "pace": self.pace(),
        }))
    }

    /// Accept the pending proposals the model was at least `threshold` sure of (not "leave it").
    /// Returns how many were applied.
    pub async fn apply_sure_proposals(&self, threshold: f64, limit: i64) -> Result<u64> {
        let ids: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM ai_proposals WHERE status = 'pending' AND confidence >= $1 AND proposal->>'action' IS DISTINCT FROM 'none'
             ORDER BY confidence DESC, id LIMIT $2",
        )
        .bind(threshold as f32)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        let mut applied = 0;
        for id in ids {
            match self.accept(id, None, true).await {
                Ok(_) => applied += 1,
                Err(e) => tracing::info!(proposal = id, "applying a sure proposal skipped: {e:?}"),
            }
        }
        Ok(applied)
    }
}
