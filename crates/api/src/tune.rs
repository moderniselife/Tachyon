//! "Tune your recommendations": films and shows to rate one at a time, and the occasional
//! prompt on Home asking for it. Ratings are the ones recommendations already read (the heart and
//! the 1-10 ratings), so they count on the next Home load.

use std::collections::{HashMap, HashSet, VecDeque};

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use tachyon_catalog::ProfileId;

use crate::discover::{self, allowed_fn, Item, Signals};
use crate::dto::TitleCard;
use crate::queries::Q;
use crate::{parse_id, ApiError, ApiState, Authed};

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/taste/next", get(next))
        .route("/taste/rate", post(rate))
        .route("/taste/prompt", get(prompt).post(set_prompt))
}

/// One title to ask about.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TuneCard {
    #[serde(flatten)]
    card: TitleCard,
    overview: Option<String>,
    runtime_min: Option<i64>,
    rating: Option<f64>,
    /// YouTube video id of its trailer.
    trailer_key: Option<String>,
}

#[derive(Debug, Serialize)]
struct Next {
    items: Vec<TuneCard>,
}

#[derive(Debug, Deserialize)]
struct NextQuery {
    count: Option<usize>,
}

/// What the profile has told us about each genre: (for, against).
fn evidence(sig: &Signals, genres_of: impl Fn(i64) -> u32) -> [(f32, f32); 32] {
    let mut e = [(0f32, 0f32); 32];
    for (g, slot) in e.iter_mut().enumerate() {
        if sig.love_genres & (1 << g) != 0 {
            slot.0 += 3.0;
        }
        if sig.avoid_genres & (1 << g) != 0 {
            slot.1 += 3.0;
        }
    }
    for &(id, w) in &sig.seeds {
        let bits = genres_of(id);
        for (g, slot) in e.iter_mut().enumerate() {
            if bits & (1 << g) != 0 {
                if w > 0.0 {
                    slot.0 += w;
                } else {
                    slot.1 -= w;
                }
            }
        }
    }
    e
}

fn popularity(it: &Item) -> f32 {
    (it.refs as f32).ln_1p() * 2.0 + it.watchers as f32 * 3.0 + it.rating.unwrap_or(5.0) * 0.3
}

/// The order to ask in: titles we're least sure about, popular ones from genres the profile has
/// said nothing about, and every fifth one from a genre it avoids, to check that's still so.
fn order(mut items: Vec<&Item>, sig: &Signals, e: &[(f32, f32); 32]) -> Vec<i64> {
    items.sort_by(|a, b| {
        popularity(b)
            .total_cmp(&popularity(a))
            .then(a.id.cmp(&b.id))
    });
    let (mut unsure, mut fresh, mut avoided) = (Vec::new(), VecDeque::new(), VecDeque::new());
    for it in items {
        let genres: Vec<usize> = (0..32).filter(|g| it.genres & (1 << g) != 0).collect();
        if it.genres & sig.avoid_genres != 0 {
            avoided.push_back(it.id);
        } else if genres.iter().any(|&g| e[g] == (0.0, 0.0)) || genres.is_empty() {
            fresh.push_back(it.id);
        } else {
            // 0 = the profile is of two minds about it, 1 = sure either way
            let lean: f32 = genres
                .iter()
                .map(|&g| (e[g].0 - e[g].1) / (e[g].0 + e[g].1 + 3.0))
                .sum::<f32>()
                / genres.len() as f32;
            unsure.push((lean.abs(), it.id));
        }
    }
    // stable: equally unsure titles stay most popular first
    unsure.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut unsure: VecDeque<i64> = unsure.into_iter().map(|u| u.1).collect();
    let mut out = Vec::new();
    let mut turn = 0;
    while !(unsure.is_empty() && fresh.is_empty() && avoided.is_empty()) {
        let next = match turn % 5 {
            4 => avoided.pop_front().or_else(|| unsure.pop_front()),
            1 | 3 => fresh.pop_front().or_else(|| unsure.pop_front()),
            _ => unsure.pop_front().or_else(|| fresh.pop_front()),
        };
        out.extend(
            next.or_else(|| fresh.pop_front())
                .or_else(|| avoided.pop_front()),
        );
        turn += 1;
    }
    out
}

