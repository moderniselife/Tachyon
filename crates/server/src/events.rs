//! File events in (`POST /api/v1/events`) and the scheduled re-sync of every source.
//!
//! SchroDrive posts `{events: [{event: "added"|"changed"|"removed", path, size?, source?}]}`.
//! Paths may be relative to a source (with `source`) or absolute local paths, which are
//! mapped to a source by the `path_map` config. Callers are trusted on loopback, otherwise
//! they must send `X-Tachyon-Key: <ingest_key>`.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use serde::Deserialize;
use tachyon_ingest::{FileEvent, FileEventKind, Ingester};
use tachyon_source::SourceConfig;
use tokio::sync::Notify;

use crate::admin_hooks::Tasks;
use crate::indexer::{Indexer, Priority};

#[derive(Debug, Clone, Deserialize)]
pub struct PathMap {
    /// Absolute local prefix, e.g. "/home/joseph/schrodrive/realdebrid/".
    pub prefix: String,
    pub source: String,
}

#[derive(Clone)]
pub struct Events {
    pub ingester: Arc<Ingester>,
    pub indexer: Arc<Indexer>,
    pub key: Option<String>,
    pub map: Arc<Vec<PathMap>>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Body {
    Wrapped { events: Vec<FileEvent> },
    List(Vec<FileEvent>),
}

/// Map an absolute local path to (source, relative path) by the longest matching prefix.
pub fn map_path(map: &[PathMap], path: &str) -> Option<(String, String)> {
    map.iter()
        .filter(|m| {
            path.starts_with(m.prefix.trim_end_matches('/'))
                && path[m.prefix.trim_end_matches('/').len()..].starts_with('/')
        })
        .max_by_key(|m| m.prefix.len())
        .map(|m| {
            (
                m.source.clone(),
                path[m.prefix.trim_end_matches('/').len()..]
                    .trim_start_matches('/')
                    .to_string(),
            )
        })
}

async fn post_events(
    State(ev): State<Events>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(body): Json<Body>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    let trusted = crate::api::direct_local(&peer, &headers)
        || ev
            .key
            .as_deref()
            .is_some_and(|k| headers.get("x-tachyon-key").and_then(|v| v.to_str().ok()) == Some(k));
    if !trusted {
        return Err((StatusCode::UNAUTHORIZED, "X-Tachyon-Key required".into()));
    }
    let raw = match body {
        Body::Wrapped { events } | Body::List(events) => events,
    };
    let (stats, unmapped) = apply(&ev, raw)
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(
        serde_json::json!({ "stats": format!("{stats:?}"), "unmapped": unmapped }),
    ))
}

/// Maps, ingests and queues indexing for a batch of events (from the webhook or NATS). Returns
/// the ingest stats and how many events matched no `path_map` entry.
pub async fn apply(
    ev: &Events,
    raw: Vec<FileEvent>,
) -> Result<(tachyon_ingest::IngestStats, usize), tachyon_ingest::IngestError> {
    let mut events = Vec::with_capacity(raw.len());
    let mut unmapped = 0;
    for mut e in raw {
        // A full path (leading `/`, as SchroDrive sends on `tachyon.files.schrodrive`) is resolved
        // through `path_map`; source-relative paths never start with `/`.
        if e.source.is_empty() || e.path.starts_with('/') {
            match map_path(&ev.map, &e.path) {
                Some((s, p)) => {
                    e.source = s;
                    e.path = p;
                }
                None => {
                    unmapped += 1;
                    continue;
                }
            }
        }
        events.push(e);
    }
    let added: Vec<(String, String)> = events
        .iter()
        .filter(|e| e.kind != FileEventKind::Removed)
        .map(|e| (e.source.clone(), e.path.clone()))
        .collect();
    let stats = ev.ingester.ingest_events(events).await?;
    for (source, path) in added {
        let id: Option<i64> = sqlx::query_scalar(
            "SELECT f.id FROM files f JOIN sources s ON s.id = f.source_id WHERE s.name = $1 AND f.path = $2 AND f.state = 'available'",
        )
        .bind(&source)
        .bind(&path)
        .fetch_optional(ev.ingester.catalog().pool())
        .await
        .ok()
        .flatten();
        if let Some(id) = id {
            ev.indexer.push(Priority::New, id, &source, &path);
        }
    }
    Ok((stats, unmapped))
}

