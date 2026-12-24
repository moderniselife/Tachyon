//! The health canary's history: `GET /admin/health/canary` (runs summarised per probe) and
//! `POST /admin/health/canary/run` (run now). The probes themselves run in the server
//! (`crates/server/src/canary.rs`); this module owns the table, the thresholds and the summary.

use axum::extract::{Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::PgPool;

use crate::admin::{setting, AdminAuthed};
use crate::{ApiError, ApiState};

/// Settings (see `admin::defs`).
pub const ENABLED: &str = "canary_enabled";
pub const INTERVAL_MINUTES: &str = "canary_interval_minutes";
/// The client name the canary plays as (`x-tachyon-client`); its sessions are removed from the
/// activity history after each run and do not trigger read-ahead of the next episodes.
pub const CANARY_CLIENT: &str = "Tachyon health canary";
/// The canary's own account (hidden from the users list; it cannot sign in).
pub const CANARY_USER: &str = "__canary";
/// Runs are kept this long.
pub const KEEP_DAYS: i64 = 30;
/// A start slower than this is "slow". Slow is never "failed": a check fails only when it didn't
/// play (an error, or no answer at all).
pub const SLOW_MS: u64 = 6_000;

/// How one probe went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Slow,
    Fail,
    Skipped,
}

impl Status {
    /// Grades a timing that played: over 6 s is slow, however long it took.
    pub fn of_ms(ms: u64) -> Self {
        if ms > SLOW_MS {
            Status::Slow
        } else {
            Status::Ok
        }
    }
}

/// One probe's outcome inside a run's `results.probes`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Probe {
    pub id: String,
    pub name: String,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
    /// What was played or tried, for the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Probe {
    pub fn timed(id: &str, name: &str, ms: u64, detail: Option<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            status: Status::of_ms(ms),
            ms: Some(ms),
            detail,
            error: None,
        }
    }
    pub fn failed(id: &str, name: &str, ms: Option<u64>, error: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            status: Status::Fail,
            ms,
            detail: None,
            error: Some(error.into()),
        }
    }
    pub fn skipped(id: &str, name: &str, why: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            status: Status::Skipped,
            ms: None,
            detail: Some(why.into()),
            error: None,
        }
    }
}

/// A run is ok when no probe failed (skipped probes do not count against it).
pub fn run_ok(probes: &[Probe]) -> bool {
    !probes.iter().any(|p| p.status == Status::Fail)
}

/// Stores a run and drops runs older than [`KEEP_DAYS`]. Returns the run's id.
pub async fn record(
    pool: &PgPool,
    duration_ms: u64,
    ok: bool,
    results: &Value,
) -> Result<i64, ApiError> {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO canary_runs (duration_ms, ok, results) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(i32::try_from(duration_ms).unwrap_or(i32::MAX))
    .bind(ok)
    .bind(results)
    .fetch_one(pool)
    .await?;
    prune(pool).await?;
    Ok(id)
}

pub async fn prune(pool: &PgPool) -> Result<u64, ApiError> {
    let r =
        sqlx::query("DELETE FROM canary_runs WHERE at < now() - make_interval(days => $1::int)")
            .bind(KEEP_DAYS as i32)
            .execute(pool)
            .await?;
    Ok(r.rows_affected())
}

/// Titles the last few runs played, so the next run rotates to others.
pub async fn recent_titles(pool: &PgPool, runs: i64) -> Vec<i64> {
    let rows: Vec<(Value,)> =
        sqlx::query_as("SELECT results FROM canary_runs ORDER BY at DESC LIMIT $1")
            .bind(runs)
            .fetch_all(pool)
            .await
            .unwrap_or_default();
    rows.iter()
        .flat_map(|(r,)| {
            r.get("titles")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        })
        .filter_map(|v| v.as_i64())
        .collect()
}

#[derive(Debug, Clone)]
pub struct RunRow {
    pub id: i64,
    pub at: DateTime<Utc>,
    pub duration_ms: i32,
    pub ok: bool,
    pub results: Value,
}

pub async fn runs_since(pool: &PgPool, since: DateTime<Utc>) -> Result<Vec<RunRow>, ApiError> {
    let rows: Vec<(i64, DateTime<Utc>, i32, bool, Value)> =
        sqlx::query_as("SELECT id, at, duration_ms, ok, results FROM canary_runs WHERE at >= $1 ORDER BY at ASC, id ASC LIMIT 4000").bind(since).fetch_all(pool).await?;
    Ok(rows
        .into_iter()
        .map(|(id, at, duration_ms, ok, results)| RunRow {
            id,
            at,
            duration_ms,
            ok,
            results,
        })
        .collect())
}

