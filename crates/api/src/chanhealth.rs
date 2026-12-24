//! How reliably each live channel starts, so a list can show which ones work: green above 90%,
//! red at 10% or below, amber between. Outcomes come from people playing channels, from a check
//! of every internet (playlist) channel at least once a day (`PER_HOUR`), and from a check of
//! any channel shown in a list without a result yet (it has one within a minute or so, the next
//! time the list loads). Tuner devices are only learned from plays, since a check would take a
//! tuner.
//!
//! A channel whose source keeps failing (403, "channel not found", I/O errors, no answer: see
//! `playback_errors::is_source_problem`) is marked **down** after [`DOWN_AFTER`] failures in a
//! row: the lists and the guide leave it out, and it is checked again later (internet channels
//! every hour by the background check; any channel comes back for another try when its time is
//! up, each stay longer than the last, up to a day). One play or check that works brings it
//! back at once.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::{json, Value};
use sqlx::PgPool;

/// How much one outcome moves the score: a play says more than a quick check.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    Play,
    Check,
}

impl Source {
    fn weight(self) -> f32 {
        match self {
            Source::Play => 0.3,
            Source::Check => 0.2,
        }
    }
}

/// The score after one more outcome: a moving average, so a channel that's back gets green again.
/// The first outcome lands most of the way (0.85 or 0.15), not all the way.
pub fn next_score(old: Option<f32>, ok: bool, source: Source) -> f32 {
    let o = if ok { 1.0 } else { 0.0 };
    match old {
        None => 0.5 + (o - 0.5) * 0.7,
        Some(s) => {
            let a = source.weight();
            (s * (1.0 - a) + o * a).clamp(0.0, 1.0)
        }
    }
}

/// Upstream failures in a row before a channel is marked down.
pub const DOWN_AFTER: i32 = 3;

/// Tries a channel gets before it counts as one that never worked (checks are 6 hours apart, so
/// one bad evening doesn't hide it).
const NEVER_AFTER: i32 = 5;

/// Hides the channels that never worked, or shows them all again when the setting is off.
/// Returns how many changed. The built-in channels always stay.
pub async fn sweep(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let on: Option<Value> =
        sqlx::query_scalar("SELECT value FROM settings WHERE key = 'hide_dead_channels'")
            .fetch_optional(pool)
            .await?;
    let on = on != Some(json!(false));
    Ok(sqlx::query(
        "UPDATE tv_channels c SET never_worked = n.dead
         FROM (SELECT c.id, $1 AND t.kind <> 'virtual' AND coalesce(h.ok = 0 AND h.fail >= $2, false) AS dead
               FROM tv_channels c JOIN tv_tuners t ON t.id = c.tuner_id LEFT JOIN tv_channel_health h ON h.channel_id = c.id) n
         WHERE n.id = c.id AND c.never_worked <> n.dead",
    )
    .bind(on)
    .bind(NEVER_AFTER)
    .execute(pool)
    .await?
    .rows_affected())
}

