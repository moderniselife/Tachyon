//! Open indexes: the few parts of a media file a player reads to open it.
//!
//! Opening a Matroska file means reading its header (EBML header, segment
//! info, tracks, anything before the first cluster) and then everything its
//! SeekHead points to: the Cues (seek index), tags, chapters. An MP4 needs its
//! `moov` box, which is often at the end. On a source that takes seconds per
//! request, those scattered reads are most of the wait before the first
//! frame. An `OpenIndex` holds exactly those byte ranges so they can be
//! served from local disk; everything else streams from the source.

mod mkv;
mod mp4;

pub use mkv::keyframe_times as mkv_keyframe_times;

use async_trait::async_trait;
use bytes::Bytes;
use serde::{Deserialize, Serialize};

/// Reads byte ranges of one file.
#[async_trait]
pub trait RangeRead: Send + Sync {
    async fn read_at(&self, offset: u64, len: usize) -> anyhow::Result<Bytes>;

    /// The first `len` bytes and, when the source says, the file's total size
    /// (saves asking for the size separately).
    async fn read_head(&self, len: usize) -> anyhow::Result<(Bytes, Option<u64>)> {
        Ok((self.read_at(0, len).await?, None))
    }
}

/// How much media to keep after the header (the start chunk).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StartChunk {
    None,
    Bytes(u64),
    /// Seconds of media at the file's average bitrate (2-64 MB).
    Seconds(f64),
}

impl StartChunk {
    pub fn bytes(&self, media_bytes: u64, duration_ms: Option<u64>) -> u64 {
        let b = match *self {
            StartChunk::None => 0,
            StartChunk::Bytes(b) => b,
            StartChunk::Seconds(s) if s > 0.0 => match duration_ms {
                Some(ms) if ms > 1000 => {
                    ((media_bytes as f64 * s * 1000.0 / ms as f64) as u64).clamp(2 << 20, 64 << 20)
                }
                _ => 8 << 20,
            },
            StartChunk::Seconds(_) => 0,
        };
        b.min(media_bytes)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Format {
    Matroska,
    Mp4,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    /// "video", "audio", "subtitle" or "other".
    pub kind: String,
    pub codec: String,
}

#[derive(Debug, Clone)]
pub struct OpenIndex {
    pub format: Format,
    pub size: u64,
    /// Byte ranges a player reads to open the file, sorted and merged.
    pub ranges: Vec<(u64, Bytes)>,
    /// Where the media data starts (first cluster, or `mdat` payload).
    pub media_start: u64,
    pub duration_ms: Option<u64>,
    pub tracks: Vec<Track>,
    /// Media right after the header, when asked for (see `StartChunk`).
    pub start_chunk: Option<Bytes>,
    /// Range requests made to build it.
    pub reads: u32,
}

impl OpenIndex {
    pub fn bytes(&self) -> u64 {
        self.ranges.iter().map(|(_, b)| b.len() as u64).sum()
    }
}

/// The first read: big enough for nearly every header in one round trip.
pub const HEAD_BYTES: usize = 512 * 1024;
/// Most of a single element kept in the index (fonts attached to anime can be large).
pub const MAX_ELEMENT: u64 = 64 * 1024 * 1024;

/// Reads through what's already been fetched from the start of the file,
/// then the source. A read that runs past the fetched prefix fetches only the
/// missing part and extends the prefix, so the header is never fetched twice.
pub(crate) struct Reader<'a> {
    r: &'a dyn RangeRead,
    pub head: Bytes,
    pub size: u64,
    pub reads: u32,
}

impl<'a> Reader<'a> {
    pub async fn read(&mut self, offset: u64, len: usize) -> anyhow::Result<Bytes> {
        let len = len.min(self.size.saturating_sub(offset) as usize);
        let end = offset as usize + len;
        let have = self.head.len();
        if end <= have {
            return Ok(self.head.slice(offset as usize..end));
        }
        self.reads += 1;
        if offset as usize <= have {
            // Extend the prefix with just the missing part
            let rest = self.r.read_at(have as u64, end - have).await?;
            let mut joined = Vec::with_capacity(have + rest.len());
            joined.extend_from_slice(&self.head);
            joined.extend_from_slice(&rest);
            self.head = Bytes::from(joined);
            return Ok(self.head.slice(offset as usize..end.min(self.head.len())));
        }
        self.r.read_at(offset, len).await
    }

