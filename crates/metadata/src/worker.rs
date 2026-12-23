//! Background TMDB enrichment: continuously, newest titles first, with a small budget.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use sqlx::PgPool;

use crate::enrich::{counts, Enricher, Outcome};

/// Shared progress of enrichment, read by `/api/v1/status`.
#[derive(Debug, Default)]
pub struct Progress {
    done: AtomicU64,
    total: AtomicU64,
}

impl Progress {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn set(&self, done: u64, total: u64) {
        self.done.store(done, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }

    /// `(done, total)`
    pub fn get(&self) -> (u64, u64) {
        (
            self.done.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
        )
    }

    /// Refresh from the catalog.
    pub async fn refresh(&self, pool: &PgPool) -> Result<(), sqlx::Error> {
        let (d, t) = counts(pool).await?;
        self.set(d.max(0) as u64, t.max(0) as u64);
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct WorkerConfig {
    /// Titles taken per round.
    pub batch: i64,
    /// Pause between rounds while there is work.
    pub busy_pause: Duration,
    /// Pause when everything is enriched.
    pub idle_pause: Duration,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            batch: 24,
            busy_pause: Duration::from_millis(250),
            idle_pause: Duration::from_secs(300),
        }
    }
}

/// One round: enrich up to `batch` pending titles. Returns how many were attempted.
/// Titles that fail are added to `failed` so the next round moves on to others.
pub async fn run_once(
    e: &Enricher,
    batch: i64,
    failed: &mut Vec<i64>,
) -> Result<usize, sqlx::Error> {
    use futures::StreamExt;
    let ids = e.pending(batch, failed).await?;
    // A few at a time: most of each one is waiting on TMDB and art downloads, and the TMDB client
    // keeps the shared request rate within its limit.
    let results: Vec<(i64, Result<Outcome, crate::enrich::EnrichError>)> =
        futures::stream::iter(ids.iter().copied())
            .map(|id| async move { (id, e.enrich_title(id).await) })
            .buffer_unordered(CONCURRENCY)
            .collect()
            .await;
    for (id, r) in results {
        match r {
            Ok(Outcome::Matched { tmdb_id }) => {
                tracing::debug!("enriched title {id} (tmdb {tmdb_id})")
            }
            Ok(_) => tracing::debug!("no tmdb match for title {id}"),
            Err(err) => {
                tracing::warn!("enriching title {id}: {err}");
                failed.push(id);
            }
        }
    }
    Ok(ids.len())
}

/// Titles enriched at once.
const CONCURRENCY: usize = 6;

/// Run until the task is dropped.
pub async fn run_forever(e: Enricher, pool: PgPool, progress: Arc<Progress>, cfg: WorkerConfig) {
    let mut failed: Vec<i64> = Vec::new();
    loop {
        let n = match run_once(&e, cfg.batch, &mut failed).await {
            Ok(n) => n,
            Err(err) => {
                tracing::warn!("metadata worker: {err}");
                tokio::time::sleep(cfg.idle_pause.min(Duration::from_secs(60))).await;
                continue;
            }
        };
        if let Err(err) = progress.refresh(&pool).await {
            tracing::warn!("metadata progress: {err}");
        }
        if let Err(err) = e.merge_flagged_duplicates(200).await {
            tracing::warn!("metadata duplicate merge: {err}");
        }
        if let Err(err) = e.repair_site_prefixed_names(200).await {
            tracing::warn!("metadata site-name repair: {err}");
        }
        if let Err(err) = e.merge_leftover_duplicates(200).await {
            tracing::warn!("metadata leftover duplicate merge: {err}");
        }
        // People, ratings, logos and anime numbering: after titles, in small steps.
        let extra = match e.run_extras(cfg.batch).await {
            Ok(x) => x,
            Err(err) => {
                tracing::warn!("metadata extras: {err}");
                0
            }
        };
        if n == 0 && extra == 0 {
            // Retry failures after the idle pause.
            failed.clear();
            e.reset_failures();
            tokio::time::sleep(cfg.idle_pause).await;
        } else {
            tokio::time::sleep(cfg.busy_pause).await;
        }
    }
}
