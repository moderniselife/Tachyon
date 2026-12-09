//! Postgres catalog for Tachyon: sources, files, titles, streams, index entries, watch
//! state and the ingest event queue. See the crate README for the schema and scaling notes.
//!
//! All queries use the runtime `sqlx::query` API, so building needs no database.

mod catalog;
mod error;
mod ingest;
mod media;
mod merge;
mod model;
mod quality;

pub use merge::merge_titles;
pub use catalog::{sort_name_of, Catalog};
pub use error::{is_contention, Error, Result};
pub use ingest::TopLevelRow;
pub use media::*;
pub use model::*;
pub use quality::*;

/// The embedded migrations, in `migrations/`.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");
