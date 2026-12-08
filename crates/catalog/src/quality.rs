//! Versions of a title: one per available file, with a quality score derived in SQL (the
//! `file_quality` view, migration 0900), a readable label, and the order Tachyon picks in.
//!
//! Pick order: healthy source, then a file the client direct-plays, then score, then size.

use serde::{Deserialize, Serialize};
use sqlx::FromRow;

/// Reads `file_quality q` with its source. Callers add `WHERE` and use [`PICK_ORDER`].
pub const VERSION_SELECT: &str = "SELECT q.file_id, q.title_id, q.path, q.size, q.duration_ms, q.container, \
     s.name AS source, (s.health = 'down') AS source_down, \
     q.edition, q.tier, q.hdr, q.vcodec, q.src, q.kbps, q.channels, q.acodec, q.atmos, q.score \
     FROM file_quality q JOIN sources s ON s.id = q.source_id";

/// Per title: healthy sources first, best score, biggest file, oldest id.
pub const PICK_ORDER: &str = "q.title_id, (s.health = 'down'), q.score DESC, q.size DESC, q.file_id";

#[derive(Debug, Clone, PartialEq, FromRow, Serialize, Deserialize)]
pub struct Version {
    pub file_id: i64,
    pub title_id: i64,
    pub path: String,
    pub size: i64,
    pub duration_ms: Option<i64>,
    pub container: Option<String>,
    pub source: String,
    pub source_down: bool,
    pub edition: Option<String>,
    /// 2160 / 1080 / 720 / 576 / 480, from the probe or the name.
    pub tier: Option<i32>,
    /// `dv`, `hdr10+`, `hdr10`, `hdr`, `hlg`.
    pub hdr: Option<String>,
    /// `h264`, `hevc`, `av1`, ...
    pub vcodec: Option<String>,
    /// `remux`, `bluray`, `webdl`, `webrip`, `hdtv`, `dvd`, `cam`, ...
    pub src: Option<String>,
    /// Overall bitrate in kbit/s.
    pub kbps: Option<i64>,
    pub channels: Option<i32>,
    pub acodec: Option<String>,
    pub atmos: bool,
    pub score: i32,
}

impl Version {
    /// "4K HDR10 · Remux · Atmos" (edition not included, see [`Version::label`]).
    pub fn quality_label(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        let mut video = String::new();
        if let Some(t) = self.tier {
            video.push_str(match t {
                2160 => "4K",
                1080 => "1080p",
                720 => "720p",
                576 => "576p",
                _ => "480p",
            });
        }
        if let Some(h) = &self.hdr {
            if !video.is_empty() {
                video.push(' ');
            }
            video.push_str(match h.as_str() {
                "dv" => "Dolby Vision",
                "hdr10+" => "HDR10+",
                "hdr10" => "HDR10",
                "hlg" => "HLG",
                _ => "HDR",
            });
        }
        if !video.is_empty() {
            parts.push(video);
        }
        if let Some(s) = &self.src {
            parts.push(
                match s.as_str() {
                    "remux" => "Remux",
                    "bluray" => "Blu-ray",
                    "webdl" => "WEB-DL",
                    "webrip" => "WEBRip",
                    "hdtv" => "HDTV",
                    "sdtv" => "SDTV",
                    "dvd" => "DVD",
                    "cam" => "CAM",
                    "telesync" => "Telesync",
                    "telecine" => "Telecine",
                    "screener" => "Screener",
                    other => other,
                }
                .to_owned(),
            );
        }
        if self.atmos {
            parts.push("Atmos".into());
        } else if let Some(c) = self.channels.filter(|c| *c > 0) {
            parts.push(match c {
                1 => "Mono".to_owned(),
                2 => "Stereo".to_owned(),
                6 => "5.1".to_owned(),
                8 => "7.1".to_owned(),
                n => format!("{n}ch"),
            });
        }
        if parts.is_empty() {
            "Unknown quality".into()
        } else {
            parts.join(" · ")
        }
    }

    /// Whether anything is known about the quality (else the label is just "Unknown quality").
    pub fn is_described(&self) -> bool {
        self.edition.is_some() || self.tier.is_some() || self.hdr.is_some() || self.src.is_some() || self.channels.is_some_and(|c| c > 0)
    }

    /// The label shown in pickers: the edition first when there is one.
    pub fn label(&self) -> String {
        match &self.edition {
            Some(e) => format!("{e} · {}", self.quality_label()),
            None => self.quality_label(),
        }
    }
}

