//! MP4 / MOV open index: every box before the media data, plus `moov`
//! wherever it is (files not made for streaming keep it at the end, which
//! costs a player an extra round trip to the end of the file on every open).

use crate::{Format, OpenIndex, Reader, StartChunk, Track, MAX_ELEMENT};
use bytes::Bytes;

/// (type, header length, total length) of the box at the start of `b`.
fn box_header(b: &[u8], remaining: u64) -> Option<([u8; 4], usize, u64)> {
    if b.len() < 8 {
        return None;
    }
    let size32 = u32::from_be_bytes(b[0..4].try_into().ok()?) as u64;
    let typ: [u8; 4] = b[4..8].try_into().ok()?;
    match size32 {
        0 => Some((typ, 8, remaining)),
        1 => {
            if b.len() < 16 {
                return None;
            }
            Some((typ, 16, u64::from_be_bytes(b[8..16].try_into().ok()?)))
        }
        n => Some((typ, 8, n)),
    }
}

/// Child boxes of a container box's body.
fn children(mut b: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = vec![];
    while let Some((typ, hl, total)) = box_header(b, b.len() as u64) {
        if total < hl as u64 || total > b.len() as u64 {
            break;
        }
        out.push((typ, &b[hl..total as usize]));
        b = &b[total as usize..];
    }
    out
}

fn child<'a>(b: &'a [u8], typ: &[u8; 4]) -> Option<&'a [u8]> {
    children(b)
        .into_iter()
        .find(|(t, _)| t == typ)
        .map(|(_, c)| c)
}

fn duration_ms(moov: &[u8]) -> Option<u64> {
    let mvhd = child(moov, b"mvhd")?;
    let (timescale, duration) = if *mvhd.first()? == 1 {
        (
            u32::from_be_bytes(mvhd.get(20..24)?.try_into().ok()?) as u64,
            u64::from_be_bytes(mvhd.get(24..32)?.try_into().ok()?),
        )
    } else {
        (
            u32::from_be_bytes(mvhd.get(12..16)?.try_into().ok()?) as u64,
            u32::from_be_bytes(mvhd.get(16..20)?.try_into().ok()?) as u64,
        )
    };
    (timescale > 0).then(|| duration * 1000 / timescale)
}

fn tracks(moov: &[u8]) -> Vec<Track> {
    let mut out = vec![];
    for (t, trak) in children(moov) {
        if &t != b"trak" {
            continue;
        }
        let Some(mdia) = child(trak, b"mdia") else {
            continue;
        };
        let kind = match child(mdia, b"hdlr").and_then(|h| h.get(8..12)) {
            Some(b"vide") => "video",
            Some(b"soun") => "audio",
            Some(b"subt") | Some(b"text") | Some(b"sbtl") => "subtitle",
            _ => "other",
        };
        let codec = child(mdia, b"minf")
            .and_then(|m| child(m, b"stbl"))
            .and_then(|s| child(s, b"stsd"))
            .and_then(|s| s.get(12..16))
            .map(|c| String::from_utf8_lossy(c).to_string())
            .unwrap_or_default();
        out.push(Track {
            kind: kind.into(),
            codec,
        });
    }
    out
}

