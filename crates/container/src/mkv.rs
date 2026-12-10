//! Matroska / WebM open index.
//!
//! What a player reads to open a Matroska file: everything before the first
//! cluster (EBML header, SeekHead, Info, Tracks, often Chapters, Tags and
//! Attachments), then each element the SeekHead points to (Cues above all,
//! often stored at the end of the file). FFmpeg, and so Plex and Jellyfin,
//! reads all of them while opening a seekable file.

use crate::{Format, OpenIndex, Reader, StartChunk, Track, MAX_ELEMENT};
use bytes::Bytes;

pub const EBML: u32 = 0x1A45_DFA3;
pub const SEGMENT: u32 = 0x1853_8067;
pub const SEEKHEAD: u32 = 0x114D_9B74;
pub const SEEK: u32 = 0x4DBB;
pub const SEEK_ID: u32 = 0x53AB;
pub const SEEK_POSITION: u32 = 0x53AC;
pub const INFO: u32 = 0x1549_A966;
pub const TIMESCALE: u32 = 0x2A_D7B1;
pub const DURATION: u32 = 0x4489;
pub const TRACKS: u32 = 0x1654_AE6B;
pub const TRACK_ENTRY: u32 = 0xAE;
pub const TRACK_TYPE: u32 = 0x83;
pub const CODEC_ID: u32 = 0x86;
pub const CUES: u32 = 0x1C53_BB6B;
pub const CLUSTER: u32 = 0x1F43_B675;

const UNKNOWN: u64 = u64::MAX;

/// An element ID, marker bits kept: (id, length in bytes).
pub fn read_id(b: &[u8]) -> Option<(u32, usize)> {
    let first = *b.first()?;
    let len = first.leading_zeros() as usize + 1;
    if len > 4 || b.len() < len {
        return None;
    }
    Some((b[..len].iter().fold(0u32, |v, x| (v << 8) | *x as u32), len))
}

/// An element size: (size, length in bytes); all value bits set means unknown.
pub fn read_size(b: &[u8]) -> Option<(u64, usize)> {
    let first = *b.first()?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 || b.len() < len {
        return None;
    }
    let mut v = (first as u64) & (0xFF >> len);
    let mut all_ones = v == (0xFF >> len);
    for x in &b[1..len] {
        v = (v << 8) | *x as u64;
        all_ones &= *x == 0xFF;
    }
    Some((if all_ones { UNKNOWN } else { v }, len))
}

/// (id, header length, body size) of the element starting at `b`.
fn header(b: &[u8]) -> Option<(u32, usize, u64)> {
    let (id, il) = read_id(b)?;
    let (size, sl) = read_size(&b[il..])?;
    Some((id, il + sl, size))
}

/// The child elements of a master element's body.
fn children(mut b: &[u8]) -> Vec<(u32, &[u8])> {
    let mut out = vec![];
    while let Some((id, hl, size)) = header(b) {
        if size == UNKNOWN || hl as u64 + size > b.len() as u64 {
            break;
        }
        let end = hl + size as usize;
        out.push((id, &b[hl..end]));
        b = &b[end..];
    }
    out
}

fn uint(b: &[u8]) -> u64 {
    b.iter().take(8).fold(0u64, |v, x| (v << 8) | *x as u64)
}

fn float(b: &[u8]) -> Option<f64> {
    match b.len() {
        4 => Some(f32::from_be_bytes(b.try_into().ok()?) as f64),
        8 => Some(f64::from_be_bytes(b.try_into().ok()?)),
        _ => None,
    }
}