pub async fn latest_run(pool: &PgPool) -> Result<Option<RunRow>, ApiError> {
    let r: Option<(i64, DateTime<Utc>, i32, bool, Value)> = sqlx::query_as("SELECT id, at, duration_ms, ok, results FROM canary_runs ORDER BY at DESC, id DESC LIMIT 1").fetch_optional(pool).await?;
    Ok(r.map(|(id, at, duration_ms, ok, results)| RunRow {
        id,
        at,
        duration_ms,
        ok,
        results,
    }))
}

fn probes_of(r: &RunRow) -> Vec<Probe> {
    r.results
        .get("probes")
        .and_then(|p| serde_json::from_value(p.clone()).ok())
        .unwrap_or_default()
}

/// Nearest-rank percentile of a sorted slice.
fn pct(sorted: &[u64], p: f64) -> Option<u64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = ((p / 100.0) * sorted.len() as f64).ceil().max(1.0) as usize;
    Some(sorted[rank.min(sorted.len()) - 1])
}

/// Points kept per probe for the sparkline.
const SERIES_POINTS: usize = 96;

/// Runs (oldest first) summarised per probe: success rate, p50/p95 latency, last failure and a
/// latency series. `runs` is the whole list; the latest one supplies the sources and host blocks.
pub fn summarize(runs: &[RunRow]) -> Value {
    struct Acc {
        id: String,
        name: String,
        counted: u64,
        ok: u64,
        slow: u64,
        ms: Vec<u64>,
        last_failure: Option<Value>,
        series: Vec<Value>,
        last_status: Status,
    }
    let mut accs: Vec<Acc> = Vec::new();
    for r in runs {
        for p in probes_of(r) {
            let i = match accs.iter().position(|a| a.id == p.id) {
                Some(i) => i,
                None => {
                    accs.push(Acc {
                        id: p.id.clone(),
                        name: p.name.clone(),
                        counted: 0,
                        ok: 0,
                        slow: 0,
                        ms: vec![],
                        last_failure: None,
                        series: vec![],
                        last_status: p.status,
                    });
                    accs.len() - 1
                }
            };
            let a = &mut accs[i];
            a.name = p.name.clone();
            a.last_status = p.status;
            if p.status == Status::Skipped {
                continue;
            }
            a.counted += 1;
            match p.status {
                Status::Fail => {
                    a.last_failure = Some(
                        json!({ "at": r.at, "error": p.error.clone().unwrap_or_else(|| "failed".into()), "runId": r.id }),
                    )
                }
                Status::Slow => {
                    a.ok += 1;
                    a.slow += 1;
                }
                _ => a.ok += 1,
            }
            if let Some(ms) = p.ms {
                a.ms.push(ms);
            }
            a.series
                .push(json!({ "at": r.at, "ms": p.ms, "status": p.status }));
        }
    }
    let probes: Vec<Value> = accs
        .into_iter()
        .map(|mut a| {
            a.ms.sort_unstable();
            let skip = a.series.len().saturating_sub(SERIES_POINTS);
            json!({
                "id": a.id,
                "name": a.name,
                "runs": a.counted,
                "successRate": if a.counted == 0 { Value::Null } else { json!(a.ok as f64 / a.counted as f64) },
                "slow": a.slow,
                "p50Ms": pct(&a.ms, 50.0),
                "p95Ms": pct(&a.ms, 95.0),
                "lastStatus": a.last_status,
                "lastFailure": a.last_failure,
                "series": a.series.into_iter().skip(skip).collect::<Vec<_>>(),
            })
        })
        .collect();
    let run_list: Vec<Value> = runs
        .iter()
        .map(|r| {
            let failed: Vec<String> = probes_of(r).into_iter().filter(|p| p.status == Status::Fail).map(|p| p.id).collect();
            json!({ "id": r.id, "at": r.at, "ok": r.ok, "durationMs": r.duration_ms, "failed": failed })
        })
        .collect();
    let latest = runs.last().map(|r| {
        json!({
            "id": r.id, "at": r.at, "ok": r.ok, "durationMs": r.duration_ms,
            "probes": probes_of(r),
            "sources": r.results.get("sources").cloned().unwrap_or_else(|| json!([])),
            "host": r.results.get("host").cloned().unwrap_or(Value::Null),
        })
    });
    json!({ "runs": run_list, "probes": probes, "latest": latest })
}

pub fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/health/canary", get(canary))
        .route("/health/canary/run", post(run_now))
}