/// No two from one franchise in a row (those that would be wait for something else).
fn space_out(ordered: Vec<(i64, String)>, count: usize) -> Vec<i64> {
    let mut rest: VecDeque<(i64, String)> = ordered.into();
    let mut out: Vec<i64> = Vec::new();
    let mut last = String::new();
    while out.len() < count {
        let Some(at) = rest.iter().position(|(_, f)| *f != last) else {
            break;
        };
        let Some((id, f)) = rest.remove(at) else {
            break;
        };
        out.push(id);
        last = f;
    }
    out
}

/// Everything not to ask about: watched (here or elsewhere), rated, hearted, dismissed, or
/// already answered.
async fn settled(q: &Q<'_>, profile: ProfileId, sig: &Signals) -> Result<HashSet<i64>, ApiError> {
    let mut out: HashSet<i64> = sqlx::query_scalar::<_, Option<i64>>(
        "WITH seen AS (
             SELECT title_id FROM watch_state WHERE profile_id = $1 AND (played OR position_ms > 0)
             UNION SELECT title_id FROM user_favorites WHERE profile_id = $1
             UNION SELECT title_id FROM user_ratings WHERE profile_id = $1
             UNION SELECT title_id FROM taste_answers
                    WHERE profile_id = $1 AND (answer = 'unseen' OR at > now() - interval '30 days'))
         SELECT CASE t.kind WHEN 'episode' THEN se.parent_id WHEN 'season' THEN t.parent_id ELSE t.id END
           FROM seen m JOIN titles t ON t.id = m.title_id
           LEFT JOIN titles se ON t.kind = 'episode' AND se.id = t.parent_id",
    )
    .bind(profile.0)
    .fetch_all(q.pool)
    .await?
    .into_iter()
    .flatten()
    .collect();
    out.extend(&sig.exclude);
    Ok(out)
}

async fn pick(q: &Q<'_>, profile: ProfileId, count: usize) -> Result<Vec<i64>, ApiError> {
    let sig = discover::signals(q.pool, profile).await?;
    let u = discover::universe(q.pool).await?;
    let done = settled(q, profile, &sig).await?;
    let ok = allowed_fn(q);
    let items: Vec<&Item> = u
        .items
        .iter()
        .filter(|it| {
            ok(it)
                && !done.contains(&it.id)
                && !it
                    .tmdb
                    .is_some_and(|t| sig.outside_seen.contains(&(it.show, t)))
                && !(sig.no_kids && discover::for_children(it))
        })
        .collect();
    let e = evidence(&sig, |id| u.get(id).map_or(0, |it| it.genres));
    let mut ids = order(items, &sig, &e);
    // enough spare for hidden ones and franchise spacing
    ids.truncate(count * 5);
    let ids = q.visible(ids).await?;
    let franchise: HashMap<i64, String> = sqlx::query_as::<_, (i64, String)>(
        "SELECT id, coalesce(metadata->'collection'->>'id', lower(split_part(name, ':', 1)))
           FROM titles WHERE id = ANY($1)",
    )
    .bind(&ids)
    .fetch_all(q.pool)
    .await?
    .into_iter()
    .collect();
    let ordered = ids
        .into_iter()
        .filter_map(|id| franchise.get(&id).map(|f| (id, f.clone())))
        .collect();
    Ok(space_out(ordered, count))
}

