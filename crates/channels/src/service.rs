//! Running the channels: planning ahead, guide stability, and the lookups playout and the guide use.

use std::collections::BTreeMap;
use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, NaiveDate, Timelike, Utc};
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::{PgPool, Row};

use crate::catalog;
use crate::model::*;
use crate::planner::{plan_manual, Planner};
use crate::store::*;

/// How long the library must stay unchanged before provisional days are finalised.
pub const SETTLE_MINUTES: i64 = 60;
/// How often provisional days are rebuilt while the library changes.
pub const REBUILD_EVERY_MINUTES: i64 = 30;
const LIB_KEY: &str = "channels.library";

static RUN_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// What is airing on a channel at an instant (the playout engine's view).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Airing {
    /// The episode or movie; 0 for a programme that only exists on a friend's server (see `remote`).
    pub title_id: i64,
    /// A pinned file, or None to pick at playout.
    pub file_id: Option<i64>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    /// How far into the programme `at` is.
    pub offset_ms: i64,
    pub remote: Option<RemoteRef>,
}

fn airing_of(r: &sqlx::postgres::PgRow, at: Option<DateTime<Utc>>) -> Airing {
    let starts: DateTime<Utc> = r.get("starts_at");
    let remote: Option<Value> = r.get("remote");
    Airing {
        title_id: r.get::<Option<i64>, _>("title_id").unwrap_or(0),
        file_id: r.get("file_id"),
        starts_at: starts,
        ends_at: r.get("ends_at"),
        offset_ms: at
            .map(|a| (a - starts).num_milliseconds().max(0))
            .unwrap_or(0),
        remote: remote.and_then(|v| serde_json::from_value(v).ok()),
    }
}

/// The programme on `channel_id` at `at`, or None when nothing is scheduled (a gap, an unplanned
/// time, or a channel that does not exist).
pub async fn programme_at(pool: &PgPool, channel_id: i64, at: DateTime<Utc>) -> Option<Airing> {
    let r = sqlx::query("SELECT starts_at, ends_at, title_id, file_id, remote FROM vchannel_schedule WHERE channel_id = $1 AND kind = 'content' AND starts_at <= $2 AND ends_at > $2 ORDER BY starts_at DESC LIMIT 1")
        .bind(channel_id)
        .bind(at)
        .fetch_optional(pool)
        .await
        .ok()??;
    Some(airing_of(&r, Some(at)))
}

/// Programmes overlapping `[from, to)`, in order (for the guide). `offset_ms` is 0.
pub async fn upcoming(
    pool: &PgPool,
    channel_id: i64,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Vec<Airing> {
    sqlx::query("SELECT starts_at, ends_at, title_id, file_id, remote FROM vchannel_schedule WHERE channel_id = $1 AND kind = 'content' AND ends_at > $2 AND starts_at < $3 ORDER BY starts_at")
        .bind(channel_id)
        .bind(from)
        .bind(to)
        .fetch_all(pool)
        .await
        .map(|rows| rows.iter().map(|r| airing_of(r, None)).collect())
        .unwrap_or_default()
}

/// A guide row with names.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuideEntry {
    pub kind: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub title_id: Option<i64>,
    pub title: String,
    pub label: String,
    pub slot: Option<String>,
    pub provisional: bool,
    pub remote: Option<RemoteRef>,
}

