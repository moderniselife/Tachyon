//! `tachyon metadata …`: Plex import, TMDB refresh and status.

use std::time::Instant;

use tachyon_catalog::Catalog;
use tachyon_metadata::{ArtStore, ImportOptions, Outcome, PlexClient, PlexImporter};

use crate::{Config, MetadataCmd};

pub async fn run(catalog: Catalog, cfg: &Config, cmd: MetadataCmd) -> anyhow::Result<()> {
    let art = ArtStore::new(cfg.art_dir())?;
    match cmd {
        MetadataCmd::PlexImport { profile, dry_run } => {
            plex_import(catalog, cfg, art, profile, dry_run).await
        }
        MetadataCmd::Refresh { title, all } => refresh(catalog, cfg, art, title, all).await,
        MetadataCmd::Status => status(catalog, cfg).await,
    }
}

async fn plex_import(
    catalog: Catalog,
    cfg: &Config,
    art: ArtStore,
    profile: Option<String>,
    dry_run: bool,
) -> anyhow::Result<()> {
    let url = cfg
        .plex_url
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("set plex_url in the config"))?;
    let token = cfg
        .plex_token
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("set plex_token in the config"))?;
    if cfg.plex_path_rules.is_empty() {
        eprintln!(
            "note: no [[plex_path_rules]] configured; items can only match by id or name + year"
        );
    }
    let plex = PlexClient::new(url, token)?;
    let importer = PlexImporter::new(
        catalog.pool().clone(),
        plex,
        art,
        cfg.plex_path_rules.clone(),
        ImportOptions { profile, dry_run },
    );
    let t0 = Instant::now();
    let s = importer.run().await?;
    println!(
        "{}done in {:.1}s: {} items | matched {} (path {}, id {}, name {}), unmatched {} | updated {} | tmdb id conflicts {} | art {} stored, {} failed | watch states {}",
        if dry_run { "dry run, nothing written; " } else { "" },
        t0.elapsed().as_secs_f64(),
        s.items,
        s.matched(),
        s.matched_by_path,
        s.matched_by_id,
        s.matched_by_name,
        s.unmatched,
        s.updated,
        s.tmdb_conflicts,
        s.art_stored,
        s.art_failed,
        s.watch_states
    );
    Ok(())
}

async fn refresh(
    catalog: Catalog,
    cfg: &Config,
    art: ArtStore,
    title: Option<i64>,
    all: bool,
) -> anyhow::Result<()> {
    let enricher = cfg
        .metadata()
        .enricher(catalog.pool().clone(), art)?
        .ok_or_else(|| anyhow::anyhow!("set tmdb_api_key in the config"))?;
    let ids: Vec<i64> = match (title, all) {
        (Some(id), _) => vec![enricher
            .root_of(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("no movie or show for title {id}"))?],
        (None, true) => sqlx::query_scalar(
            "SELECT id FROM titles WHERE kind IN ('movie', 'show') ORDER BY added_at DESC, id DESC",
        )
        .fetch_all(catalog.pool())
        .await?,
        (None, false) => {
            let mut all = Vec::new();
            loop {
                let more = enricher.pending(1000, &all).await?;
                if more.is_empty() {
                    break;
                }
                all.extend(more);
            }
            all
        }
    };
    println!("refreshing {} title(s)", ids.len());
    let (mut matched, mut missed, mut failed) = (0, 0, 0);
    for (n, id) in ids.iter().enumerate() {
        match enricher.enrich_title(*id).await {
            Ok(Outcome::Matched { .. }) => matched += 1,
            Ok(_) => missed += 1,
            Err(e) => {
                failed += 1;
                eprintln!("title {id}: {e}");
            }
        }
        if (n + 1) % 50 == 0 {
            println!(
                "{}/{}: {matched} matched, {missed} unmatched, {failed} failed",
                n + 1,
                ids.len()
            );
        }
    }
    println!("done: {matched} matched, {missed} unmatched, {failed} failed");
    Ok(())
}

async fn status(catalog: Catalog, cfg: &Config) -> anyhow::Result<()> {
    let (done, total): (i64, i64) = tachyon_metadata::enrich::counts(catalog.pool()).await?;
    let (poster, overview, tmdb, plex): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE metadata ? 'poster'), count(*) FILTER (WHERE overview IS NOT NULL AND overview <> ''),
                count(*) FILTER (WHERE tmdb_id IS NOT NULL), count(*) FILTER (WHERE metadata ? 'plexKey')
         FROM titles WHERE kind IN ('movie', 'show')",
    )
    .fetch_one(catalog.pool())
    .await?;
    let (eps, ep_thumb): (i64, i64) = sqlx::query_as("SELECT count(*), count(*) FILTER (WHERE metadata ? 'thumb') FROM titles WHERE kind = 'episode'").fetch_one(catalog.pool()).await?;
    let watch: i64 = sqlx::query_scalar("SELECT count(*) FROM watch_state")
        .fetch_one(catalog.pool())
        .await?;
    println!("movies and shows: {total}");
    println!("  enriched from TMDB: {done}");
    println!("  with a tmdb id:     {tmdb}");
    println!("  with an overview:   {overview}");
    println!("  with a poster:      {poster}");
    println!("  imported from Plex: {plex}");
    println!("episodes: {eps} ({ep_thumb} with a still)");
    println!("watch states: {watch}");
    println!("art dir: {}", cfg.art_dir().display());
    println!(
        "tmdb: {}, plex: {}",
        if cfg.tmdb_api_key.is_some() {
            "configured"
        } else {
            "not configured"
        },
        if cfg.plex_url.is_some() {
            "configured"
        } else {
            "not configured"
        }
    );
    Ok(())
}
