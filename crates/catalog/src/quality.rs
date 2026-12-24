//! Versions of a title: one per available file, with a quality score derived in SQL (the
//! `file_quality` view, migration 0900), a readable label, and the order Tachyon picks in.
//!
//! Pick order: healthy source, then audio in a wanted language, then not on a friend's Plex server (those come last), then a file the
//! client direct-plays, then score, then size.

use serde::{Deserialize, Serialize};
use sqlx::FromRow;

/// Reads `file_quality q` with its source. Callers add `WHERE` and use [`PICK_ORDER`].
pub const VERSION_SELECT: &str = "SELECT q.file_id, q.title_id, q.path, q.size, q.duration_ms, q.container, \
     s.name AS source, (s.health = 'down') AS source_down, \
     q.edition, q.tier, q.hdr, q.vcodec, q.src, q.kbps, q.channels, q.acodec, q.atmos, q.score, \
     sh.shadowed_by, (s.kind = 'plex_remote') AS on_friend, s.config->>'label' AS friend_server, \
     COALESCE((SELECT lf2.lang_foreign FROM files lf2 WHERE lf2.id = q.file_id LIMIT 1), false) AS lang_foreign \
     FROM file_quality q JOIN sources s ON s.id = q.source_id \
     LEFT JOIN LATERAL (SELECT x.shadowed_by FROM file_shadows x JOIN files lf ON lf.id = x.shadowed_by AND lf.state = 'available' \
                        WHERE x.file_id = q.file_id LIMIT 1) sh ON true";

/// Why a remote copy is hidden (`VersionDto.reason`).
pub const REASON_COPIED_LOCALLY: &str = "copied-locally";

/// Per title: healthy sources first, friends' servers last, best score, biggest file, oldest id.
pub const PICK_ORDER: &str = "q.title_id, (s.health = 'down'), (s.kind = 'plex_remote'), q.score DESC, q.size DESC, q.file_id";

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
    /// The local file this remote copy was copied to. The copy is hidden (not offered, not played,
    /// not a duplicate) for as long as that file is available; once it is missing or deleted this is
    /// `None` again and the remote copy is back. See migration 1140.
    #[sqlx(default)]
    #[serde(default)]
    pub shadowed_by: Option<i64>,
    /// The file is on a friend's Plex server (source kind `plex_remote`); such copies come last
    /// when Tachyon picks a version.
    #[sqlx(default)]
    #[serde(default)]
    pub on_friend: bool,
    /// The friend server's name, for "More ways to watch".
    #[sqlx(default)]
    #[serde(default)]
    pub friend_server: Option<String>,
    /// No audio in a wanted language (see `titles.lang_hidden`, migration 1200): another copy with
    /// wanted audio is the default instead, and this one stays under "More ways to watch".
    #[sqlx(default)]
    #[serde(default)]
    pub lang_foreign: bool,
}

impl Version {
    /// Hidden because a local copy exists.
    pub fn hidden(&self) -> bool {
        self.shadowed_by.is_some()
    }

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
        self.edition.is_some()
            || self.tier.is_some()
            || self.hdr.is_some()
            || self.src.is_some()
            || self.channels.is_some_and(|c| c > 0)
    }

    /// The label shown in pickers: the edition first when there is one.
    pub fn label(&self) -> String {
        match &self.edition {
            Some(e) => format!("{e} · {}", self.quality_label()),
            None => self.quality_label(),
        }
    }
}

/// Available versions of the given titles, each title's best first ([`PICK_ORDER`]). Remote copies
/// hidden by a local copy are left out; see [`versions_with_hidden`].
pub async fn versions(
    pool: &sqlx::PgPool,
    titles: &[i64],
) -> sqlx::Result<std::collections::HashMap<i64, Vec<Version>>> {
    let mut out = versions_with_hidden(pool, titles).await?;
    for list in out.values_mut() {
        list.retain(|v| !v.hidden());
    }
    out.retain(|_, l| !l.is_empty());
    Ok(out)
}

