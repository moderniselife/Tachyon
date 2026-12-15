//! What a profile was shown and what it did with it: the apps report every title card that was at
//! least half on screen (how long, how long it held focus or the mouse, where it sat, whether it
//! was opened), in batches. The server keeps one running total per profile and title, and ranking
//! learns from it (see `discover::Exposure`): shown again and again but never opened sinks, a long
//! look counts as interest. Position matters: a card at the far end of a row is seen less often
//! than the first one, so it counts for less (the examination model of position bias).

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;

use crate::error::ApiError;
use crate::{ApiState, Authed};

/// A card on screen for less than this wasn't really seen (scrolled past).
const SEEN_MS: i64 = 1000;
/// At most this many cards in one report.
const MAX_ITEMS: usize = 300;
/// Exposure fades with this time constant (seconds): about three weeks.
pub const FADE_SECS: f64 = 21.0 * 86_400.0;

pub(crate) fn router() -> Router<ApiState> {
    Router::new().route("/events/impressions", post(report))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    title_id: String,
    #[serde(default)]
    slot: u32,
    #[serde(default)]
    visible_ms: i64,
    #[serde(default)]
    focus_ms: i64,
    #[serde(default)]
    opened: bool,
}

#[derive(Deserialize)]
struct Report {
    items: Vec<Item>,
}

/// How much one showing counts, by where it sat in its row: the first fully, then less
/// (1 / log2(position + 2): 1, 0.63, 0.5, 0.43, …).
pub fn position_weight(slot: u32) -> f32 {
    1.0 / ((slot as f32) + 2.0).log2()
}

async fn report(
    State(state): State<ApiState>,
    a: Authed,
    Json(r): Json<Report>,
) -> Result<StatusCode, ApiError> {
    if r.items.len() > MAX_ITEMS {
        return Err(ApiError::bad_request("too many items in one report"));
    }
    let pool = state.catalog.pool();
    for it in r.items {
        let Ok(title) = it.title_id.trim().parse::<i64>() else {
            continue;
        };
        let visible = it.visible_ms.clamp(0, 60_000);
        let focus = it.focus_ms.clamp(0, 60_000);
        let seen = visible >= SEEN_MS;
        if !seen && focus == 0 && !it.opened {
            continue;
        }
        let w = if seen {
            position_weight(it.slot.min(60))
        } else {
            0.0
        };
        // only shows and films the profile may open (anything else is ignored, not an error)
        sqlx::query(
            "INSERT INTO title_impressions AS ti (profile_id, title_id, exposure, shown, visible_ms, focus_ms, opened, last_shown, last_opened)
             SELECT $1, t.id, $3, $4, $5, $6, $7, now(), CASE WHEN $7 > 0 THEN now() END
               FROM titles t WHERE t.id = $2 AND t.kind IN ('movie', 'show')
             ON CONFLICT (profile_id, title_id) DO UPDATE SET
               exposure = ti.exposure * exp(-extract(epoch FROM now() - ti.last_shown) / $8) + EXCLUDED.exposure,
               shown = ti.shown + EXCLUDED.shown,
               visible_ms = ti.visible_ms + EXCLUDED.visible_ms,
               focus_ms = ti.focus_ms + EXCLUDED.focus_ms,
               opened = ti.opened + EXCLUDED.opened,
               last_shown = CASE WHEN EXCLUDED.shown > 0 THEN now() ELSE ti.last_shown END,
               last_opened = COALESCE(EXCLUDED.last_opened, ti.last_opened)",
        )
        .bind(a.profile.0)
        .bind(title)
        .bind(w)
        .bind(i32::from(seen))
        .bind(visible)
        .bind(focus)
        .bind(i32::from(it.opened))
        .bind(FADE_SECS)
        .execute(pool)
        .await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::position_weight;

    #[test]
    fn further_along_a_row_counts_less() {
        assert!((position_weight(0) - 1.0).abs() < 1e-6);
        assert!(position_weight(1) < position_weight(0));
        assert!(position_weight(6) < 0.4 && position_weight(6) > 0.3);
    }
}
