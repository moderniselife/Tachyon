use std::path::Path;

use futures::Stream;
use tokio::io::{AsyncBufReadExt, BufReader};

use super::stream_from_channel;
use crate::error::{IngestError, Result};
use crate::event::FileEvent;
use crate::filter::{clean_path, skip_path_any};

/// Parse one line of a path list: `path`, or `size<TAB>path`. Blank lines and `#` comments give
/// `None`. Backslashes and a leading `./` or `/` are normalised away. Lines that are not media
/// (video, audio, photos or books), are hidden, or are video samples also give `None`; the
/// ingester then keeps only what the file's library takes.
pub fn parse_list_line(line: &str) -> Option<(Option<u64>, String)> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.trim().is_empty() || line.trim_start().starts_with('#') {
        return None;
    }
    let (size, path) = match line.split_once('\t') {
        Some((a, rest)) => match a.trim().parse::<u64>() {
            Ok(n) => (Some(n), rest),
            Err(_) => (None, line),
        },
        None => (None, line),
    };
    let path = clean_path(path.trim_matches(|c| c == '\t' || c == ' ').trim());
    if path.is_empty() || skip_path_any(&path) {
        return None;
    }
    Some((size, path))
}

/// Read a path list (one path per line, optionally `size<TAB>path`) from any async reader, for
/// bulk import. Events are `Added`.
pub fn walk_path_list<R>(
    source: String,
    reader: R,
) -> impl Stream<Item = Result<FileEvent>> + Send + 'static
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    let (tx, rx) = tokio::sync::mpsc::channel(1024);
    tokio::spawn(async move {
        let mut lines = BufReader::new(reader).lines();
        loop {
            match lines.next_line().await {
                Ok(Some(l)) => {
                    if let Some((size, path)) = parse_list_line(&l) {
                        if tx
                            .send(Ok(FileEvent::added(source.clone(), path, size)))
                            .await
                            .is_err()
                        {
                            return;
                        }
                    }
                }
                Ok(None) => return,
                Err(e) => {
                    let _ = tx.send(Err(IngestError::walk("path list", e))).await;
                    return;
                }
            }
        }
    });
    stream_from_channel(rx)
}

/// [`walk_path_list`] over a file.
pub fn walk_path_list_file(
    source: String,
    file: &Path,
) -> impl Stream<Item = Result<FileEvent>> + Send + 'static {
    let file = file.to_path_buf();
    let (tx, rx) = tokio::sync::mpsc::channel(1024);
    tokio::spawn(async move {
        match tokio::fs::File::open(&file).await {
            Ok(f) => {
                use futures::StreamExt;
                let mut s = Box::pin(walk_path_list(source, f));
                while let Some(item) = s.next().await {
                    if tx.send(item).await.is_err() {
                        return;
                    }
                }
            }
            Err(e) => {
                let _ = tx
                    .send(Err(IngestError::walk(file.display().to_string(), e)))
                    .await;
            }
        }
    });
    stream_from_channel(rx)
}