/// Like [`versions`] but with the hidden remote copies too (`shadowed_by` set), for "More ways to
/// watch" and for playing one of them on request.
pub async fn versions_with_hidden(
    pool: &sqlx::PgPool,
    titles: &[i64],
) -> sqlx::Result<std::collections::HashMap<i64, Vec<Version>>> {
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

/// Remote files (by id) hidden by a local copy right now, among `files`.
pub async fn shadowed_files(pool: &sqlx::PgPool, files: &[i64]) -> sqlx::Result<Vec<i64>> {
    sqlx::query_scalar(
        "SELECT x.file_id FROM file_shadows x JOIN files lf ON lf.id = x.shadowed_by AND lf.state = 'available' WHERE x.file_id = ANY($1)",
    )
    .bind(files)
    .fetch_all(pool)
    .await
}

/// Hides the remote file `remote` behind the local file `local` (idempotent).
pub async fn shadow_file(
    pool: &sqlx::PgPool,
    remote: i64,
    local: i64,
    job: Option<i64>,
) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO file_shadows (file_id, shadowed_by, reason, job_id) VALUES ($1, $2, $3, $4)
         ON CONFLICT (file_id) DO UPDATE SET shadowed_by = EXCLUDED.shadowed_by, job_id = EXCLUDED.job_id, created_at = now()",
    )
    .bind(remote)
    .bind(local)
    .bind(REASON_COPIED_LOCALLY)
    .bind(job)
    .execute(pool)
    .await?;
    Ok(())
}

/// Forgets a shadow whose local file no longer exists at all (deleted from the catalog). A local
/// file that is merely `missing` keeps its shadow: it counts again if the file comes back.
pub async fn drop_orphan_shadows(pool: &sqlx::PgPool) -> sqlx::Result<u64> {
    let r = sqlx::query("DELETE FROM file_shadows x WHERE NOT EXISTS (SELECT 1 FROM files lf WHERE lf.id = x.shadowed_by)").execute(pool).await?;
    Ok(r.rows_affected())
}

/// Available versions of every title that has more than one, for the duplicate report. A remote
/// copy hidden by its local copy is not a duplicate of it.
pub async fn multi_version(pool: &sqlx::PgPool) -> sqlx::Result<Vec<Version>> {
    sqlx::query_as(&format!(
        "{VERSION_SELECT} WHERE q.state = 'available' AND sh.shadowed_by IS NULL AND s.kind <> 'plex_remote' AND q.title_id IN \
         (SELECT f.title_id FROM files f JOIN sources fs ON fs.id = f.source_id WHERE f.state = 'available' AND f.title_id IS NOT NULL AND fs.kind <> 'plex_remote' GROUP BY f.title_id HAVING count(*) > 1) \
         ORDER BY {PICK_ORDER}"
    ))
    .fetch_all(pool)
    .await
}

/// The version to play: never a hidden one (see [`Version::shadowed_by`]) unless nothing else is left; healthy source, then (when the client declared capabilities) one it
/// direct-plays, then score, then size. `direct` says whether the client direct-plays a version;
/// pass `|_| true` when no capability profile was given.
pub fn pick(versions: &[Version], direct: impl Fn(&Version) -> bool) -> Option<&Version> {
    pick_within(versions, direct, |_| true)
}

/// [`pick`] for a client that gave a limit (`maxBitrateKbps`, `maxHeight`): `fits` says whether a
/// version is within it. A version that fits beats any that does not, whatever its score; when
/// none fits the best of them all is picked as before.
pub fn pick_within(
    versions: &[Version],
    direct: impl Fn(&Version) -> bool,
    fits: impl Fn(&Version) -> bool,
) -> Option<&Version> {
    let best = |hidden: bool| {
        versions
            .iter()
            .filter(|v| v.hidden() == hidden)
            .min_by_key(|v| {
                (
                    v.source_down,
                    v.lang_foreign,
                    v.on_friend,
                    !fits(v),
                    !direct(v),
                    std::cmp::Reverse(v.score),
                    std::cmp::Reverse(v.size),
                    v.file_id,
                )
            })
    };
    // A hidden (copied-locally) remote version is never the default while a visible one exists.
    best(false).or_else(|| best(true))
}