pub fn routes<S: Clone + Send + Sync + 'static>(ev: Events) -> Router<S> {
    Router::new()
        .route("/api/v1/events", post(post_events))
        .with_state(ev)
}

/// Walk every source on a schedule to catch anything no event told us about.
///
/// `every` of zero turns the schedule off (the admin panel's "run now" still works).
/// Progress is reported to `tasks`; `wake` starts a pass early.
/// A walk pace for a source: before each folder listing, wait (up to two minutes) while streams
/// are using more than half of the source's connections or the source is backing off after a
/// 429, so a reconcile never slows playback.
pub fn stream_pace(src: Option<Arc<tachyon_source::Source>>) -> Option<tachyon_ingest::Pace> {
    let src = src?;
    let told = src.clone();
    Some(tachyon_ingest::Pace(
        Arc::new(move || {
            let src = src.clone();
            Box::pin(async move {
                let want = src.config().max_connections.div_ceil(2);
                let started = std::time::Instant::now();
                // Also while the source is telling someone to slow down (429): its rate limit is
                // shared with playback, which matters more than a walk.
                while (src.free_connections() < want || src.health().backing_off_ms > 0)
                    && started.elapsed() < Duration::from_secs(120)
                {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                // Each folder listing is a request like any other: it comes out of the background
                // share of the source's request budget.
                tachyon_source::background(src.pace()).await;
                src.note_request();
            })
        }),
        Some(Arc::new(move || told.report_busy())),
    ))
}

pub fn spawn_reconcile(
    ingester: Arc<Ingester>,
    sources: Vec<SourceConfig>,
    live: std::collections::HashMap<String, Arc<tachyon_source::Source>>,
    every: Duration,
    tasks: Arc<Tasks>,
    wake: Arc<Notify>,
) {
    tokio::spawn(async move {
        // let the server settle before the first walk
        let settle = Duration::from_secs(600);
        if !every.is_zero() {
            tasks.schedule_at(
                "reconcile",
                chrono::Utc::now() + chrono::Duration::seconds(settle.as_secs() as i64),
            );
        }
        let mut wait = if every.is_zero() { None } else { Some(settle) };
        loop {
            match wait {
                Some(w) => {
                    tokio::select! { _ = tokio::time::sleep(w) => {} _ = wake.notified() => {} }
                }
                None => wake.notified().await,
            }
            tasks.start("reconcile");
            let (mut ok, mut failed) = (0, 0);
            for s in &sources {
                let t = std::time::Instant::now();
                match ingester
                    .sync_source_paced(s, stream_pace(live.get(&s.name).cloned()))
                    .await
                {
                    Ok(st) => {
                        ok += 1;
                        tracing::info!(source = %s.name, secs = t.elapsed().as_secs(), "reconciled: {st:?}")
                    }
                    Err(e) => {
                        failed += 1;
                        tracing::warn!(source = %s.name, "reconcile failed: {e}")
                    }
                }
            }
            tasks.finish("reconcile", format!("{ok} sources synced, {failed} failed"));
            wait = if every.is_zero() { None } else { Some(every) };
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_longest_prefix() {
        let map = vec![
            PathMap {
                prefix: "/home/joseph/schrodrive".into(),
                source: "mounts".into(),
            },
            PathMap {
                prefix: "/home/joseph/schrodrive/realdebrid/".into(),
                source: "rd".into(),
            },
        ];
        assert_eq!(
            map_path(
                &map,
                "/home/joseph/schrodrive/realdebrid/movies/A (2020)/a.mkv"
            ),
            Some(("rd".into(), "movies/A (2020)/a.mkv".into()))
        );
        assert_eq!(
            map_path(&map, "/home/joseph/schrodrive/torbox/x.mkv"),
            Some(("mounts".into(), "torbox/x.mkv".into()))
        );
        assert_eq!(
            map_path(&map, "/home/joseph/schrodrivex/a.mkv"),
            None,
            "whole segments only"
        );
        assert_eq!(map_path(&map, "/elsewhere/a.mkv"), None);
    }
}
