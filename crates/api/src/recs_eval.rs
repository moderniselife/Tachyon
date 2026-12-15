//! How good the recommendations are, measured on this server's own history: for each profile,
//! hide the last thing it started watching, rank as if it hadn't, and see where that title lands
//! (leave-last-out). Reported as hit@10, hit@30 and mean reciprocal rank, with and without each
//! newer signal, so a change to the ranking can be checked against what people actually watched
//! next. Admin › diagnostics (`GET /admin/recommendations/eval`); readable by the look-only
//! diagnostics account.
//!
//! Caveat: "also watched" is learned from everyone's history including the held-out title, so its
//! figure flatters it a little (one viewer of two or more needed to link two titles).

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::{json, Value};

use crate::admin::DiagAuthed;
use crate::discover::{rank, signal_inputs, signals_from, Universe, Watched};
use crate::error::ApiError;
use crate::{ApiState, ProfileId};

pub(crate) fn router() -> Router<ApiState> {
    Router::new().route("/admin/recommendations/eval", get(eval))
}

/// Where each held-out title ranked (1-based; None: not in the ranking at all).
#[derive(Debug, Default, Serialize, PartialEq)]
pub struct Score {
    pub profiles: usize,
    pub hit10: f32,
    pub hit30: f32,
    pub mrr: f32,
}

pub fn score(ranks: &[Option<usize>]) -> Score {
    let n = ranks.len();
    if n == 0 {
        return Score::default();
    }
    let hits = |k| ranks.iter().filter(|r| r.is_some_and(|r| r <= k)).count() as f32 / n as f32;
    Score {
        profiles: n,
        hit10: hits(10),
        hit30: hits(30),
        mrr: ranks
            .iter()
            .map(|r| r.map_or(0.0, |r| 1.0 / r as f32))
            .sum::<f32>()
            / n as f32,
    }
}

/// The last title a profile started (show or movie), if it has enough history before it to say
/// anything (three other titles).
pub fn held_out(watched: &[Watched]) -> Option<(i64, DateTime<Utc>)> {
    if watched.len() < 4 {
        return None;
    }
    watched
        .iter()
        .filter_map(|w| w.5.map(|at| (w.0, at)))
        .max_by_key(|&(id, at)| (at, id))
}

async fn eval(State(state): State<ApiState>, _a: DiagAuthed) -> Result<Json<Value>, ApiError> {
    let pool = state.catalog.pool();
    let u = crate::discover::universe(pool).await?;
    let plain = u.without_cowatch();
    let profiles: Vec<(i64, bool)> = sqlx::query_as("SELECT id, no_kids FROM profiles ORDER BY id")
        .fetch_all(pool)
        .await?;
    let (mut with_all, mut no_cowatch) = (vec![], vec![]);
    for (pid, no_kids) in profiles {
        let mut i = signal_inputs(pool, ProfileId(pid)).await?;
        let Some((hide, at)) = held_out(&i.watched) else {
            continue;
        };
        if u.get(hide).is_none() {
            continue;
        }
        // as things stood just before they started it
        i.watched
            .retain(|w| w.0 != hide && w.5.is_none_or(|t| t < at));
        i.marks.retain(|m| m.0 != hide);
        i.events.retain(|e| e.0 != hide);
        let mut sig = signals_from(i.taste, &i.marks, &i.watched, &i.events, at);
        sig.no_kids = no_kids;
        let pos = |u: &Universe| {
            rank(u, &sig, &|_| true, 7)
                .iter()
                .position(|s| s.id == hide)
                .map(|p| p + 1)
        };
        with_all.push(pos(&u));
        no_cowatch.push(pos(&plain));
    }
    Ok(Json(json!({
        "method": "leave-last-out: each profile's last started title, ranked from its history before it",
        "current": score(&with_all),
        "withoutAlsoWatched": score(&no_cowatch),
        "note": "time of day and impressions aren't replayed (they depend on the moment); 'also watched' includes the held-out viewing, so it reads a little high",
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn scores_add_up() {
        let s = score(&[Some(1), Some(12), None, Some(40)]);
        assert_eq!(s.profiles, 4);
        assert!((s.hit10 - 0.25).abs() < 1e-6);
        assert!((s.hit30 - 0.5).abs() < 1e-6);
        assert!((s.mrr - (1.0 + 1.0 / 12.0 + 1.0 / 40.0) / 4.0).abs() < 1e-6);
        assert_eq!(score(&[]), Score::default());
    }

    #[test]
    fn the_last_started_title_is_held_out_when_there_is_history() {
        let at = |d| Some(Utc.with_ymd_and_hms(2026, 12, d, 20, 0, 0).unwrap());
        let w = |id, d| (id, true, 1, 1, 0, at(d));
        assert_eq!(held_out(&[w(1, 1), w(2, 2), w(3, 3)]), None);
        assert_eq!(
            held_out(&[w(1, 1), w(2, 5), w(3, 3), w(4, 2)]).map(|h| h.0),
            Some(2)
        );
    }
}
