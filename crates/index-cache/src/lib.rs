//! Open-index cache: each file's open index (and optional start chunk) on
//! local disk, so a player can open the file without touching its source.
//!
//! One entry per file, named by a hash of source and path:
//! `TCHX1\n`, a little-endian u32 length, a JSON header, then the bytes of
//! every range back to back. Entries are small (header plus seek index, about
//! 0.2-2 MB) and written atomically (temp file, then rename).

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tachyon_container::{Format, OpenIndex, Track};

const MAGIC: &[u8] = b"TCHX1\n";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Meta {
    pub source: String,
    pub path: String,
    pub size: u64,
    pub format: Format,
    pub media_start: u64,
    pub duration_ms: Option<u64>,
    pub tracks: Vec<Track>,
    /// (offset, length) of each cached range, in file order.
    pub ranges: Vec<(u64, u64)>,
    /// Bytes from `media_start` included as the start chunk (0 = none).
    pub start_chunk: u64,
    /// Unix seconds when written.
    pub written_at: u64,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub meta: Meta,
    pub ranges: Vec<(u64, Bytes)>,
}

impl Entry {
    pub fn from_index(
        source: &str,
        path: &str,
        idx: &OpenIndex,
        start_chunk: Option<Bytes>,
    ) -> Self {
        let mut ranges = idx.ranges.clone();
        let chunk_len = start_chunk.as_ref().map(|c| c.len() as u64).unwrap_or(0);
        if let Some(c) = start_chunk {
            ranges.push((idx.media_start, c));
            ranges = tachyon_container::merge(ranges);
        }
        let meta = Meta {
            source: source.into(),
            path: path.into(),
            size: idx.size,
            format: idx.format,
            media_start: idx.media_start,
            duration_ms: idx.duration_ms,
            tracks: idx.tracks.clone(),
            ranges: ranges.iter().map(|(o, b)| (*o, b.len() as u64)).collect(),
            start_chunk: chunk_len,
            written_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
        };
        Self { meta, ranges }
    }

    pub fn bytes(&self) -> u64 {
        self.meta.ranges.iter().map(|(_, l)| l).sum()
    }

    /// The cached bytes covering `offset`, up to `max` of them.
    pub fn slice_at(&self, offset: u64, max: u64) -> Option<Bytes> {
        let i = self
            .ranges
            .partition_point(|(o, _)| *o <= offset)
            .checked_sub(1)?;
        let (o, data) = &self.ranges[i];
        let rel = offset - o;
        if rel >= data.len() as u64 {
            return None;
        }
        let end = (rel + max).min(data.len() as u64);
        Some(data.slice(rel as usize..end as usize))
    }

    /// Where the cached run holding `offset` ends (`offset` itself when it isn't cached).
    pub fn cached_run_end(&self, offset: u64) -> u64 {
        let Some(i) = self
            .ranges
            .partition_point(|(o, _)| *o <= offset)
            .checked_sub(1)
        else {
            return offset;
        };
        let (o, data) = &self.ranges[i];
        (o + data.len() as u64).max(offset)
    }

    /// The first cached offset after `offset`, if any (where a gap ends).
    pub fn next_cached_after(&self, offset: u64) -> Option<u64> {
        self.ranges.iter().map(|(o, _)| *o).find(|o| *o > offset)
    }
}

#[derive(Clone)]
pub struct IndexCache {
    dir: PathBuf,
}

impl IndexCache {
    pub fn new(dir: impl Into<PathBuf>) -> std::io::Result<Self> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    pub fn key(source: &str, path: &str) -> String {
        let mut h = Sha256::new();
        h.update(source.as_bytes());
        h.update([0u8]);
        h.update(path.trim_start_matches('/').as_bytes());
        hex::encode(h.finalize())
    }

    fn file(&self, key: &str) -> PathBuf {
        // Two levels of folders so no directory holds millions of entries
        self.dir
            .join(&key[0..2])
            .join(&key[2..4])
            .join(format!("{key}.idx"))
    }

