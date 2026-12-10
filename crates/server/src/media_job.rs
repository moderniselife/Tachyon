//! Background jobs for music, photos and books: tag reading and (optional) online cover lookups.

use std::collections::HashMap;
use std::sync::Arc;

use tachyon_catalog::Catalog;
use tachyon_metadata::media_tagger::{lookup_forever, MediaTagger, TaggerConfig};
use tachyon_metadata::ArtStore;
use tachyon_source::Source;

#[derive(Debug, Clone, serde::Deserialize)]
pub struct MediaSettings {
    /// Read tags of music, photo and book libraries in the background.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Files tagged at the same time.
    #[serde(default = "two")]
    pub tag_workers: usize,
    /// Files tagged per minute (0 = no limit).
    #[serde(default = "rate")]
    pub files_per_minute: u32,
    /// Most megabytes read from a source to tag one file.
    #[serde(default = "budget")]
    pub read_budget_mb: u64,
    /// Look missing album and book covers up on MusicBrainz / Cover Art Archive / Open Library
    /// (one request a second; off by default because it talks to third parties).
    #[serde(default)]
    pub online_lookups: bool,
}

fn yes() -> bool {
    true
}
fn two() -> usize {
    2
}
fn rate() -> u32 {
    1200
}
fn budget() -> u64 {
    16
}

impl Default for MediaSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            tag_workers: 2,
            files_per_minute: 1200,
            read_budget_mb: 16,
            online_lookups: false,
        }
    }
}

pub fn spawn(
    cfg: &MediaSettings,
    catalog: Catalog,
    sources: HashMap<String, Arc<Source>>,
    art: ArtStore,
) {
    if !cfg.enabled {
        return;
    }
    let tagger = MediaTagger::new(
        catalog.clone(),
        sources,
        art.clone(),
        TaggerConfig {
            workers: cfg.tag_workers,
            files_per_minute: cfg.files_per_minute,
            read_budget: cfg.read_budget_mb << 20,
            max_attempts: 3,
        },
    );
    tokio::spawn(tagger.run_forever());
    tracing::info!("media tagger enabled");
    if cfg.online_lookups {
        let ua = format!(
            "Tachyon/{} (+https://github.com/moderniselife/tachyon)",
            env!("CARGO_PKG_VERSION")
        );
        match tachyon_media::lookup::Lookup::new(&ua, Default::default()) {
            Ok(l) => {
                tokio::spawn(lookup_forever(catalog, art, l));
                tracing::info!(
                    "online cover lookups enabled (MusicBrainz, Cover Art Archive, Open Library)"
                );
            }
            Err(e) => tracing::warn!("online lookups not started: {e}"),
        }
    }
}