/// Named schedule rows (gaps included) overlapping `[from, to)`.
pub async fn guide(
    pool: &PgPool,
    channel_id: i64,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<Vec<GuideEntry>, sqlx::Error> {
    let q = format!(
        "SELECT s.kind, s.starts_at, s.ends_at, s.title_id, s.label, s.slot, s.provisional, s.remote, COALESCE(sh.name, e.name, '') AS title
         FROM vchannel_schedule s {SHOW_JOIN} WHERE s.channel_id = $1 AND s.ends_at > $2 AND s.starts_at < $3 ORDER BY s.starts_at"
    );
    let rows = sqlx::query(&q)
        .bind(channel_id)
        .bind(from)
        .bind(to)
        .fetch_all(pool)
        .await?;
    Ok(rows
        .iter()
        .map(|r| {
            let remote: Option<RemoteRef> = r
                .get::<Option<Value>, _>("remote")
                .and_then(|v| serde_json::from_value(v).ok());
            let mut title: String = r.get("title");
            if title.is_empty() {
                if let Some(x) = &remote {
                    title = x.show.clone().unwrap_or_else(|| x.title.clone());
                }
            }
            GuideEntry {
                kind: r.get("kind"),
                starts_at: r.get("starts_at"),
                ends_at: r.get("ends_at"),
                title_id: r.get("title_id"),
                title,
                label: r.get::<Option<String>, _>("label").unwrap_or_default(),
                slot: r.get("slot"),
                provisional: r.get("provisional"),
                remote,
            }
        })
        .collect())
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunReport {
    pub channels_planned: usize,
    pub channels_skipped: Vec<String>,
    pub days_planned: usize,
    /// True while the library is changing (future days stay provisional).
    pub provisional: bool,
    pub library_empty: bool,
}

#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    pub only: Option<Vec<i64>>,
    /// Treat the library as settled: no provisional days.
    pub force_final: bool,
}

/// Is the library still changing? Compares a fingerprint with the last run's and waits
/// [`SETTLE_MINUTES`] of quiet before calling it settled.
async fn library_busy(pool: &PgPool, cat: &Catalog, now: DateTime<Utc>, force: bool) -> bool {
    let fp = cat.fingerprint();
    let saved = load_kv(pool, LIB_KEY).await;
    let (old_fp, changed) = match &saved {
        Some(v) => (
            v["fingerprint"].as_str().unwrap_or("").to_owned(),
            v["changedAt"]
                .as_str()
                .and_then(|s| s.parse::<DateTime<Utc>>().ok())
                .unwrap_or(now),
        ),
        None => (String::new(), now),
    };
    let changed = if old_fp != fp {
        let _ = save_kv(
            pool,
            LIB_KEY,
            &json!({ "fingerprint": fp, "changedAt": now.to_rfc3339() }),
        )
        .await;
        now
    } else {
        changed
    };
    if force {
        return false;
    }
    // a first sighting counts as a change: the library may still be scanning
    (now - changed) < Duration::minutes(SETTLE_MINUTES)
}

/// Plan every channel `days_ahead` days out. Today is final; while the library is changing the
/// following days are provisional and rebuilt each run; once it settles they are finalised.
pub async fn run_once(
    pool: &PgPool,
    now: DateTime<Utc>,
    opts: &RunOptions,
) -> Result<RunReport, ChannelError> {
    let _g = RUN_LOCK.lock().await;
    let settings = load_settings(pool).await;
    let cat = catalog::load(pool, &settings).await?;
    let mut report = RunReport::default();
    if cat.shows.is_empty() && cat.movies.is_empty() {
        report.library_empty = true;
    }
    let busy = library_busy(pool, &cat, now, opts.force_final).await;
    report.provisional = busy;
    let zone = settings.zone();
    let today = zone.broadcast_day(now, settings.day_start_time());
    let days: Vec<NaiveDate> = (0..settings.days_ahead.max(1))
        .map(|i| today + Duration::days(i))
        .collect();

    let mut state = load_state(pool).await?;
    let mut planner = Planner::new(&cat, settings.clone());
    let all = list_channels(pool).await?;
    let mut ready: Vec<ChannelSpec> = vec![];
    for c in &all {
        if let Some(only) = &opts.only {
            if !only.contains(&c.id) {
                continue;
            }
        }
        let spec = c.spec(&settings);
        let ok = if spec.kind == "manual" {
            c.enabled
                && lineup_of(&c.config)
                    .iter()
                    .any(|i| i.title_id.is_some() || (i.remote.is_some() && c.allow_friend_servers))
        } else {
            planner.channel_ok(&spec)
        };
        if c.active != ok {
            set_active(pool, c.id, ok).await?;
        }
        if ok {
            ready.push(spec);
        } else {
            report
                .channels_skipped
                .push(format!("{} {}", c.number, c.name));
        }
    }

    // days already stored
    let mut plans: BTreeMap<(i64, NaiveDate), DayPlan> = BTreeMap::new();
    for ch in &ready {
        let stored = stored_days(
            pool,
            ch.id,
            today - Duration::days(1),
            today + Duration::days(settings.days_ahead + 1),
        )
        .await?;
        for d in stored {
            // today's plan stays; a future day stays unless provisional or it no longer starts where the day before ends
            let prev_end = plans_prev_end(&plans, pool, ch, d.day).await;
            let keep =
                d.day == today || (d.day > today && !d.provisional && prev_end == Some(d.start_ms));
            if d.day == today - Duration::days(1) || keep {
                let p = load_day(pool, ch, &d).await?;
                if keep {
                    planner.register(ch, &p);
                }
                plans.insert((ch.id, d.day), p);
            }
        }
    }

    // pass 1: final days advance the real state
    for ch in &ready {
        for &d in &days {
            if plans.contains_key(&(ch.id, d)) {
                continue;
            }
            if !busy || d == today {
                let prev_end = plans.get(&(ch.id, d - Duration::days(1))).map(|p| p.end_ms);
                let plan = plan_for(&mut planner, ch, &mut state, d, prev_end, &settings)?;
                save_day(pool, ch.id, &plan, false).await?;
                report.days_planned += 1;
                plans.insert((ch.id, d), plan);
            } else {
                break;
            }
        }
    }
    save_state(pool, &state).await?;
    // pass 2: provisional days plan against a throwaway copy of the state
    if busy {
        let mut scratch_state = state.clone();
        let mut scratch = planner.clone();
        for ch in &ready {
            for &d in &days {
                if plans.contains_key(&(ch.id, d)) {
                    continue;
                }
                let prev_end = plans.get(&(ch.id, d - Duration::days(1))).map(|p| p.end_ms);
                let plan = plan_for(&mut scratch, ch, &mut scratch_state, d, prev_end, &settings)?;
                save_day(pool, ch.id, &plan, true).await?;
                report.days_planned += 1;
                plans.insert((ch.id, d), plan);
            }
        }
    }
    report.channels_planned = ready.len();
    prune_old(pool, today - Duration::days(14)).await?;
    Ok(report)
}

async fn plans_prev_end(
    plans: &BTreeMap<(i64, NaiveDate), DayPlan>,
    pool: &PgPool,
    ch: &ChannelSpec,
    day: NaiveDate,
) -> Option<i64> {
    let prev = day - Duration::days(1);
    if let Some(p) = plans.get(&(ch.id, prev)) {
        return Some(p.end_ms);
    }
    stored_days(pool, ch.id, prev, prev)
        .await
        .ok()?
        .first()
        .map(|d| d.end_ms)
}

fn plan_for(
    planner: &mut Planner,
    ch: &ChannelSpec,
    state: &mut State,
    date: NaiveDate,
    start: Option<i64>,
    settings: &Settings,
) -> Result<DayPlan, ChannelError> {
    if ch.kind == "manual" {
        let p = plan_manual(ch, state, date, start, settings);
        return Ok(p);
    }
    planner
        .plan_day(ch, state, date, start)
        .map_err(|e| ChannelError::Invalid(format!("channel {}: {e}", ch.number)))
}

/// Throw away the future days (keeping today's) and plan them again.
pub async fn replan(
    pool: &PgPool,
    only: Option<Vec<i64>>,
    now: DateTime<Utc>,
) -> Result<RunReport, ChannelError> {
    let settings = load_settings(pool).await;
    let today = settings
        .zone()
        .broadcast_day(now, settings.day_start_time());
    clear_future(pool, only.as_deref(), today).await?;
    run_once(
        pool,
        now,
        &RunOptions {
            only,
            force_final: false,
        },
    )
    .await
}

/// Plan one day of a channel without saving anything (admin preview and AI drafts). Uses a
/// copy of the rotation state, so previews never disturb the real rotation.
pub async fn preview_day(
    pool: &PgPool,
    ch: &Channel,
    date: NaiveDate,
) -> Result<DayPlan, ChannelError> {
    let settings = load_settings(pool).await;
    let cat = catalog::load(pool, &settings).await?;
    let mut state = load_state(pool).await?;
    let mut planner = Planner::new(&cat, settings.clone());
    plan_for(
        &mut planner,
        &ch.spec(&settings),
        &mut state,
        date,
        None,
        &settings,
    )
}

/// A planned item with its names, for the admin schedule view.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduleDay {
    pub day: NaiveDate,
    pub provisional: bool,
    pub preview: bool,
    pub items: Vec<GuideEntry>,
}

