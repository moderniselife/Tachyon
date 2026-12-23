//! Ingest pipeline for Tachyon: walk sources, parse release names, build the title hierarchy.
//!
//! ```ignore
//! let ingester = Ingester::new(catalog);
//! // bulk: walk a source and ingest what it finds
//! ingester.sync_source(&source_config).await?;
//! // live: events from NATS JetStream `tachyon.files.<source>`
//! let ev = decode_nats_message(subject, payload)?;
//! ingester.ingest_events(vec![ev]).await?;
//! ```

pub mod courses;
mod error;
mod event;
pub mod filter;
mod ingester;
pub mod loose_extras;
pub mod plan;
pub mod rules;
mod walk;

pub use error::{IngestError, Result};
pub use event::{
    decode_nats_message, decode_nats_payload, source_from_subject, subject_for_source, FileEvent,
    FileEventKind,
};
pub use ingester::{CourseConversion, IngestConfig, IngestStats, Ingester};
pub use rules::LibraryRules;
pub use walk::{
    parse_list_line, parse_multistatus, source_config_from_row, walk_local, walk_local_with,
    walk_path_list, walk_path_list_file, walk_source, walk_source_all, walk_source_all_paced,
    walk_webdav, DavEntry, Pace, WebDavConfig,
};
