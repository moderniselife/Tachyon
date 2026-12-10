//! A `Read + Seek` view of a file on a [`Source`] that fetches only what is read.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use bytes::Bytes;
use tachyon_source::Source;
use tokio::runtime::Handle;

/// Cap on the bytes one tagging job may pull from a source.
#[derive(Debug, Clone)]
pub struct ReadBudget(Arc<AtomicU64>);

impl ReadBudget {
    pub fn new(bytes: u64) -> Self {
        Self(Arc::new(AtomicU64::new(bytes)))
    }

    fn take(&self, n: u64) -> bool {
        let mut cur = self.0.load(Ordering::Relaxed);
        loop {
            if cur < n {
                return false;
            }
            match self
                .0
                .compare_exchange(cur, cur - n, Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => return true,
                Err(c) => cur = c,
            }
        }
    }

    pub fn left(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

const MIN_WINDOW: u64 = 64 << 10;
const MAX_WINDOW: u64 = 2 << 20;
const MAX_SEGMENTS: usize = 6;

/// Reads a file of a source through blocking calls into the async client, so it must be used
/// from a blocking thread (`spawn_blocking`), never from async code directly.
///
/// Reads are served from a handful of cached segments. A miss fetches a window starting at the
/// requested offset; sequential misses double the window (64 KiB up to 2 MiB), so a cover
/// picture costs a few requests and a skipped `mdat` costs none.
pub struct RangeReader {
    source: Arc<Source>,
    path: String,
    handle: Handle,
    size: u64,
    pos: u64,
    window: u64,
    last_end: u64,
    segments: Vec<(u64, Bytes)>,
    budget: ReadBudget,
    /// Bytes fetched so far (for logs and tests).
    pub fetched: u64,
    /// Requests made so far.
    pub requests: u32,
}

impl RangeReader {
    pub fn new(
        source: Arc<Source>,
        path: &str,
        size: u64,
        budget: ReadBudget,
        handle: Handle,
    ) -> Self {
        Self {
            source,
            path: path.to_string(),
            handle,
            size,
            pos: 0,
            window: MIN_WINDOW,
            last_end: u64::MAX,
            segments: Vec::new(),
            budget,
            fetched: 0,
            requests: 0,
        }
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    fn cached(&self, at: u64) -> Option<&(u64, Bytes)> {
        self.segments
            .iter()
            .find(|(s, b)| at >= *s && at < *s + b.len() as u64)
    }

    fn fetch(&mut self, at: u64, want: usize) -> io::Result<()> {
        let sequential = at == self.last_end;
        self.window = if sequential {
            (self.window * 2).min(MAX_WINDOW)
        } else {
            MIN_WINDOW
        };
        let len = (want as u64).max(self.window).min(self.size - at);
        if !self.budget.take(len) {
            return Err(io::Error::other("read budget exhausted"));
        }
        let source = self.source.clone();
        let path = self.path.clone();
        let bytes = self
            .handle
            .block_on(async move { source.read(&path, at, len as usize).await })
            .map_err(|e| io::Error::other(e.to_string()))?;
        self.requests += 1;
        self.fetched += bytes.len() as u64;
        self.last_end = at + bytes.len() as u64;
        if self.segments.len() >= MAX_SEGMENTS {
            self.segments.remove(0);
        }
        self.segments.push((at, bytes));
        Ok(())
    }
}

impl Read for RangeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() || self.pos >= self.size {
            return Ok(0);
        }
        if self.cached(self.pos).is_none() {
            self.fetch(self.pos, buf.len())?;
        }
        let Some((start, bytes)) = self.cached(self.pos) else {
            return Ok(0);
        };
        let off = (self.pos - start) as usize;
        let n = buf.len().min(bytes.len() - off);
        buf[..n].copy_from_slice(&bytes[off..off + n]);
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for RangeReader {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let target = match from {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::End(d) => self.size as i128 + d as i128,
            SeekFrom::Current(d) => self.pos as i128 + d as i128,
        };
        if target < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before start",
            ));
        }
        self.pos = target as u64;
        Ok(self.pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tachyon_source::{SourceConfig, SourceKind};

    fn local(root: &std::path::Path) -> Arc<Source> {
        Arc::new(
            Source::new(SourceConfig {
                name: "l".into(),
                kind: SourceKind::Local,
                base_url: String::new(),
                root: Some(root.into()),
                user: None,
                password: None,
                max_connections: 2,
                start_chunk_seconds: None,
                slow_ms: None,
                link_cache_secs: None,
                requests_per_minute: None,
            })
            .unwrap(),
        )
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn reads_lazily_and_seeks() {
        let dir = tempfile::tempdir().unwrap();
        let data: Vec<u8> = (0..1_000_000u32).map(|i| (i % 253) as u8).collect();
        std::fs::write(dir.path().join("a.bin"), &data).unwrap();
        let src = local(dir.path());
        let handle = Handle::current();
        let (head, tail, requests, fetched) = tokio::task::spawn_blocking(move || {
            let mut r =
                RangeReader::new(src, "a.bin", 1_000_000, ReadBudget::new(10 << 20), handle);
            let mut head = [0u8; 100];
            r.read_exact(&mut head).unwrap();
            r.seek(SeekFrom::End(-50)).unwrap();
            let mut tail = [0u8; 50];
            r.read_exact(&mut tail).unwrap();
            (head, tail, r.requests, r.fetched)
        })
        .await
        .unwrap();
        assert_eq!(&head[..], &data[..100]);
        assert_eq!(&tail[..], &data[999_950..]);
        assert_eq!(requests, 2);
        assert!(
            fetched < 200_000,
            "only the two ends were fetched, got {fetched}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn budget_is_enforced() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.bin"), vec![1u8; 500_000]).unwrap();
        let src = local(dir.path());
        let handle = Handle::current();
        let err = tokio::task::spawn_blocking(move || {
            let mut r = RangeReader::new(src, "a.bin", 500_000, ReadBudget::new(100_000), handle);
            let mut v = Vec::new();
            r.read_to_end(&mut v)
        })
        .await
        .unwrap();
        assert!(err.is_err());
    }
}