/// Stored days from `from` for `days` days; days that are not stored are previewed.
pub async fn schedule_view(
    pool: &PgPool,
    ch: &Channel,
    from: NaiveDate,
    days: i64,
) -> Result<Vec<ScheduleDay>, ChannelError> {
    let settings = load_settings(pool).await;
    let zone = settings.zone();
    let stored = stored_days(pool, ch.id, from, from + Duration::days(days)).await?;
    let mut out = vec![];
    for i in 0..days {
        let d = from + Duration::days(i);
        if let Some(sd) = stored.iter().find(|s| s.day == d) {
            let q = format!(
                "SELECT s.kind, s.starts_at, s.ends_at, s.title_id, s.label, s.slot, s.provisional, s.remote, COALESCE(sh.name, e.name, '') AS title
                 FROM vchannel_schedule s {SHOW_JOIN} WHERE s.channel_id = $1 AND s.day = $2 ORDER BY s.seq"
            );
            let rows = sqlx::query(&q).bind(ch.id).bind(d).fetch_all(pool).await?;
            let items = rows
                .iter()
                .map(|r| {
                    let remote: Option<RemoteRef> = r
                        .get::<Option<Value>, _>("remote")
                        .and_then(|v| serde_json::from_value(v).ok());
                    let mut title: String = r.get("title");
                    if title.is_empty() {
                        if let Some(x) = &remote {
                            title = x.show.clone().unwrap_or_else(|| x.title.clone());
                        }
                    }
                    GuideEntry {
                        kind: r.get("kind"),
                        starts_at: r.get("starts_at"),
                        ends_at: r.get("ends_at"),
                        title_id: r.get("title_id"),
                        title,
                        label: r.get::<Option<String>, _>("label").unwrap_or_default(),
                        slot: r.get("slot"),
                        provisional: r.get("provisional"),
                        remote,
                    }
                })
                .collect();
            out.push(ScheduleDay {
                day: d,
                provisional: sd.provisional,
                preview: false,
                items,
            });
        } else {
            let plan = preview_day(pool, ch, d).await?;
            out.push(ScheduleDay {
                day: d,
                provisional: true,
                preview: true,
                items: preview_entries(pool, &plan, zone).await?,
            });
        }
    }
    Ok(out)
}