/// Duration and tracks from Info/Tracks bodies.
fn info_and_tracks(top: &[(u32, u64, u64)], bytes: &[u8]) -> (Option<u64>, Vec<Track>) {
    let mut duration_ms = None;
    let mut tracks = vec![];
    let body_of = |off: u64, total: u64| -> Option<&[u8]> {
        let (s, e) = (off as usize, (off + total) as usize);
        if e > bytes.len() {
            return None;
        }
        let (_, hl, _) = header(&bytes[s..])?;
        Some(&bytes[s + hl..e])
    };
    for &(id, off, total) in top {
        if !matches!(id, INFO | TRACKS) {
            continue;
        }
        let Some(body) = body_of(off, total) else {
            continue;
        };
        match id {
            INFO => {
                let mut scale = 1_000_000u64;
                let mut dur = None;
                for (cid, cb) in children(body) {
                    match cid {
                        TIMESCALE => scale = uint(cb),
                        DURATION => dur = float(cb),
                        _ => {}
                    }
                }
                duration_ms = dur.map(|d| (d * scale as f64 / 1_000_000.0).round() as u64);
            }
            TRACKS => {
                for (cid, entry) in children(body) {
                    if cid != TRACK_ENTRY {
                        continue;
                    }
                    let mut kind = "other";
                    let mut codec = String::new();
                    for (tid, tb) in children(entry) {
                        match tid {
                            TRACK_TYPE => {
                                kind = match uint(tb) {
                                    1 => "video",
                                    2 => "audio",
                                    17 => "subtitle",
                                    _ => "other",
                                }
                            }
                            CODEC_ID => {
                                codec = String::from_utf8_lossy(tb)
                                    .trim_end_matches('\0')
                                    .to_string()
                            }
                            _ => {}
                        }
                    }
                    tracks.push(Track {
                        kind: kind.into(),
                        codec,
                    });
                }
            }
            _ => {}
        }
    }
    (duration_ms, tracks)
}

/// Speculative read of an element: one request of up to `GUESS` bytes, and a
/// second only when the element turns out bigger.
const GUESS: usize = 1024 * 1024;

pub(crate) async fn index(rd: &mut Reader<'_>, chunk: StartChunk) -> anyhow::Result<OpenIndex> {
    let size = rd.size;
    let head = rd.head.clone();
    let (id, hl, ebml_size) = header(&head).ok_or_else(|| anyhow::anyhow!("bad EBML header"))?;
    anyhow::ensure!(id == EBML && ebml_size != UNKNOWN, "not an EBML file");
    let seg_at = hl as u64 + ebml_size;
    let seg_hdr = rd.read(seg_at, 12).await?;
    let (id, hl, _) = header(&seg_hdr).ok_or_else(|| anyhow::anyhow!("bad segment header"))?;
    anyhow::ensure!(id == SEGMENT, "no Segment after the EBML header");
    let seg_data = seg_at + hl as u64;

    // Walk the top-level elements up to the first cluster
    let mut top: Vec<(u32, u64, u64)> = vec![]; // id, offset, total length
    let mut pos = seg_data;
    let mut media_start = None;
    for _ in 0..256 {
        if pos + 2 > size {
            break;
        }
        let hdr = rd.read(pos, 12).await?;
        let Some((id, hl, body)) = header(&hdr) else {
            break;
        };
        if id == CLUSTER {
            media_start = Some(pos);
            break;
        }
        if body == UNKNOWN {
            break;
        }
        let total = hl as u64 + body;
        top.push((id, pos, total));
        pos += total;
    }
    let header_end = media_start.unwrap_or(pos).min(size);

    // Info usually sits in the first read: size the start chunk from it, then
    // fetch header + start chunk as one request
    let (early_duration, _) = info_and_tracks(&top, &rd.head);
    let header_len = header_end.min(MAX_ELEMENT);
    let chunk_len = if header_len == header_end {
        chunk.bytes(size - header_end, early_duration)
    } else {
        0
    };
    let all = rd.read(0, (header_len + chunk_len) as usize).await?;
    let header_bytes = all.slice(0..(header_len as usize).min(all.len()));
    let start_chunk =
        (chunk_len > 0 && all.len() as u64 > header_len).then(|| all.slice(header_len as usize..));
    let mut ranges: Vec<(u64, Bytes)> = vec![(0, header_bytes.clone())];

    let (duration_ms, tracks) = info_and_tracks(&top, &header_bytes);
    let mut seek_targets: Vec<(u32, u64)> = vec![];
    for &(id, off, total) in &top {
        if id != SEEKHEAD || off + total > header_bytes.len() as u64 {
            continue;
        }
        if let Some((_, hl, _)) = header(&header_bytes[off as usize..]) {
            seek_targets.extend(seek_entries(
                &header_bytes[(off as usize + hl)..(off + total) as usize],
                seg_data,
            ));
        }
    }

    // Everything the SeekHead points to past the header, all at once; a second
    // round only for a SeekHead found at the end
    let covered = header_len + chunk_len;
    let mut done: Vec<u64> = vec![];
    for _round in 0..2 {
        let todo: Vec<(u32, u64)> = seek_targets
            .iter()
            .copied()
            .filter(|(id, at)| *id != CLUSTER && *at >= covered && *at < size && !done.contains(at))
            .collect();
        if todo.is_empty() {
            break;
        }
        let reads: Vec<(u64, usize)> = todo.iter().map(|(_, at)| (*at, GUESS)).collect();
        let got = rd.read_many(&reads).await?;
        let mut more = vec![];
        for ((id, at), data) in todo.into_iter().zip(got) {
            done.push(at);
            let Some((found, hl, body)) = header(&data) else {
                continue;
            };
            if found != id || body == UNKNOWN {
                continue;
            }
            let total = (hl as u64 + body).min(MAX_ELEMENT);
            let data = if total as usize <= data.len() {
                data.slice(..total as usize)
            } else {
                let rest = rd
                    .read(at + data.len() as u64, total as usize - data.len())
                    .await?;
                Bytes::from([&data[..], &rest[..]].concat())
            };
            if id == SEEKHEAD && data.len() as u64 == hl as u64 + body {
                more.extend(seek_entries(&data[hl..], seg_data));
            }
            ranges.push((at, data));
        }
        seek_targets.extend(more);
    }

    // No Cues listed: look for them in the last few MB
    let has_cues = seek_targets.iter().any(|(id, _)| *id == CUES);
    if !has_cues && size > covered {
        let tail_len = (size - covered).min(4 * 1024 * 1024);
        let tail_at = size - tail_len;
        let tail = rd.read(tail_at, tail_len as usize).await?;
        if let Some(p) = tail.windows(4).rposition(|w| w == [0x1C, 0x53, 0xBB, 0x6B]) {
            if let Some((CUES, hl, body)) = header(&tail[p..]) {
                if p as u64 + hl as u64 + body <= tail.len() as u64 {
                    ranges.push((tail_at + p as u64, tail.slice(p..p + hl + body as usize)));
                }
            }
        }
    }

    // A header too big to fetch with the chunk (huge attachments): chunk on its own
    let start_chunk = match start_chunk {
        Some(c) => Some(c),
        None if header_len < header_end => {
            let n = chunk.bytes(size - header_end, duration_ms);
            if n > 0 {
                Some(rd.read(header_end, n as usize).await?)
            } else {
                None
            }
        }
        None => None,
    };

    Ok(OpenIndex {
        format: Format::Matroska,
        size,
        ranges,
        media_start: header_end,
        duration_ms,
        tracks,
        start_chunk,
        reads: 0,
    })
}