/// Records an outcome (best effort). Only real channels (not virtual ones) are tracked.
pub async fn record(pool: &PgPool, channel: i64, ok: bool, source: Source, error: Option<&str>) {
    let old: Option<f32> =
        sqlx::query_scalar("SELECT score FROM tv_channel_health WHERE channel_id = $1")
            .bind(channel)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
    let score = next_score(old, ok, source);
    let err = error.map(|e| e.chars().take(300).collect::<String>());
    // Only the source's own failures count towards "down": a full tuner or a Tachyon fault says
    // nothing about the channel.
    let upstream = !ok && error.is_some_and(crate::playback_errors::is_source_problem);
    let r = sqlx::query(
        "INSERT INTO tv_channel_health (channel_id, score, ok, fail, last_ok, last_fail, last_error, checked_at, fail_streak)
         SELECT $1, $2, CASE WHEN $3 THEN 1 ELSE 0 END, CASE WHEN $3 THEN 0 ELSE 1 END,
                CASE WHEN $3 THEN now() END, CASE WHEN $3 THEN NULL ELSE now() END, $4, now(),
                CASE WHEN $5 THEN 1 ELSE 0 END
         WHERE EXISTS (SELECT 1 FROM tv_channels WHERE id = $1)
         ON CONFLICT (channel_id) DO UPDATE SET score = $2,
             ok = tv_channel_health.ok + CASE WHEN $3 THEN 1 ELSE 0 END,
             fail = tv_channel_health.fail + CASE WHEN $3 THEN 0 ELSE 1 END,
             last_ok = CASE WHEN $3 THEN now() ELSE tv_channel_health.last_ok END,
             last_fail = CASE WHEN $3 THEN tv_channel_health.last_fail ELSE now() END,
             last_error = CASE WHEN $3 THEN tv_channel_health.last_error ELSE $4 END,
             checked_at = now(),
             fail_streak = CASE WHEN $3 THEN 0 WHEN $5 THEN tv_channel_health.fail_streak + 1 ELSE tv_channel_health.fail_streak END,
             down_until = CASE
                 WHEN $3 THEN NULL
                 WHEN $5 AND tv_channel_health.fail_streak + 1 >= $6
                      AND (tv_channel_health.down_until IS NULL OR tv_channel_health.down_until <= now())
                   THEN now() + make_interval(mins => LEAST(1440, 60 * (1 << LEAST(tv_channel_health.down_count, 5))))
                 ELSE tv_channel_health.down_until END,
             down_count = CASE
                 WHEN $3 THEN 0
                 WHEN $5 AND tv_channel_health.fail_streak + 1 >= $6
                      AND (tv_channel_health.down_until IS NULL OR tv_channel_health.down_until <= now())
                   THEN tv_channel_health.down_count + 1
                 ELSE tv_channel_health.down_count END",
    )
    .bind(channel)
    .bind(score)
    .bind(ok)
    .bind(err)
    .bind(upstream)
    .bind(DOWN_AFTER)
    .execute(pool)
    .await;
    if let Err(e) = r {
        tracing::debug!("channel health: {e}");
    }
    if ok {
        let _ = sqlx::query(
            "UPDATE tv_channels SET never_worked = false WHERE id = $1 AND never_worked",
        )
        .bind(channel)
        .execute(pool)
        .await;
    }
}

/// A channel marked down, for the admin page.
#[derive(Debug, Clone, PartialEq)]
pub struct DownChannel {
    pub id: i64,
    pub name: String,
    pub number: String,
    pub tuner: String,
    pub down_until: chrono::DateTime<chrono::Utc>,
    pub failures: i32,
    pub times_down: i32,
    pub last_error: Option<String>,
    pub last_fail: Option<chrono::DateTime<chrono::Utc>>,
}

/// The channels that are down now, longest-down first.
pub async fn down_now(pool: &PgPool) -> Result<Vec<DownChannel>, sqlx::Error> {
    type Row = (
        i64,
        String,
        String,
        String,
        chrono::DateTime<chrono::Utc>,
        i32,
        i32,
        Option<String>,
        Option<chrono::DateTime<chrono::Utc>>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT c.id, c.name, c.number, t.name, h.down_until, h.fail_streak, h.down_count, h.last_error, h.last_fail
         FROM tv_channel_health h JOIN tv_channels c ON c.id = h.channel_id JOIN tv_tuners t ON t.id = c.tuner_id
         WHERE h.down_until > now() ORDER BY h.down_count DESC, h.last_fail DESC NULLS LAST LIMIT 2000",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, name, number, tuner, down_until, failures, times_down, last_error, last_fail)| {
                DownChannel {
                    id,
                    name,
                    number,
                    tuner,
                    down_until,
                    failures,
                    times_down,
                    last_error,
                    last_fail,
                }
            },
        )
        .collect())
}

/// Health of these channels (all known ones when `ids` is empty): id → (score, outcomes).
pub async fn of(pool: &PgPool, ids: &[i64]) -> HashMap<i64, (f32, i32)> {
    sqlx::query_as::<_, (i64, f32, i32)>(
        "SELECT channel_id, score, ok + fail FROM tv_channel_health WHERE cardinality($1::bigint[]) = 0 OR channel_id = ANY($1)",
    )
    .bind(ids)
    .fetch_all(pool)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|(id, s, n)| (id, (s, n)))
    .collect()
}

/// The JSON a channel carries: `{ "score": 0.0–1.0, "samples": n, "label": "Works" }`.
pub fn json_of(score: f32, samples: i32) -> Value {
    json!({ "score": (score * 100.0).round() / 100.0, "samples": samples, "label": label(score) })
}