    pub async fn get(&self, source: &str, path: &str) -> anyhow::Result<Option<Entry>> {
        let file = self.file(&Self::key(source, path));
        let data = match tokio::fs::read(&file).await {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        Ok(Some(decode(Bytes::from(data))?))
    }

    pub async fn put(&self, entry: &Entry) -> anyhow::Result<u64> {
        let file = self.file(&Self::key(&entry.meta.source, &entry.meta.path));
        let data = encode(entry)?;
        tokio::fs::create_dir_all(file.parent().unwrap()).await?;
        let tmp = file.with_extension(format!("tmp{}", std::process::id()));
        tokio::fs::write(&tmp, &data).await?;
        tokio::fs::rename(&tmp, &file).await?;
        Ok(data.len() as u64)
    }

    /// Whether an entry exists, without reading it (a blocking `stat`, for sync callers).
    pub fn contains_sync(&self, source: &str, path: &str) -> bool {
        std::fs::metadata(self.file(&Self::key(source, path))).is_ok()
    }

    /// Whether an entry exists, without reading it.
    pub async fn contains(&self, source: &str, path: &str) -> bool {
        tokio::fs::metadata(self.file(&Self::key(source, path)))
            .await
            .is_ok()
    }

    pub async fn remove(&self, source: &str, path: &str) -> anyhow::Result<bool> {
        match tokio::fs::remove_file(self.file(&Self::key(source, path))).await {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

pub fn encode(entry: &Entry) -> anyhow::Result<Vec<u8>> {
    let header = serde_json::to_vec(&entry.meta)?;
    let mut out = Vec::with_capacity(MAGIC.len() + 4 + header.len() + entry.bytes() as usize);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(header.len() as u32).to_le_bytes());
    out.extend_from_slice(&header);
    for (_, b) in &entry.ranges {
        out.extend_from_slice(b);
    }
    Ok(out)
}

pub fn decode(data: Bytes) -> anyhow::Result<Entry> {
    anyhow::ensure!(data.starts_with(MAGIC), "not an index entry");
    let at = MAGIC.len();
    let hlen = u32::from_le_bytes(data[at..at + 4].try_into()?) as usize;
    let meta: Meta = serde_json::from_slice(&data[at + 4..at + 4 + hlen])?;
    let mut pos = at + 4 + hlen;
    let mut ranges = Vec::with_capacity(meta.ranges.len());
    for &(off, len) in &meta.ranges {
        let end = pos + len as usize;
        anyhow::ensure!(end <= data.len(), "index entry is truncated");
        ranges.push((off, data.slice(pos..end)));
        pos = end;
    }
    Ok(Entry { meta, ranges })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Entry {
        let idx = OpenIndex {
            format: Format::Matroska,
            size: 10_000,
            ranges: vec![
                (0, Bytes::from_static(b"header")),
                (9_000, Bytes::from_static(b"cues!")),
            ],
            media_start: 6,
            duration_ms: Some(1_000),
            tracks: vec![],
            start_chunk: None,
            reads: 2,
        };
        Entry::from_index(
            "webdav",
            "/shows/a.mkv",
            &idx,
            Some(Bytes::from_static(b"FRAMES")),
        )
    }

    #[test]
    fn start_chunk_joins_the_header_range() {
        let e = sample();
        assert_eq!(e.meta.ranges, vec![(0, 12), (9_000, 5)]);
        assert_eq!(
            e.slice_at(3, 100).unwrap(),
            Bytes::from_static(b"derFRAMES")
        );
        assert_eq!(e.slice_at(9_002, 2).unwrap(), Bytes::from_static(b"es"));
        assert!(e.slice_at(12, 10).is_none());
        assert_eq!(e.next_cached_after(12), Some(9_000));
    }

    #[tokio::test]
    async fn round_trips_on_disk() {
        let dir = std::env::temp_dir().join(format!("tachyon-idx-{}", std::process::id()));
        let cache = IndexCache::new(&dir).unwrap();
        let e = sample();
        cache.put(&e).await.unwrap();
        let back = cache.get("webdav", "shows/a.mkv").await.unwrap().unwrap();
        assert_eq!(back.meta.ranges, e.meta.ranges);
        assert_eq!(back.ranges[1].1, Bytes::from_static(b"cues!"));
        assert!(cache.get("webdav", "shows/b.mkv").await.unwrap().is_none());
        assert!(cache.remove("webdav", "shows/a.mkv").await.unwrap());
        std::fs::remove_dir_all(dir).ok();
    }
}