/// Keyframe times (seconds) of the first video track, read from the Cues kept in an open
/// index's ranges. None when the file has no Cues in `ranges` or no video track.
pub fn keyframe_times(ranges: &[(u64, Bytes)]) -> Option<Vec<f64>> {
    let (_, head) = ranges.iter().find(|(o, _)| *o == 0)?;
    let (id, hl, ebml) = header(head)?;
    if id != EBML || ebml == UNKNOWN {
        return None;
    }
    let seg_at = hl + ebml as usize;
    let (id, shl, _) = header(head.get(seg_at..)?)?;
    if id != SEGMENT {
        return None;
    }
    let mut pos = seg_at + shl;
    let mut scale = 1_000_000u64;
    let mut video_track: Option<u64> = None;
    while pos < head.len() {
        let Some((id, hl, size)) = header(&head[pos..]) else {
            break;
        };
        if id == CLUSTER || size == UNKNOWN {
            break;
        }
        let end = pos + hl + size as usize;
        if end > head.len() {
            break;
        }
        let body = &head[pos + hl..end];
        match id {
            INFO => {
                for (cid, cb) in children(body) {
                    if cid == TIMESCALE {
                        scale = uint(cb);
                    }
                }
            }
            TRACKS => {
                for (cid, entry) in children(body) {
                    if cid != TRACK_ENTRY {
                        continue;
                    }
                    let (mut number, mut kind) = (None, 0);
                    for (tid, tb) in children(entry) {
                        match tid {
                            0xD7 => number = Some(uint(tb)),
                            TRACK_TYPE => kind = uint(tb),
                            _ => {}
                        }
                    }
                    if kind == 1 && video_track.is_none() {
                        video_track = number;
                    }
                }
            }
            _ => {}
        }
        pos = end;
    }
    let video_track = video_track?;
    let (_, cues) = ranges
        .iter()
        .find(|(_, b)| matches!(header(b), Some((CUES, _, s)) if s != UNKNOWN))?;
    let (_, chl, _) = header(cues)?;
    let mut times: Vec<f64> = vec![];
    for (cid, point) in children(&cues[chl..]) {
        if cid != 0xBB {
            continue;
        }
        let mut time = None;
        let mut on_video = false;
        for (pid, pb) in children(point) {
            match pid {
                0xB3 => time = Some(uint(pb)),
                0xB7 => {
                    on_video |= children(pb)
                        .iter()
                        .any(|(t, b)| *t == 0xF7 && uint(b) == video_track)
                }
                _ => {}
            }
        }
        if let (Some(t), true) = (time, on_video) {
            times.push(t as f64 * scale as f64 / 1e9);
        }
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    times.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    (!times.is_empty()).then_some(times)
}

/// (element id, absolute offset) for each Seek in a SeekHead body.
fn seek_entries(body: &[u8], seg_data: u64) -> Vec<(u32, u64)> {
    let mut out = vec![];
    for (cid, seek) in children(body) {
        if cid != SEEK {
            continue;
        }
        let mut id = None;
        let mut at = None;
        for (sid, sb) in children(seek) {
            match sid {
                SEEK_ID => id = read_id(sb).map(|(v, _)| v),
                SEEK_POSITION => at = Some(seg_data + uint(sb)),
                _ => {}
            }
        }
        if let (Some(id), Some(at)) = (id, at) {
            out.push((id, at));
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{open_index, testutil::Mem};

    fn id_bytes(id: u32) -> Vec<u8> {
        let b = id.to_be_bytes();
        let skip = b.iter().position(|x| *x != 0).unwrap();
        b[skip..].to_vec()
    }

    /// An element with an 8-byte size field.
    pub fn el(id: u32, body: &[u8]) -> Vec<u8> {
        let mut v = id_bytes(id);
        v.push(0x01);
        v.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
        v.extend_from_slice(body);
        v
    }

    fn seek(id: u32, pos: u64) -> Vec<u8> {
        let mut b = el(SEEK_ID, &id_bytes(id));
        b.extend(el(SEEK_POSITION, &pos.to_be_bytes()));
        el(SEEK, &b)
    }

    /// A small Matroska file: header, one cluster of `media` bytes, Cues at the end.
    pub fn sample(media: usize) -> (Vec<u8>, u64, u64) {
        let info = el(
            INFO,
            &[
                el(TIMESCALE, &1_000_000u64.to_be_bytes()),
                el(DURATION, &1_442_000f64.to_be_bytes()),
            ]
            .concat(),
        );
        let video = el(
            TRACK_ENTRY,
            &[el(TRACK_TYPE, &[1]), el(CODEC_ID, b"V_MPEG4/ISO/AVC")].concat(),
        );
        let audio = el(
            TRACK_ENTRY,
            &[el(TRACK_TYPE, &[2]), el(CODEC_ID, b"A_EAC3")].concat(),
        );
        let tracks = el(TRACKS, &[video, audio].concat());
        let cluster = el(CLUSTER, &vec![0xAB; media]);
        let cues = el(CUES, &[0x42; 300]);
        // SeekHead size is fixed (three seeks), so positions can be computed first
        let seekhead_len = el(
            SEEKHEAD,
            &[seek(INFO, 0), seek(TRACKS, 0), seek(CUES, 0)].concat(),
        )
        .len() as u64;
        let info_pos = seekhead_len;
        let tracks_pos = info_pos + info.len() as u64;
        let cluster_pos = tracks_pos + tracks.len() as u64;
        let cues_pos = cluster_pos + cluster.len() as u64;
        let seekhead = el(
            SEEKHEAD,
            &[
                seek(INFO, info_pos),
                seek(TRACKS, tracks_pos),
                seek(CUES, cues_pos),
            ]
            .concat(),
        );
        let segment = el(SEGMENT, &[seekhead, info, tracks, cluster, cues].concat());
        let ebml = el(EBML, &el(0x4282, b"matroska"));
        let seg_data = ebml.len() as u64 + 12;
        let file = [ebml, segment].concat();
        (file, seg_data + cluster_pos, seg_data + cues_pos)
    }

    #[test]
    fn vints() {
        assert_eq!(read_id(&[0x1A, 0x45, 0xDF, 0xA3]), Some((EBML, 4)));
        assert_eq!(read_size(&[0x81]), Some((1, 1)));
        assert_eq!(read_size(&[0x40, 0x02]), Some((2, 2)));
        assert_eq!(read_size(&[0xFF]).unwrap().0, UNKNOWN);
        assert_eq!(
            read_size(&[0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF])
                .unwrap()
                .0,
            UNKNOWN
        );
    }

    #[tokio::test]
    async fn indexes_header_and_trailing_cues() {
        let (file, cluster_at, cues_at) = sample(3 * 1024 * 1024);
        let size = file.len() as u64;
        let mem = Mem::new(file.clone());
        let idx = open_index(&mem, size).await.unwrap();
        assert_eq!(idx.format, Format::Matroska);
        assert_eq!(idx.media_start, cluster_at);
        assert_eq!(idx.duration_ms, Some(1_442_000));
        assert_eq!(
            idx.tracks,
            vec![
                Track {
                    kind: "video".into(),
                    codec: "V_MPEG4/ISO/AVC".into()
                },
                Track {
                    kind: "audio".into(),
                    codec: "A_EAC3".into()
                },
            ]
        );
        assert_eq!(idx.ranges.len(), 2);
        assert_eq!(idx.ranges[0].0, 0);
        assert_eq!(idx.ranges[0].1.len() as u64, cluster_at);
        assert_eq!(idx.ranges[1].0, cues_at);
        assert_eq!(&idx.ranges[1].1[..], &file[cues_at as usize..]);
        // One head read plus one for the Cues header and one for the Cues
        assert!(idx.reads <= 3, "reads = {}", idx.reads);
    }

    #[tokio::test]
    async fn finds_cues_without_a_seekhead_entry() {
        let (mut file, _, cues_at) = sample(1024 * 1024);
        // Break the Cues Seek: point it at the cluster instead
        let needle = [
            0x53, 0xAB, 0x01, 0, 0, 0, 0, 0, 0, 0x04, 0x1C, 0x53, 0xBB, 0x6B,
        ];
        let p = file
            .windows(needle.len())
            .position(|w| w == needle)
            .unwrap();
        file[p + 10..p + 14].copy_from_slice(&[0x1F, 0x43, 0xB6, 0x75]);
        let size = file.len() as u64;
        let idx = open_index(&Mem::new(file), size).await.unwrap();
        assert!(idx.ranges.iter().any(|(o, _)| *o == cues_at));
    }
}

#[cfg(test)]
mod chunk_tests {
    use super::tests::sample;
    use crate::{open_index_with, testutil::Mem, StartChunk};
    use std::sync::atomic::Ordering;

    #[tokio::test]
    async fn header_and_start_chunk_come_in_one_read_and_cues_in_another() {
        let (file, cluster_at, cues_at) = sample(6 * 1024 * 1024);
        let size = file.len() as u64;
        let mem = Mem::new(file.clone());
        let idx = open_index_with(&mem, Some(size), StartChunk::Bytes(2 << 20))
            .await
            .unwrap();
        let chunk = idx.start_chunk.clone().unwrap();
        assert_eq!(chunk.len(), 2 << 20);
        assert_eq!(
            &chunk[..],
            &file[cluster_at as usize..cluster_at as usize + (2 << 20)]
        );
        assert!(idx.ranges.iter().any(|(o, _)| *o == cues_at));
        // head, header+chunk (only the part past the head), cues
        assert_eq!(mem.reads.load(Ordering::SeqCst), 3, "reads");
    }

    #[tokio::test]
    async fn seconds_follow_the_bitrate() {
        // 1442 s of 6 MB media is about 4.4 KB/s: 15 s is under the 2 MB floor
        assert_eq!(
            StartChunk::Seconds(15.0).bytes(6 << 20, Some(1_442_000)),
            2 << 20
        );
        // 1 GB over 1442 s: 15 s is about 10.6 MB
        let b = StartChunk::Seconds(15.0).bytes(1 << 30, Some(1_442_000));
        assert!((10 << 20..12 << 20).contains(&b), "{b}");
        assert_eq!(StartChunk::Seconds(15.0).bytes(1 << 30, None), 8 << 20);
        assert_eq!(StartChunk::None.bytes(1 << 30, Some(1)), 0);
    }
}