/// Available versions of the given titles, each title's best first ([`PICK_ORDER`]).
pub async fn versions(pool: &sqlx::PgPool, titles: &[i64]) -> sqlx::Result<std::collections::HashMap<i64, Vec<Version>>> {
    let mut out: std::collections::HashMap<i64, Vec<Version>> = std::collections::HashMap::new();
    if titles.is_empty() {
        return Ok(out);
    }
    let rows: Vec<Version> = sqlx::query_as(&format!("{VERSION_SELECT} WHERE q.title_id = ANY($1) AND q.state = 'available' ORDER BY {PICK_ORDER}"))
        .bind(titles)
        .fetch_all(pool)
        .await?;
    for r in rows {
        out.entry(r.title_id).or_default().push(r);
    }
    Ok(out)
}

/// Available versions of every title that has more than one, for the duplicate report.
pub async fn multi_version(pool: &sqlx::PgPool) -> sqlx::Result<Vec<Version>> {
    sqlx::query_as(&format!(
        "{VERSION_SELECT} WHERE q.state = 'available' AND q.title_id IN \
         (SELECT title_id FROM files WHERE state = 'available' AND title_id IS NOT NULL GROUP BY title_id HAVING count(*) > 1) \
         ORDER BY {PICK_ORDER}"
    ))
    .fetch_all(pool)
    .await
}

/// The version to play: healthy source, then (when the client declared capabilities) one it
/// direct-plays, then score, then size. `direct` says whether the client direct-plays a version;
/// pass `|_| true` when no capability profile was given.
pub fn pick(versions: &[Version], direct: impl Fn(&Version) -> bool) -> Option<&Version> {
    versions.iter().min_by_key(|v| (v.source_down, !direct(v), std::cmp::Reverse(v.score), std::cmp::Reverse(v.size), v.file_id))
}

/// Versions grouped by edition (`None` is the unlabelled cut), each group best first.
pub fn by_edition(versions: &[Version]) -> Vec<(Option<String>, Vec<&Version>)> {
    let mut groups: Vec<(Option<String>, Vec<&Version>)> = Vec::new();
    for v in versions {
        match groups.iter_mut().find(|g| g.0 == v.edition) {
            Some(g) => g.1.push(v),
            None => groups.push((v.edition.clone(), vec![v])),
        }
    }
    groups
}

fn hdr_rank(v: &Version) -> i32 {
    match v.hdr.as_deref() {
        Some("dv") => 5,
        Some("hdr10+") => 4,
        Some("hdr10") => 3,
        Some("hdr") => 2,
        Some("hlg") => 1,
        _ => 0,
    }
}

fn codec_rank(v: &Version) -> i32 {
    match v.vcodec.as_deref() {
        Some("av1") => 5,
        Some("hevc") => 4,
        Some("vp9") => 3,
        Some("h264") => 2,
        Some(_) => 1,
        None => 0,
    }
}

fn src_rank(v: &Version) -> i32 {
    match v.src.as_deref() {
        Some("remux") => 10,
        Some("bluray") => 9,
        Some("webdl") => 8,
        Some("webrip") => 7,
        Some("hdtv") => 6,
        Some("dvd") => 5,
        Some("sdtv") => 4,
        Some("screener") => 3,
        Some("telecine") => 2,
        Some("telesync") => 1,
        Some("cam") => 0,
        _ => 6,
    }
}

/// `a` is the same or worse than `b` in resolution, HDR, source, codec, bitrate and audio.
pub fn dominated_by(a: &Version, b: &Version) -> bool {
    a.tier.unwrap_or(0) <= b.tier.unwrap_or(0)
        && hdr_rank(a) <= hdr_rank(b)
        && src_rank(a) <= src_rank(b)
        && codec_rank(a) <= codec_rank(b)
        && a.kbps.unwrap_or(0) <= b.kbps.unwrap_or(i64::MAX)
        && a.channels.unwrap_or(0) <= b.channels.unwrap_or(0)
        && (!a.atmos || b.atmos)
}

