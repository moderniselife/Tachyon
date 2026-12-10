use std::path::PathBuf;

use chrono::{DateTime, Utc};
use futures::Stream;

use super::stream_from_channel;
use crate::error::{IngestError, Result};
use crate::event::FileEvent;
use crate::filter::{skip_dir, skip_file};

/// Recursively walk a local folder (a disk, a NAS share or a FUSE mount). Video files only; hidden
/// entries, `sample` folders and sample files are skipped. Symlinked folders are not followed
/// (no loops); symlinked files are. Paths are relative to `root`.
///
/// The walk runs on a blocking thread, so a hung mount stalls only this stream.
pub fn walk_local(
    root: PathBuf,
    source: String,
) -> impl Stream<Item = Result<FileEvent>> + Send + 'static {
    walk_local_with(root, source, skip_file)
}

/// [`walk_local`] with another file filter (`true` = skip), e.g. [`crate::filter::skip_file_any`].
pub fn walk_local_with(
    root: PathBuf,
    source: String,
    skip: fn(&str) -> bool,
) -> impl Stream<Item = Result<FileEvent>> + Send + 'static {
    let (tx, rx) = tokio::sync::mpsc::channel(1024);
    tokio::task::spawn_blocking(move || {
        let mut stack: Vec<(PathBuf, String)> = vec![(root.clone(), String::new())];
        while let Some((dir, rel)) = stack.pop() {
            let rd = match std::fs::read_dir(&dir) {
                Ok(rd) => rd,
                Err(e) => {
                    if tx
                        .blocking_send(Err(IngestError::walk(dir.display().to_string(), e)))
                        .is_err()
                    {
                        return;
                    }
                    continue;
                }
            };
            let mut entries: Vec<_> = rd.filter_map(|e| e.ok()).collect();
            entries.sort_by_key(|e| e.file_name());
            let mut subdirs = Vec::new();
            for e in entries {
                let name = e.file_name().to_string_lossy().into_owned();
                let Ok(ft) = e.file_type() else { continue };
                let child_rel = if rel.is_empty() {
                    name.clone()
                } else {
                    format!("{rel}/{name}")
                };
                if ft.is_dir() {
                    if !skip_dir(&name) {
                        subdirs.push((e.path(), child_rel));
                    }
                    continue;
                }
                if skip(&name) {
                    continue;
                }
                // files and symlinks to files; `metadata` follows the link
                let md = match std::fs::metadata(e.path()) {
                    Ok(m) if m.is_file() => m,
                    Ok(_) => continue,
                    Err(err) => {
                        if tx
                            .blocking_send(Err(IngestError::walk(
                                e.path().display().to_string(),
                                err,
                            )))
                            .is_err()
                        {
                            return;
                        }
                        continue;
                    }
                };
                let mtime = md.modified().ok().map(DateTime::<Utc>::from).and_then(|t| {
                    // whole seconds: the database keeps microseconds and sources rarely better
                    DateTime::from_timestamp(t.timestamp(), 0)
                });
                let mut ev = FileEvent::added(source.clone(), child_rel, Some(md.len()));
                ev.mtime = mtime;
                if tx.blocking_send(Ok(ev)).is_err() {
                    return;
                }
            }
            // depth-first, in name order
            stack.extend(subdirs.into_iter().rev());
        }
    });
    stream_from_channel(rx)
}