    /// Several reads at once (each a request), in the order given.
    pub async fn read_many(&mut self, ranges: &[(u64, usize)]) -> anyhow::Result<Vec<Bytes>> {
        let size = self.size;
        let r = self.r;
        let futs = ranges.iter().map(|&(o, l)| async move {
            r.read_at(o, l.min(size.saturating_sub(o) as usize)).await
        });
        self.reads += ranges.len() as u32;
        futures::future::try_join_all(futs).await
    }
}

/// Builds the open index of a file of `size` bytes.
pub async fn open_index(r: &dyn RangeRead, size: u64) -> anyhow::Result<OpenIndex> {
    open_index_with(r, Some(size), StartChunk::None).await
}

/// Builds the open index, learning the size from the first read when not given,
/// and fetching a start chunk in the same request as the header where it can.
pub async fn open_index_with(
    r: &dyn RangeRead,
    size: Option<u64>,
    chunk: StartChunk,
) -> anyhow::Result<OpenIndex> {
    let (head, total) = match size {
        Some(s) => (r.read_at(0, (s as usize).min(HEAD_BYTES)).await?, Some(s)),
        None => r.read_head(HEAD_BYTES).await?,
    };
    let size =
        total.ok_or_else(|| anyhow::anyhow!("the source did not say how big the file is"))?;
    let mut rd = Reader {
        r,
        head: head.clone(),
        size,
        reads: 1,
    };
    let mut idx = if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        mkv::index(&mut rd, chunk).await?
    } else if head.len() >= 8
        && matches!(
            &head[4..8],
            b"ftyp" | b"moov" | b"free" | b"skip" | b"wide" | b"mdat"
        )
    {
        mp4::index(&mut rd, chunk).await?
    } else {
        OpenIndex {
            format: Format::Unknown,
            size,
            ranges: vec![(0, head)],
            media_start: 0,
            duration_ms: None,
            tracks: vec![],
            start_chunk: None,
            reads: 0,
        }
    };
    idx.reads = rd.reads;
    idx.ranges = merge(std::mem::take(&mut idx.ranges));
    Ok(idx)
}

/// Sorts ranges and joins the ones that touch or overlap.
pub fn merge(mut ranges: Vec<(u64, Bytes)>) -> Vec<(u64, Bytes)> {
    ranges.retain(|(_, b)| !b.is_empty());
    ranges.sort_by_key(|(o, _)| *o);
    let mut out: Vec<(u64, Bytes)> = Vec::with_capacity(ranges.len());
    for (off, data) in ranges {
        if let Some((last_off, last)) = out.last_mut() {
            let last_end = *last_off + last.len() as u64;
            if off <= last_end {
                let end = off + data.len() as u64;
                if end > last_end {
                    let mut joined = Vec::with_capacity((end - *last_off) as usize);
                    joined.extend_from_slice(last);
                    joined.extend_from_slice(&data[(last_end - off) as usize..]);
                    *last = Bytes::from(joined);
                }
                continue;
            }
        }
        out.push((off, data));
    }
    out
}

#[cfg(test)]
pub(crate) mod testutil {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    pub struct Mem {
        pub data: Vec<u8>,
        pub reads: AtomicU32,
    }

    impl Mem {
        pub fn new(data: Vec<u8>) -> Self {
            Self {
                data,
                reads: AtomicU32::new(0),
            }
        }
    }

    #[async_trait]
    impl RangeRead for Mem {
        async fn read_at(&self, offset: u64, len: usize) -> anyhow::Result<Bytes> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            let s = offset as usize;
            let e = (s + len).min(self.data.len());
            Ok(Bytes::copy_from_slice(&self.data[s..e]))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_joins_overlapping_and_touching_ranges() {
        let r = merge(vec![
            (10, Bytes::from_static(b"klmno")),
            (0, Bytes::from_static(b"abcde")),
            (5, Bytes::from_static(b"fghij")),
            (100, Bytes::from_static(b"z")),
            (12, Bytes::from_static(b"mn")),
        ]);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0], (0, Bytes::from_static(b"abcdefghijklmno")));
        assert_eq!(r[1], (100, Bytes::from_static(b"z")));
    }
}