/// Turn an unsaved plan into named entries.
pub async fn preview_entries(
    pool: &PgPool,
    plan: &DayPlan,
    _zone: Zone,
) -> Result<Vec<GuideEntry>, sqlx::Error> {
    let _ = pool;
    Ok(plan
        .items
        .iter()
        .map(|i| GuideEntry {
            kind: if i.kind == ItemKind::Gap {
                "gap".into()
            } else {
                "content".into()
            },
            starts_at: DateTime::<Utc>::from_timestamp_millis(i.start_ms).unwrap_or_default(),
            ends_at: DateTime::<Utc>::from_timestamp_millis(i.end_ms()).unwrap_or_default(),
            title_id: (i.title_id > 0).then_some(i.title_id),
            title: if i.title.is_empty() {
                i.remote
                    .as_ref()
                    .map(|r| r.title.clone())
                    .unwrap_or_default()
            } else {
                i.title.clone()
            },
            label: if i.kind == ItemKind::Gap {
                i.why.clone()
            } else {
                i.label.clone()
            },
            slot: Some(i.slot.clone()).filter(|s| !s.is_empty()),
            provisional: true,
            remote: i.remote.clone(),
        })
        .collect())
}

/// The background task: plans three days ahead at `run_at` (04:30 local) each day, and every
/// 30 minutes rebuilds provisional days while the library is changing. Spawn it once; it
/// never returns (abort the task to stop it).
pub async fn run_daily(pool: PgPool, report: impl Fn(Result<RunReport, String>) + Send) {
    let mut last_daily: Option<NaiveDate> = None;
    let mut last_check: Option<DateTime<Utc>> = None;
    loop {
        let now = Utc::now();
        let settings = load_settings(&pool).await;
        let zone = settings.zone();
        let local = zone.from_ms(now.timestamp_millis());
        let run_at = parse_hm(&settings.run_at)
            .unwrap_or_else(|| chrono::NaiveTime::from_hms_opt(4, 30, 0).expect("valid"));
        let due_daily = last_daily != Some(local.date()) && local.time() >= run_at;
        let due_check =
            last_check.is_none_or(|t| now - t >= Duration::minutes(REBUILD_EVERY_MINUTES));
        if due_daily || due_check {
            match run_once(&pool, now, &RunOptions::default()).await {
                Ok(r) => {
                    tracing::info!(
                        "channels: planned {} channels, {} days{}",
                        r.channels_planned,
                        r.days_planned,
                        if r.provisional { " (provisional)" } else { "" }
                    );
                    report(Ok(r));
                }
                Err(e) => {
                    tracing::warn!("channels: planning failed: {e}");
                    report(Err(e.to_string()));
                }
            }
            last_check = Some(now);
            if due_daily
                || local.time().hour() * 60 + local.time().minute()
                    >= run_at.hour() * 60 + run_at.minute()
            {
                last_daily = Some(local.date());
            }
        }
        tokio::time::sleep(StdDuration::from_secs(60)).await;
    }
}