/// Whether `v` is within what a client said it can take. A size the probe never measured counts
/// as fitting: nothing is known against it.
pub fn within_limits(v: &Version, max_kbps: Option<i64>, max_height: Option<i32>) -> bool {
    max_kbps.is_none_or(|m| v.kbps.is_none_or(|k| k <= m))
        && max_height.is_none_or(|m| v.tier.is_none_or(|t| t <= m))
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
    // Hidden remote copies are neither redundant nor the reason another copy is.
    // A friend's copy is not yours to delete, and never makes yours redundant.
    for a in versions.iter().filter(|v| !v.hidden() && !v.on_friend) {
        let better = versions
            .iter()
            .filter(|b| !b.hidden() && !b.on_friend)
            .filter(|b| {
                b.file_id != a.file_id
                    && b.edition == a.edition
                    && key(b) > key(a)
                    && dominated_by(a, b)
            })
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
            shadowed_by: None,
            on_friend: false,
            friend_server: None,
            lang_foreign: false,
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
    fn friends_servers_come_last_even_when_better() {
        let mut friend = v(1, 2160, "remux", 900, 50);
        friend.on_friend = true;
        friend.friend_server = Some("Sam's Plex".into());
        let mine = v(2, 720, "hdtv", 100, 1);
        assert_eq!(
            pick(&[friend.clone(), mine.clone()], |_| true)
                .unwrap()
                .file_id,
            2
        );
        // a friend's copy on a healthy server beats my copy on a down source
        let mut down = mine.clone();
        down.source_down = true;
        assert_eq!(pick(&[friend.clone(), down], |_| true).unwrap().file_id, 1);
        // never redundant against, or because of, a friend's copy
        assert!(redundant(&[friend, mine]).is_empty());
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
        assert_eq!(
            pick(&[down.clone(), lo.clone()], |_| true).unwrap().file_id,
            2
        );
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
    fn a_limit_passes_over_a_heavier_best_copy_only_when_a_lighter_one_fits() {
        // size 25 000 000 -> 25 000 kbit/s (see `v`)
        let heavy = v(1, 2160, "webdl", 640, 25_000_000);
        let light = v(2, 2160, "webdl", 300, 4_000_000);
        let both = [heavy.clone(), light.clone()];
        assert_eq!(pick(&both, |_| true).unwrap().file_id, 1);
        let by_rate = |v: &Version| within_limits(v, Some(10_000), None);
        assert_eq!(pick_within(&both, |_| true, by_rate).unwrap().file_id, 2);
        let by_height = |v: &Version| within_limits(v, None, Some(1080));
        // both are 4K: nothing fits, the best as before
        assert_eq!(pick_within(&both, |_| true, by_height).unwrap().file_id, 1);
        // an unmeasured copy counts as fitting
        let mut unknown = heavy.clone();
        unknown.kbps = None;
        assert!(within_limits(&unknown, Some(10), None));
    }

    #[test]
    fn pick_skips_hidden_copies_while_a_visible_one_exists() {
        // the remote remux scores higher, but a local copy of it hides it
        let mut remote = v(1, 2160, "remux", 900, 50);
        remote.shadowed_by = Some(2);
        let local = v(2, 1080, "webdl", 500, 5);
        assert_eq!(
            pick(&[remote.clone(), local.clone()], |_| true)
                .unwrap()
                .file_id,
            2
        );
        // even when the client could only direct-play the hidden one
        assert_eq!(
            pick(&[remote.clone(), local.clone()], |x| x.file_id == 1)
                .unwrap()
                .file_id,
            2
        );
        // the shadow lifts (local file missing): the remote copy is the best again
        remote.shadowed_by = None;
        assert_eq!(
            pick(&[remote.clone(), local.clone()], |_| true)
                .unwrap()
                .file_id,
            1
        );
        // nothing visible at all: still play something
        remote.shadowed_by = Some(9);
        assert_eq!(pick(&[remote], |_| true).unwrap().file_id, 1);
    }

    #[test]
    fn hidden_copies_are_not_duplicates() {
        let mut remote = v(1, 2160, "remux", 900, 50_000);
        let local = v(2, 1080, "webdl", 500, 5_000);
        // visible, the lower-scored local copy is a redundant duplicate of the remote one
        assert_eq!(redundant(&[remote.clone(), local.clone()]), vec![(2, 1)]);
        // hidden by the local copy: the pair is not reported
        remote.shadowed_by = Some(2);
        assert!(redundant(&[remote.clone(), local.clone()]).is_empty());
        // and a hidden copy never makes a visible one redundant, nor is redundant itself
        let mut hidden_low = v(3, 720, "webdl", 300, 1_000);
        hidden_low.shadowed_by = Some(2);
        assert!(redundant(&[local, hidden_low]).is_empty());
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
