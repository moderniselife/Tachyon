//! Metadata for the Tachyon catalog: the artwork store, the Plex migration importer and the TMDB
//! provider. See the crate README.

pub mod anilist;
pub mod art;
pub mod config;
pub mod deepen;
pub mod enrich;
pub mod fanart;
pub mod locks;
pub mod media_tagger;
pub mod nfo;
pub mod omdb;
pub mod palette;
pub mod plex;
pub mod plex_import;
pub mod tmdb;
pub mod variants;
pub mod worker;

pub use art::{ArtError, ArtStore, Variant};
pub use config::{MetadataConfig, PathRule};
pub use enrich::{Enricher, Outcome};
pub use plex::PlexClient;
pub use plex_import::{ImportOptions, ImportStats, PlexImporter};
pub use tmdb::TmdbClient;
pub use worker::{Progress, WorkerConfig};