/// Words for a score (the colour runs green → amber → red on the clients).
pub fn label(score: f32) -> &'static str {
    if score > 0.9 {
        "Works"
    } else if score > 0.6 {
        "Usually works"
    } else if score > 0.1 {
        "Often fails"
    } else {
        "Not working"
    }
}

/// Adds `health` to channel JSON items (by their `id`).
pub async fn annotate(pool: &PgPool, items: &mut [Value]) {
    let ids: Vec<i64> = items
        .iter()
        .filter_map(|i| {
            i.get("id").and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse().ok())
                    .or_else(|| v.as_i64())
            })
        })
        .collect();
    if ids.is_empty() {
        return;
    }
    let h = of(pool, &ids).await;
    let unknown: Vec<i64> = ids
        .iter()
        .copied()
        .filter(|id| !h.contains_key(id))
        .collect();
    if !unknown.is_empty() {
        check_soon(pool.clone(), unknown);
    }
    for i in items.iter_mut() {
        let id = i.get("id").and_then(|v| {
            v.as_str()
                .and_then(|s| s.parse::<i64>().ok())
                .or_else(|| v.as_i64())
        });
        if let Some((s, n)) = id.and_then(|id| h.get(&id)) {
            i["health"] = json_of(*s, *n);
        }
    }
}

// ---- the checks ----------------------------------------------------------------------------

/// Channels checked an hour in the background, at most: enough to go round 20,000 channels a day.
const PER_HOUR: i64 = 4000;
/// Checks running at once.
const AT_ONCE: usize = 16;
/// Channels shown in lists checked at once, at most, per list load.
const SOON_MAX: usize = 60;

fn http() -> &'static reqwest::Client {
    static C: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .unwrap_or_default()
    })
}

/// Checks these channels now (in the background), if they're internet channels and nobody is
/// checking them already: a list shows their health the next time it loads.
pub fn check_soon(pool: PgPool, ids: Vec<i64>) {
    static BUSY: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<i64>>> =
        std::sync::OnceLock::new();
    let busy = BUSY.get_or_init(Default::default);
    let ids: Vec<i64> = {
        let mut b = busy.lock().unwrap();
        if b.len() > 5000 {
            return; // a check storm: let the background round catch up
        }
        ids.into_iter()
            .filter(|id| b.insert(*id))
            .take(SOON_MAX)
            .collect()
    };
    if ids.is_empty() {
        return;
    }
    tokio::spawn(async move {
        let due: Vec<(i64, String)> = sqlx::query_as(
            "SELECT c.id, c.stream_url FROM tv_channels c JOIN tv_tuners t ON t.id = c.tuner_id
             WHERE c.id = ANY($1) AND t.kind = 'm3u' AND c.enabled AND NOT c.drm",
        )
        .bind(&ids)
        .fetch_all(&pool)
        .await
        .unwrap_or_default();
        check_all(&pool, due).await;
        let mut b = busy.lock().unwrap();
        for id in ids {
            b.remove(&id);
        }
    });
}

async fn check_all(pool: &PgPool, due: Vec<(i64, String)>) {
    use futures::StreamExt;
    futures::stream::iter(due)
        .for_each_concurrent(AT_ONCE, |(id, url)| async move {
            let res = check(http(), &url).await;
            record(pool, id, res.is_ok(), Source::Check, res.err().as_deref()).await;
        })
        .await;
}

pub fn spawn_worker(pool: PgPool) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(300)).await;
        loop {
            let started = std::time::Instant::now();
            // channels that are down first (every hour), then never checked, then failing ones every 6
            // hours, working ones once a day, and ones that never worked once a week
            let due: Vec<(i64, String)> = sqlx::query_as(
                "SELECT c.id, c.stream_url FROM tv_channels c JOIN tv_tuners t ON t.id = c.tuner_id
                 LEFT JOIN tv_channel_health h ON h.channel_id = c.id
                 WHERE t.kind = 'm3u' AND c.enabled AND NOT c.drm
                   AND (h.checked_at IS NULL
                        OR h.checked_at < now() - CASE WHEN c.never_worked THEN interval '7 days' WHEN h.score > 0.6 THEN interval '24 hours' ELSE interval '6 hours' END
                        OR (h.down_until IS NOT NULL AND NOT c.never_worked AND h.checked_at < now() - interval '1 hour'))
                 ORDER BY (h.down_until IS NOT NULL AND NOT c.never_worked) DESC, h.checked_at NULLS FIRST, random() LIMIT $1",
            )
            .bind(PER_HOUR / 6)
            .fetch_all(&pool)
            .await
            .unwrap_or_default();
            check_all(&pool, due).await;
            match sweep(&pool).await {
                Ok(0) => {}
                Ok(n) => {
                    tracing::info!("live TV: {n} channels hidden or shown again (never worked)")
                }
                Err(e) => tracing::warn!("hiding channels that never worked: {e}"),
            }
            // six rounds an hour
            let left = Duration::from_secs(600).saturating_sub(started.elapsed());
            tokio::time::sleep(left.max(Duration::from_secs(30))).await;
        }
    });
}

