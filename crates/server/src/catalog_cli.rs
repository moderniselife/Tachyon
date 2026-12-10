//! `tachyon library …` and `tachyon ingest …`: set up libraries and fill the catalog.

use std::path::Path;
use std::time::Instant;

use futures::StreamExt;
use tachyon_catalog::{Catalog, LibraryKind, SourceKind};
use tachyon_ingest::{walk_path_list_file, IngestConfig, IngestStats, Ingester};
use tachyon_source::{SourceConfig, SourceKind as CfgKind};

/// Make sure every configured source has a catalog row (no secrets stored).
pub async fn register_sources(catalog: &Catalog, sources: &[SourceConfig]) -> anyhow::Result<()> {
    for s in sources {
        let (kind, config) = match s.kind {
            CfgKind::Http => (
                SourceKind::Http,
                serde_json::json!({ "base_url": s.base_url }),
            ),
            CfgKind::Local => (SourceKind::Local, serde_json::json!({ "root": s.root })),
        };
        catalog.upsert_source(&s.name, kind, &config).await?;
    }
    Ok(())
}

pub async fn add_library(
    catalog: &Catalog,
    name: &str,
    kind: &str,
    prefixes: &[String],
    sources: &[String],
) -> anyhow::Result<()> {
    let kind: LibraryKind = kind.parse().map_err(|e: String| anyhow::anyhow!(e))?;
    let mut rule = serde_json::json!({ "path_prefixes": prefixes });
    if !sources.is_empty() {
        rule["sources"] = serde_json::json!(sources);
    }
    let id = catalog
        .upsert_library(name, kind, &serde_json::json!({ "rules": [rule] }))
        .await?;
    println!(
        "library {name} (id {}) rules: prefixes {prefixes:?} sources {sources:?}",
        id.0
    );
    Ok(())
}

fn add(total: &mut IngestStats, s: &IngestStats) {
    total.events += s.events;
    total.added += s.added;
    total.changed += s.changed;
    total.relinked += s.relinked;
    total.unchanged += s.unchanged;
    total.removed += s.removed;
    total.skipped += s.skipped;
    total.unmatched += s.unmatched;
    total.failed += s.failed;
    total.media += s.media;
}

/// Ingest a source: from a path list (`path` or `size<TAB>path` per line) or by walking it.
pub async fn ingest(
    catalog: Catalog,
    cfg: &SourceConfig,
    list: Option<&Path>,
    batch: usize,
) -> anyhow::Result<()> {
    let ingester = Ingester::with_config(catalog, IngestConfig { batch_size: batch });
    ingester.refresh_libraries().await?;
    let t0 = Instant::now();
    let stats = match list {
        Some(list) => {
            let mut total = IngestStats::default();
            let mut chunks = Box::pin(walk_path_list_file(cfg.name.clone(), list).chunks(20_000));
            while let Some(chunk) = chunks.next().await {
                let events: Vec<_> = chunk
                    .into_iter()
                    .filter_map(|e| e.map_err(|e| eprintln!("skip: {e}")).ok())
                    .collect();
                let s = ingester.ingest_events(events).await?;
                add(&mut total, &s);
                let secs = t0.elapsed().as_secs_f64().max(0.001);
                println!(
                    "{} events | +{} new, {} changed, {} unchanged, {} skipped, {} unmatched, {} failed | {:.0}/s",
                    total.events, total.added, total.changed, total.unchanged, total.skipped, total.unmatched, total.failed,
                    total.events as f64 / secs
                );
            }
            total
        }
        None => ingester.sync_source(cfg).await?,
    };
    println!("done in {:.1}s: {stats:?}", t0.elapsed().as_secs_f64());
    Ok(())
}