pub(crate) async fn index(rd: &mut Reader<'_>, chunk: StartChunk) -> anyhow::Result<OpenIndex> {
    let size = rd.size;
    let mut pos = 0u64;
    let mut moov: Option<(u64, u64)> = None;
    let mut media_start: Option<u64> = None;
    let mut mdat_box: Option<u64> = None;
    for _ in 0..64 {
        if pos + 8 > size {
            break;
        }
        let hdr = rd.read(pos, 16).await?;
        let Some((typ, hl, total)) = box_header(&hdr, size - pos) else {
            break;
        };
        if total < hl as u64 {
            break;
        }
        match &typ {
            b"moov" => moov = Some((pos, total)),
            b"mdat" if media_start.is_none() => {
                media_start = Some(pos + hl as u64);
                mdat_box = Some(pos);
            }
            _ => {}
        }
        pos += total;
        if moov.is_some() && media_start.is_some() {
            break;
        }
    }

    // Everything before the media data (with the mdat header), in one read;
    // with `moov` up front (and already fetched) the start chunk comes with it
    let header_end = media_start.unwrap_or(pos.min(size));
    let header_len = header_end.min(MAX_ELEMENT);
    let early_moov = moov.filter(|(at, total)| at + total <= rd.head.len() as u64);
    let early_duration = early_moov.and_then(|(at, total)| {
        let m = rd.head.slice(at as usize..(at + total) as usize);
        box_header(&m, m.len() as u64).and_then(|h| duration_ms(&m[h.1..]))
    });
    let moov_first = moov
        .map(|(at, total)| at + total <= header_end)
        .unwrap_or(false);
    let early_chunk = if moov_first && header_len == header_end && early_duration.is_some() {
        chunk.bytes(size - header_end, early_duration)
    } else {
        0
    };
    let all = rd.read(0, (header_len + early_chunk) as usize).await?;
    let mut ranges: Vec<(u64, Bytes)> =
        vec![(0, all.slice(0..(header_len as usize).min(all.len())))];
    let mut start_chunk = (early_chunk > 0 && all.len() as u64 > header_len)
        .then(|| all.slice(header_len as usize..));
    let mut moov_bytes = None;
    if let Some((at, total)) = moov {
        let data = if at + total <= header_len {
            ranges[0].1.slice(at as usize..(at + total) as usize)
        } else {
            let d = rd.read(at, total.min(2 * MAX_ELEMENT) as usize).await?;
            ranges.push((at, d.clone()));
            d
        };
        moov_bytes = Some(data);
    }
    let (duration_ms, tracks) = match moov_bytes
        .as_ref()
        .and_then(|m| box_header(m, m.len() as u64).map(|h| m.slice(h.1..)))
    {
        Some(body) => (duration_ms(&body), tracks(&body)),
        None => (None, vec![]),
    };
    if start_chunk.is_none() {
        let n = chunk.bytes(size.saturating_sub(header_end), duration_ms);
        if n > 0 {
            start_chunk = Some(rd.read(header_end, n as usize).await?);
        }
    }
    let _ = mdat_box;
    Ok(OpenIndex {
        format: Format::Mp4,
        size,
        ranges,
        media_start: header_end,
        duration_ms,
        tracks,
        start_chunk,
        reads: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{open_index, testutil::Mem};

    fn bx(typ: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(typ);
        v.extend_from_slice(body);
        v
    }

    fn mvhd(timescale: u32, duration: u32) -> Vec<u8> {
        let mut b = vec![0u8; 100];
        b[12..16].copy_from_slice(&timescale.to_be_bytes());
        b[16..20].copy_from_slice(&duration.to_be_bytes());
        bx(b"mvhd", &b)
    }

    fn trak(handler: &[u8; 4], codec: &[u8; 4]) -> Vec<u8> {
        let mut hdlr = vec![0u8; 24];
        hdlr[8..12].copy_from_slice(handler);
        let mut stsd = vec![0u8; 16];
        stsd[12..16].copy_from_slice(codec);
        let stbl = bx(b"stbl", &bx(b"stsd", &stsd));
        let minf = bx(b"minf", &stbl);
        bx(b"trak", &bx(b"mdia", &[bx(b"hdlr", &hdlr), minf].concat()))
    }

    #[tokio::test]
    async fn finds_moov_at_the_end() {
        let ftyp = bx(b"ftyp", b"isom\0\0\0\0isomavc1");
        let mdat = bx(b"mdat", &vec![0xEE; 2 * 1024 * 1024]);
        let moov = bx(
            b"moov",
            &[
                mvhd(1000, 2_700_000),
                trak(b"vide", b"avc1"),
                trak(b"soun", b"mp4a"),
            ]
            .concat(),
        );
        let moov_at = (ftyp.len() + mdat.len()) as u64;
        let file = [ftyp.clone(), mdat, moov.clone()].concat();
        let size = file.len() as u64;
        let idx = open_index(&Mem::new(file), size).await.unwrap();
        assert_eq!(idx.format, Format::Mp4);
        assert_eq!(idx.media_start, ftyp.len() as u64 + 8);
        assert_eq!(idx.duration_ms, Some(2_700_000));
        assert_eq!(idx.tracks.len(), 2);
        assert_eq!(
            idx.tracks[0],
            Track {
                kind: "video".into(),
                codec: "avc1".into()
            }
        );
        assert_eq!(idx.ranges.last().unwrap().0, moov_at);
        assert_eq!(idx.ranges.last().unwrap().1.len(), moov.len());
    }

    #[tokio::test]
    async fn faststart_files_need_one_range() {
        let ftyp = bx(b"ftyp", b"isom\0\0\0\0isomavc1");
        let moov = bx(b"moov", &mvhd(600, 60_000));
        let mdat = bx(b"mdat", &vec![0xEE; 1024 * 1024]);
        let file = [ftyp.clone(), moov.clone(), mdat].concat();
        let size = file.len() as u64;
        let idx = open_index(&Mem::new(file), size).await.unwrap();
        assert_eq!(idx.ranges.len(), 1);
        assert_eq!(idx.duration_ms, Some(100_000));
        assert_eq!(idx.media_start, (ftyp.len() + moov.len() + 8) as u64);
    }
}