async fn get_some(
    http: &reqwest::Client,
    url: &str,
    headers: &[(String, String)],
    max: usize,
) -> Result<Vec<u8>, String> {
    let mut req = http.get(url);
    for (k, v) in headers {
        req = req.header(k.as_str(), v.as_str());
    }
    let mut r = req.send().await.map_err(|e| e.to_string())?;
    if !r.status().is_success() {
        return Err(format!("answered {}", r.status()));
    }
    let mut out = vec![];
    while out.len() < max {
        match r.chunk().await {
            Ok(Some(c)) => out.extend_from_slice(&c),
            Ok(None) => break,
            Err(e) if out.is_empty() => return Err(e.to_string()),
            Err(_) => break,
        }
    }
    Ok(out)
}

/// The lines of a playlist that aren't tags: variants or segments.
fn uris(playlist: &str) -> Vec<&str> {
    playlist
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

fn resolve(base: &str, rel: &str) -> String {
    reqwest::Url::parse(base)
        .and_then(|b| b.join(rel))
        .map(|u| u.to_string())
        .unwrap_or_else(|_| rel.to_string())
}

/// Does the stream send video? Fetches the playlist (and a variant's) and the start of a segment,
/// or the start of a plain stream. Cheap: no ffmpeg, no tuner.
pub async fn check(http: &reqwest::Client, stored: &str) -> Result<(), String> {
    let (url, headers) = tachyon_livetv::m3u::split_stream_url(stored);
    let body = get_some(http, &url, &headers, 512 * 1024).await?;
    let text = String::from_utf8_lossy(&body);
    if !text.trim_start().starts_with("#EXTM3U") {
        // a plain stream (MPEG-TS and the like): some data is a start
        return if body.len() >= 188 * 8 {
            Ok(())
        } else {
            Err("sent almost nothing".into())
        };
    }
    let mut playlist_url = url.clone();
    let mut playlist = text.to_string();
    if playlist.contains("#EXT-X-STREAM-INF") {
        let v = uris(&playlist)
            .first()
            .map(|u| resolve(&playlist_url, u))
            .ok_or("no variants")?;
        let b = get_some(http, &v, &headers, 512 * 1024).await?;
        playlist = String::from_utf8_lossy(&b).to_string();
        playlist_url = v;
    }
    let seg = uris(&playlist)
        .last()
        .map(|u| resolve(&playlist_url, u))
        .ok_or("the playlist has no segments")?;
    let b = get_some(http, &seg, &headers, 64 * 1024).await?;
    if b.len() >= 188 * 4 {
        Ok(())
    } else {
        Err("the segment was empty".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scores_move_with_what_happens() {
        let s = next_score(None, true, Source::Play);
        assert!(s > 0.8 && s < 0.9);
        let mut s2 = s;
        for _ in 0..10 {
            s2 = next_score(Some(s2), true, Source::Check);
        }
        assert!(s2 > 0.9, "keeps working: green");
        let f = next_score(Some(s2), false, Source::Play);
        assert!(f > 0.6 && f < 0.9, "one failure: amber, not red ({f})");
        let mut r = f;
        for _ in 0..8 {
            r = next_score(Some(r), false, Source::Play);
        }
        assert!(r <= 0.1, "keeps failing: red ({r})");
        assert_eq!(label(0.95), "Works");
        assert_eq!(label(0.05), "Not working");
    }

    #[test]
    fn playlist_lines() {
        let p = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1\nlow/index.m3u8\n";
        assert_eq!(uris(p), vec!["low/index.m3u8"]);
        assert_eq!(
            resolve("https://a.b/x/master.m3u8", "low/index.m3u8"),
            "https://a.b/x/low/index.m3u8"
        );
    }
}
