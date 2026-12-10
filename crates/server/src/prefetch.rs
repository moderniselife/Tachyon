//! A file's head and tail fetched together, so building its open index costs one round trip
//! (the two requests run in parallel) instead of one per box or element walked.
//!
//! Slow providers answer every new range request after ten seconds or more, so the number of
//! requests in a row is what a cold start costs, not the bytes. The container walkers read the
//! first bytes, then jump to the end (an mp4's `moov`, a mkv's cues): both are in hand already.

use bytes::Bytes;
use std::sync::Arc;
use tachyon_container::RangeRead;
use tachyon_source::Source;

/// How much of the end of a file is fetched with its start (mkv cues, mp4 moov).
pub const TAIL_BYTES: u64 = 4 << 20;
/// Room for a file's header (about 1 MB) when sizing the head read.
pub const HEAD_GUESS: u64 = 1 << 20;

pub struct Prefetch {
    source: Arc<Source>,
    path: String,
    pub size: u64,
    head: Bytes,
    tail: Option<(u64, Bytes)>,
}

impl Prefetch {
    /// Reads `head_len` bytes from the start and the last `TAIL_BYTES` at once. None when the
    /// source says the file is not `size` bytes (the catalog is out of date): the caller reads it plainly.
    pub async fn fetch(
        source: Arc<Source>,
        path: &str,
        size: u64,
        head_len: u64,
    ) -> anyhow::Result<Option<Self>> {
        let head_len = head_len.min(size);
        let tail_at = size.saturating_sub(TAIL_BYTES).max(head_len);
        let head_fut = source.read_with_total(path, 0, head_len as usize);
        let (head, total, tail) = if tail_at < size {
            let tail_fut = source.read(path, tail_at, (size - tail_at) as usize);
            let (h, t) = tokio::join!(head_fut, tail_fut);
            let (h, total) = h?;
            (h, total, Some((tail_at, t?)))
        } else {
            let (h, total) = head_fut.await?;
            (h, total, None)
        };
        if total.is_some_and(|t| t != size) || (head.len() as u64) < head_len {
            return Ok(None);
        }
        tracing::debug!(
            path,
            head = head.len(),
            tail = tail.as_ref().map(|t| t.1.len()).unwrap_or(0),
            "prefetched head and tail together"
        );
        Ok(Some(Self {
            source,
            path: path.to_string(),
            size,
            head,
            tail,
        }))
    }
}

#[async_trait::async_trait]
impl RangeRead for Prefetch {
    async fn read_at(&self, offset: u64, len: usize) -> anyhow::Result<Bytes> {
        let end = offset + len as u64;
        if end <= self.head.len() as u64 {
            return Ok(self.head.slice(offset as usize..end as usize));
        }
        if let Some((at, data)) = &self.tail {
            if offset >= *at && end <= at + data.len() as u64 {
                return Ok(data.slice((offset - at) as usize..(end - at) as usize));
            }
        }
        Ok(self.source.read(&self.path, offset, len).await?)
    }

    async fn read_head(&self, len: usize) -> anyhow::Result<(Bytes, Option<u64>)> {
        Ok((self.head.slice(..len.min(self.head.len())), Some(self.size)))
    }
}