async fn next(
    State(state): State<ApiState>,
    a: Authed,
    Query(nq): Query<NextQuery>,
) -> Result<Json<Next>, ApiError> {
    let q = state.qa(&a).await?;
    let ids = pick(&q, a.profile, nq.count.unwrap_or(10).clamp(1, 30)).await?;
    type Row = (
        i64,
        Option<String>,
        Option<i64>,
        Option<f64>,
        Option<String>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, nullif(overview, ''),
                CASE WHEN jsonb_typeof(metadata->'runtimeMs') = 'number'
                     THEN ((metadata->>'runtimeMs')::float8 / 60000)::bigint END,
                CASE WHEN jsonb_typeof(metadata->'rating') = 'number'
                     THEN (metadata->>'rating')::float8 END,
                metadata->'videos'->0->>'key'
           FROM titles WHERE id = ANY($1)",
    )
    .bind(&ids)
    .fetch_all(q.pool)
    .await?;
    let mut rows: HashMap<i64, Row> = rows.into_iter().map(|r| (r.0, r)).collect();
    let items = q
        .title_cards(&ids, a.profile)
        .await?
        .into_iter()
        .filter_map(|card| {
            let r = rows.remove(&card.id.parse().ok()?)?;
            Some(TuneCard {
                card,
                overview: r.1,
                runtime_min: r.2,
                rating: r.3,
                trailer_key: r.4,
            })
        })
        .collect();
    Ok(Json(Next { items }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RateBody {
    title_id: String,
    /// love, like, dislike, unseen or skip.
    rating: String,
}

async fn rate(
    State(state): State<ApiState>,
    a: Authed,
    Json(body): Json<RateBody>,
) -> Result<StatusCode, ApiError> {
    let id = parse_id(&body.title_id)?;
    state.qa(&a).await?.check_title(id).await?;
    let pool = state.catalog.pool();
    let (profile, title) = (a.profile.0, id.0);
    let mut tx = pool.begin().await?;
    match body.rating.as_str() {
        // the heart; "like" and "not for me" are an 8 and a 2 out of 10
        "love" | "like" | "dislike" => {
            let love = body.rating == "love";
            let sql = if love {
                "INSERT INTO user_favorites (profile_id, title_id) VALUES ($1, $2) ON CONFLICT DO NOTHING"
            } else {
                "DELETE FROM user_favorites WHERE profile_id = $1 AND title_id = $2"
            };
            sqlx::query(sql)
                .bind(profile)
                .bind(title)
                .execute(&mut *tx)
                .await?;
            if love {
                sqlx::query("DELETE FROM user_ratings WHERE profile_id = $1 AND title_id = $2")
                    .bind(profile)
                    .bind(title)
                    .execute(&mut *tx)
                    .await?;
            } else {
                sqlx::query(
                    "INSERT INTO user_ratings (profile_id, title_id, rating) VALUES ($1, $2, $3)
                     ON CONFLICT (profile_id, title_id) DO UPDATE SET rating = $3, rated_at = now()",
                )
                .bind(profile)
                .bind(title)
                .bind(if body.rating == "like" { 8i16 } else { 2 })
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query("DELETE FROM taste_answers WHERE profile_id = $1 AND title_id = $2")
                .bind(profile)
                .bind(title)
                .execute(&mut *tx)
                .await?;
        }
        "unseen" | "skip" => {
            sqlx::query(
                "INSERT INTO taste_answers (profile_id, title_id, answer) VALUES ($1, $2, $3)
                 ON CONFLICT (profile_id, title_id) DO UPDATE SET answer = $3, at = now()",
            )
            .bind(profile)
            .bind(title)
            .bind(&body.rating)
            .execute(&mut *tx)
            .await?;
        }
        _ => {
            return Err(ApiError::bad_request(
                "rating must be love, like, dislike, unseen or skip",
            ))
        }
    }
    tx.commit().await?;
    // "Haven't seen it" is mild interest, as opening its page is; nothing is marked watched.
    if body.rating == "unseen" {
        discover::record(pool, a.profile, title, "view", Some("tune")).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// A new profile isn't asked on its first day.
const PROFILE_AGE: Duration = Duration::days(1);
/// Never more often than this.
const PROMPT_GAP: Duration = Duration::days(14);
/// How long it usually waits, when nothing suggests the picks are off.
const PROMPT_USUAL: Duration = Duration::days(42);

/// Whether to ask now. `unhappy`: since the last ask the profile marked something "Not
/// interested" or gave up on several titles early.
fn due(
    now: DateTime<Utc>,
    created: DateTime<Utc>,
    asked: Option<DateTime<Utc>>,
    unhappy: bool,
) -> bool {
    if now - created < PROFILE_AGE {
        return false;
    }
    match asked {
        None => true,
        Some(at) => now - at >= PROMPT_USUAL || (unhappy && now - at >= PROMPT_GAP),
    }
}

#[derive(Debug, Serialize)]
struct Prompt {
    show: bool,
}

async fn prompt(State(state): State<ApiState>, a: Authed) -> Result<Json<Prompt>, ApiError> {
    let no = Json(Prompt { show: false });
    let q = state.qa(&a).await?;
    // a kids' profile, or a look-only account (it couldn't save an answer)
    let perms = crate::admin_queries::permissions_of(q.pool, a.user).await?;
    if q.max_age.is_some_and(|m| m < 15) || perms.is_some_and(|p| crate::admin::is_read_only(&p)) {
        return Ok(no);
    }
    let Some((created, asked, never)) =
        sqlx::query_as::<_, (DateTime<Utc>, Option<DateTime<Utc>>, Option<bool>)>(
            "SELECT p.created_at, t.tune_prompt_at, t.tune_prompt_never
           FROM profiles p LEFT JOIN taste_profiles t ON t.profile_id = p.id WHERE p.id = $1",
        )
        .bind(a.profile.0)
        .fetch_optional(q.pool)
        .await?
    else {
        return Ok(no);
    };
    if never == Some(true) {
        return Ok(no);
    }
    // "Not interested", or three things dropped in their first ten minutes (and left a day)
    let unhappy: bool = match asked {
        Some(at) => {
            sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM title_events WHERE profile_id = $1 AND kind = 'dismiss' AND at > $2)
                     OR (SELECT count(*) FROM watch_state WHERE profile_id = $1 AND NOT played
                           AND position_ms BETWEEN 1 AND 600000 AND last_played > $2
                           AND last_played < now() - interval '1 day') >= 3",
            )
            .bind(a.profile.0)
            .bind(at)
            .fetch_one(q.pool)
            .await?
        }
        None => false,
    };
    let show =
        due(Utc::now(), created, asked, unhappy) && !pick(&q, a.profile, 1).await?.is_empty();
    Ok(Json(Prompt { show }))
}

#[derive(Debug, Deserialize)]
struct PromptBody {
    /// shown (the card was put in front of them) or never ("Don't ask again").
    action: String,
}

async fn set_prompt(
    State(state): State<ApiState>,
    a: Authed,
    Json(body): Json<PromptBody>,
) -> Result<StatusCode, ApiError> {
    let sql = match body.action.as_str() {
        "shown" => {
            "INSERT INTO taste_profiles (profile_id, tune_prompt_at) VALUES ($1, now())
                    ON CONFLICT (profile_id) DO UPDATE SET tune_prompt_at = now()"
        }
        "never" => {
            "INSERT INTO taste_profiles (profile_id, tune_prompt_never) VALUES ($1, true)
                    ON CONFLICT (profile_id) DO UPDATE SET tune_prompt_never = true"
        }
        _ => return Err(ApiError::bad_request("action must be shown or never")),
    };
    sqlx::query(sql)
        .bind(a.profile.0)
        .execute(state.catalog.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn franchises_never_come_twice_running() {
        let f = |id, s: &str| (id, s.to_string());
        let out = space_out(vec![f(1, "a"), f(2, "a"), f(3, "b"), f(4, "a")], 10);
        assert_eq!(out, vec![1, 3, 2]);
    }

    #[test]
    fn the_prompt_waits() {
        let now = Utc::now();
        let ago = |d| now - Duration::days(d);
        assert!(!due(now, ago(0), None, false), "not on the first day");
        assert!(due(now, ago(2), None, false));
        assert!(
            !due(now, ago(90), Some(ago(13)), true),
            "never within two weeks"
        );
        assert!(
            due(now, ago(90), Some(ago(15)), true),
            "sooner when picks miss"
        );
        assert!(!due(now, ago(90), Some(ago(15)), false));
        assert!(due(now, ago(90), Some(ago(43)), false));
    }
}