/// Redundant copies among the versions of one title: same edition, and another copy with a
/// higher score (then bigger, then older) is the same or better in every dimension.
/// Returns `(redundant file id, the version that makes it redundant)`.
pub fn redundant(versions: &[Version]) -> Vec<(i64, i64)> {
    let key = |v: &Version| (v.score, v.size, std::cmp::Reverse(v.file_id));
    let mut out = Vec::new();
    for a in versions {
        let better = versions
            .iter()
            .filter(|b| b.file_id != a.file_id && b.edition == a.edition && key(b) > key(a) && dominated_by(a, b))
            .max_by_key(|b| key(b));
        if let Some(b) = better {
            out.push((a.file_id, b.file_id));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(id: i64, tier: i32, src: &str, score: i32, size: i64) -> Version {
        Version {
            file_id: id,
            title_id: 1,
            path: format!("/f{id}.mkv"),
            size,
            duration_ms: Some(7_200_000),
            container: Some("mkv".into()),
            source: "s".into(),
            source_down: false,
            edition: None,
            tier: Some(tier),
            hdr: None,
            vcodec: Some("hevc".into()),
            src: Some(src.into()),
            kbps: Some(size / 1000),
            channels: Some(6),
            acodec: Some("eac3".into()),
            atmos: false,
            score,
        }
    }

    #[test]
    fn labels() {
        let mut x = v(1, 2160, "remux", 900, 1);
        x.hdr = Some("hdr10".into());
        x.atmos = true;
        assert_eq!(x.label(), "4K HDR10 · Remux · Atmos");
        x.edition = Some("Director's Cut".into());
        assert_eq!(x.label(), "Director's Cut · 4K HDR10 · Remux · Atmos");
        let mut y = v(2, 1080, "webdl", 500, 1);
        y.channels = Some(2);
        assert_eq!(y.label(), "1080p · WEB-DL · Stereo");
        y.tier = None;
        y.src = None;
        y.channels = None;
        assert_eq!(y.label(), "Unknown quality");
    }

    #[test]
    fn pick_prefers_health_then_capability_then_score_then_size() {
        let hi = v(1, 2160, "remux", 900, 50);
        let lo = v(2, 1080, "webdl", 500, 5);
        let both = [lo.clone(), hi.clone()];
        assert_eq!(pick(&both, |_| true).unwrap().file_id, 1);
        // the client only direct-plays the 1080p copy
        assert_eq!(pick(&both, |x| x.file_id == 2).unwrap().file_id, 2);
        // a down source loses to everything, even when it scores higher and direct-plays
        let mut down = hi.clone();
        down.source_down = true;
        assert_eq!(pick(&[down.clone(), lo.clone()], |_| true).unwrap().file_id, 2);
        // only down copies left: still play the best of them
        assert_eq!(pick(&[down], |_| true).unwrap().file_id, 1);
        // equal score: bigger file, then lower id
        let a = v(3, 1080, "webdl", 500, 10);
        let b = v(4, 1080, "webdl", 500, 20);
        assert_eq!(pick(&[a.clone(), b.clone()], |_| true).unwrap().file_id, 4);
        let c = v(5, 1080, "webdl", 500, 20);
        assert_eq!(pick(&[c, b], |_| true).unwrap().file_id, 4);
        assert!(pick(&[], |_: &Version| true).is_none());
    }

    #[test]
    fn grouping_by_edition() {
        let mut dc = v(2, 1080, "bluray", 700, 9);
        dc.edition = Some("Director's Cut".into());
        let vs = [v(1, 1080, "bluray", 700, 9), dc, v(3, 720, "webdl", 400, 3)];
        let g = by_edition(&vs);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].1.len(), 2);
        assert_eq!(g[1].0.as_deref(), Some("Director's Cut"));
    }

    #[test]
    fn redundant_needs_same_edition_and_dominance() {
        let hi = v(1, 2160, "remux", 900, 50_000);
        let lo = v(2, 1080, "webdl", 500, 5_000);
        assert_eq!(redundant(&[hi.clone(), lo.clone()]), vec![(2, 1)]);
        // another edition is not a duplicate
        let mut dc = lo.clone();
        dc.edition = Some("Extended".into());
        assert!(redundant(&[hi.clone(), dc]).is_empty());
        // better in one dimension (Atmos) keeps the lower-scored copy
        let mut atmos = lo.clone();
        atmos.atmos = true;
        assert!(redundant(&[hi.clone(), atmos]).is_empty());
        // a smaller but more efficient copy is not worse in every dimension
        let mut efficient = hi.clone();
        efficient.file_id = 3;
        efficient.score = 800;
        efficient.size = 100;
        efficient.kbps = Some(100);
        let mut big = hi.clone();
        big.file_id = 4;
        big.vcodec = Some("h264".into());
        big.score = 700;
        big.size = 90_000;
        big.kbps = Some(90_000);
        assert_eq!(redundant(&[efficient, big]), vec![]);
        // exact twins: exactly one is flagged
        let twin = v(9, 2160, "remux", 900, 50_000);
        assert_eq!(redundant(&[hi.clone(), twin]), vec![(9, 1)]);
    }
}