#[derive(Deserialize)]
struct CanaryQuery {
    days: Option<i64>,
}

async fn canary(
    State(st): State<ApiState>,
    _a: crate::admin::DiagAuthed,
    Query(q): Query<CanaryQuery>,
) -> Result<Json<Value>, ApiError> {
    let days = q.days.unwrap_or(7).clamp(1, KEEP_DAYS);
    let runs = runs_since(st.catalog.pool(), Utc::now() - Duration::days(days)).await?;
    let mut v = summarize(&runs);
    let enabled = setting(&st.catalog, ENABLED)
        .await
        .as_bool()
        .unwrap_or(true);
    let interval = setting(&st.catalog, INTERVAL_MINUTES)
        .await
        .as_u64()
        .unwrap_or(15);
    v["days"] = json!(days);
    v["enabled"] = json!(enabled);
    v["intervalMinutes"] = json!(interval);
    v["running"] = json!(st.admin.hooks.canary_running());
    v["slowMs"] = json!(SLOW_MS);
    Ok(Json(v))
}

async fn run_now(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    match st.admin.hooks.run_canary().await {
        Ok(()) => {}
        Err(crate::admin::CanaryError::Busy) => {
            return Err(ApiError::conflict("a health check is already running"))
        }
        Err(crate::admin::CanaryError::Unavailable) => {
            return Err(ApiError::unavailable(
                "the health check is not available on this server",
            ))
        }
        Err(crate::admin::CanaryError::Failed(m)) => return Err(ApiError::bad_gateway(&m)),
    }
    let latest = latest_run(st.catalog.pool())
        .await?
        .ok_or_else(|| ApiError::internal("the health check left no result"))?;
    Ok(Json(
        json!({ "id": latest.id, "at": latest.at, "ok": latest.ok, "durationMs": latest.duration_ms, "probes": probes_of(&latest) }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: i64, mins_ago: i64, probes: Vec<Probe>) -> RunRow {
        RunRow {
            id,
            at: Utc::now() - Duration::minutes(mins_ago),
            duration_ms: 1000,
            ok: run_ok(&probes),
            results: json!({ "probes": probes }),
        }
    }

    #[test]
    fn grades_timings() {
        assert_eq!(Status::of_ms(900), Status::Ok);
        assert_eq!(Status::of_ms(6_000), Status::Ok);
        assert_eq!(Status::of_ms(6_001), Status::Slow);
        // however slow, a start that played is slow, not failed
        assert_eq!(Status::of_ms(15_001), Status::Slow);
        assert_eq!(Status::of_ms(120_000), Status::Slow);
        let p = Probe::timed("movie_start", "Movie start", 18_000, None);
        assert_eq!(p.status, Status::Slow);
        assert!(p.error.is_none());
        assert!(run_ok(&[p]));
    }

    #[test]
    fn summarises_per_probe() {
        let runs = vec![
            run(
                1,
                45,
                vec![
                    Probe::timed("movie_start", "Movie start", 1000, None),
                    Probe::skipped(
                        "episode_start",
                        "Episode start",
                        "skipped: provider pushing back",
                    ),
                ],
            ),
            run(
                2,
                30,
                vec![
                    Probe::timed("movie_start", "Movie start", 8000, None),
                    Probe::failed("episode_start", "Episode start", None, "no media"),
                ],
            ),
            run(
                3,
                15,
                vec![
                    Probe::timed("movie_start", "Movie start", 2000, None),
                    Probe::timed("episode_start", "Episode start", 500, None),
                ],
            ),
        ];
        let v = summarize(&runs);
        let m = &v["probes"][0];
        assert_eq!(m["id"], "movie_start");
        assert_eq!(m["runs"], 3);
        assert_eq!(m["slow"], 1);
        assert_eq!(m["successRate"], 1.0);
        assert_eq!(m["p50Ms"], 2000);
        assert_eq!(m["p95Ms"], 8000);
        let e = &v["probes"][1];
        assert_eq!(e["runs"], 2, "skipped runs are not counted");
        assert_eq!(e["successRate"], 0.5);
        assert_eq!(e["lastFailure"]["error"], "no media");
        assert_eq!(v["runs"][1]["failed"], json!(["episode_start"]));
        assert_eq!(v["latest"]["id"], 3);
    }

    #[test]
    fn percentiles() {
        assert_eq!(pct(&[], 50.0), None);
        assert_eq!(pct(&[5], 95.0), Some(5));
        assert_eq!(pct(&[1, 2, 3, 4], 50.0), Some(2));
    }
}
