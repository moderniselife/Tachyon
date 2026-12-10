//! Walkers: turn a source into a stream of [`FileEvent`]s.

mod list;
mod local;
mod webdav;

use futures::stream::BoxStream;
use tachyon_source::{SourceConfig, SourceKind};

use crate::error::{IngestError, Result};
use crate::event::FileEvent;

pub use list::{parse_list_line, walk_path_list, walk_path_list_file};
pub use local::{walk_local, walk_local_with};
pub use webdav::{parse_multistatus, walk_webdav, DavEntry, Pace, WebDavConfig};

/// Walk a source by its config: a local folder, or a WebDAV server (PROPFIND, depth 1,
/// recursive). Every item is a file event or a non-fatal error for one folder.
pub fn walk_source(cfg: &SourceConfig) -> Result<BoxStream<'static, Result<FileEvent>>> {
    match cfg.kind {
        SourceKind::Local => {
            let root = cfg
                .root
                .clone()
                .ok_or_else(|| IngestError::Config(format!("{}: root is required", cfg.name)))?;
            Ok(Box::pin(walk_local(root, cfg.name.clone())))
        }
        SourceKind::Http => {
            let dav = WebDavConfig::from_source(cfg)?;
            Ok(Box::pin(walk_webdav(cfg.name.clone(), dav)))
        }
    }
}

/// [`walk_source`] reporting every kind of media file (video, audio, photos, books), for syncing
/// sources that feed libraries of any kind.
pub fn walk_source_all(cfg: &SourceConfig) -> Result<BoxStream<'static, Result<FileEvent>>> {
    walk_source_all_paced(cfg, None)
}

/// [`walk_source_all`] that awaits `pace` before each WebDAV folder listing.
pub fn walk_source_all_paced(
    cfg: &SourceConfig,
    pace: Option<Pace>,
) -> Result<BoxStream<'static, Result<FileEvent>>> {
    match cfg.kind {
        SourceKind::Local => {
            let root = cfg
                .root
                .clone()
                .ok_or_else(|| IngestError::Config(format!("{}: root is required", cfg.name)))?;
            Ok(Box::pin(walk_local_with(
                root,
                cfg.name.clone(),
                crate::filter::skip_file_any,
            )))
        }
        SourceKind::Http => {
            let mut dav = WebDavConfig::from_source(cfg)?;
            dav.all_media = true;
            dav.pace = pace;
            Ok(Box::pin(walk_webdav(cfg.name.clone(), dav)))
        }
    }
}

/// Build a [`SourceConfig`] from a catalog source row: its `config` json plus the row's name and kind.
pub fn source_config_from_row(row: &tachyon_catalog::Source) -> Result<SourceConfig> {
    let mut v = row.config.clone();
    let obj = v
        .as_object_mut()
        .ok_or_else(|| IngestError::Config(format!("{}: config is not an object", row.name)))?;
    obj.insert("name".into(), row.name.clone().into());
    obj.insert("kind".into(), row.kind.as_str().into());
    if row.kind == tachyon_catalog::SourceKind::Http && !obj.contains_key("base_url") {
        if let Some(u) = obj.get("url").cloned() {
            obj.insert("base_url".into(), u);
        }
    }
    serde_json::from_value(v).map_err(|e| IngestError::Config(format!("{}: {e}", row.name)))
}

pub(crate) fn stream_from_channel<T: Send + 'static>(
    rx: tokio::sync::mpsc::Receiver<T>,
) -> impl futures::Stream<Item = T> + Send + 'static {
    futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|v| (v, rx)) })
}
