//! What the server has measured of a source, for choosing a copy and for judging a slow start.
//!
//! Read-only: it only reads the speed `fairshare` learned from real transfers and the request
//! times the source's own health keeps. The limits derived from them live in
//! `tachyon_playback::source_fit`.

use tachyon_playback::source_fit::SourceStats;
use tachyon_source::{Source, SourceKind};

/// The measurements of `src`, with `parallel` the connections one stream may read over (at most
/// what the source allows at all). None until the server has measured a connection's speed, and
/// for local disks (they are not what is slow).
pub fn stats(src: &Source, parallel: usize) -> Option<SourceStats> {
    if src.kind() == SourceKind::Local {
        return None;
    }
    let conn_bps = crate::fairshare::share_for(src.name()).conn_bps()?;
    let h = src.health();
    Some(SourceStats {
        conn_kbps: (conn_bps / 1000.0) as u64,
        lanes: parallel.min(src.config().max_connections).max(1),
        p50_ms: h.p50_ms,
        p95_ms: h.p95_ms,
        typical_first_ms: None,
    })
}
