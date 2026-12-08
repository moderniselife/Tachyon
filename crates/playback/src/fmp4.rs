//! ffmpeg's segment muxer writes each segment as a complete little MP4 (`ftyp`, `moov`,
//! fragments) whose timestamps start at zero. HLS wants one init segment and media
//! segments (`moof`/`mdat`) whose decode times are on the file's timeline. This module
//! splits the init off and shifts the fragment times.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub struct TrackInfo {
    pub id: u32,
    pub timescale: u32,
    pub video: bool,
}

struct BoxRef {
    kind: [u8; 4],
    start: usize,
    header: usize,
    end: usize,
}

impl BoxRef {
    fn body(&self) -> std::ops::Range<usize> {
        self.start + self.header..self.end
    }
}

fn boxes(b: &[u8], range: std::ops::Range<usize>) -> Vec<BoxRef> {
    let mut out = vec![];
    let mut pos = range.start;
    while pos + 8 <= range.end.min(b.len()) {
        let size = u32::from_be_bytes(b[pos..pos + 4].try_into().unwrap()) as usize;
        let kind: [u8; 4] = b[pos + 4..pos + 8].try_into().unwrap();
        let (header, size) = if size == 1 {
            if pos + 16 > b.len() {
                break;
            }
            (16, u64::from_be_bytes(b[pos + 8..pos + 16].try_into().unwrap()) as usize)
        } else if size == 0 {
            (8, range.end - pos)
        } else {
            (8, size)
        };
        if size < header || pos + size > range.end.min(b.len()) {
            break;
        }
        out.push(BoxRef { kind, start: pos, header, end: pos + size });
        pos += size;
    }
    out
}

fn find(list: &[BoxRef], kind: &[u8; 4]) -> Option<usize> {
    list.iter().position(|b| &b.kind == kind)
}

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap())
}

/// Length of `ftyp` + `moov` at the start of a (possibly still growing) segment file, when
/// both are complete.
pub fn init_len(raw: &[u8]) -> Option<usize> {
    let top = boxes(raw, 0..raw.len());
    let m = find(&top, b"moov")?;
    find(&top, b"ftyp")?;
    Some(top[m].end)
}

/// Offset of the first fragment (`moof`) in a segment file.
pub fn media_start(raw: &[u8]) -> Option<usize> {
    let top = boxes(raw, 0..raw.len());
    top.iter().find(|b| &b.kind == b"moof").map(|b| b.start)
}

pub fn parse_tracks(init: &[u8]) -> Vec<TrackInfo> {
    let top = boxes(init, 0..init.len());
    let Some(m) = find(&top, b"moov") else { return vec![] };
    let mut out = vec![];
    for trak in boxes(init, top[m].body()).iter().filter(|b| &b.kind == b"trak") {
        let kids = boxes(init, trak.body());
        let (Some(tkhd), Some(mdia)) = (find(&kids, b"tkhd"), find(&kids, b"mdia")) else { continue };
        let tb = kids[tkhd].body().start;
        let id = if init[tb] == 1 { be32(init, tb + 20) } else { be32(init, tb + 12) };
        let mk = boxes(init, kids[mdia].body());
        let (Some(mdhd), Some(hdlr)) = (find(&mk, b"mdhd"), find(&mk, b"hdlr")) else { continue };
        let mb = mk[mdhd].body().start;
        let timescale = if init[mb] == 1 { be32(init, mb + 20) } else { be32(init, mb + 12) };
        let hb = mk[hdlr].body().start;
        let video = &init[hb + 8..hb + 12] == b"vide";
        out.push(TrackInfo { id, timescale, video });
    }
    out
}

struct Traf {
    track: u32,
    tfdt_at: Option<(usize, bool)>, // offset of the value, is 64-bit
    first_cts: i64,
}

fn trafs(b: &[u8], moof: &BoxRef) -> Vec<Traf> {
    let mut out = vec![];
    for traf in boxes(b, moof.body()).iter().filter(|x| &x.kind == b"traf") {
        let kids = boxes(b, traf.body());
        let Some(tfhd) = find(&kids, b"tfhd") else { continue };
        let track = be32(b, kids[tfhd].body().start + 4);
        let tfdt_at = find(&kids, b"tfdt").map(|i| {
            let at = kids[i].body().start;
            (at + 4, b[at] == 1)
        });
        let mut first_cts = 0i64;
        if let Some(i) = find(&kids, b"trun") {
            let at = kids[i].body().start;
            let version = b[at];
            let flags = u32::from_be_bytes([0, b[at + 1], b[at + 2], b[at + 3]]);
            let count = be32(b, at + 4);
            let mut p = at + 8;
            if flags & 0x1 != 0 {
                p += 4;
            }
            if flags & 0x4 != 0 {
                p += 4;
            }
            if count > 0 && flags & 0x800 != 0 {
                for f in [0x100, 0x200, 0x400] {
                    if flags & f != 0 {
                        p += 4;
                    }
                }
                let raw = be32(b, p);
                first_cts = if version >= 1 { raw as i32 as i64 } else { raw as i64 };
            }
        }
        out.push(Traf { track, tfdt_at, first_cts });
    }
    out
}

/// Per-track shift (in the track's own timescale) that puts the first video sample of a
/// segment file at `start_s` presentation time (audio simply starts at `start_s`).
pub fn segment_base(first_media: &[u8], tracks: &[TrackInfo], start_s: f64) -> HashMap<u32, i64> {
    let top = boxes(first_media, 0..first_media.len());
    let mut out = HashMap::new();
    for moof in top.iter().filter(|b| &b.kind == b"moof") {
        for t in trafs(first_media, moof) {
            let Some(info) = tracks.iter().find(|i| i.id == t.track) else { continue };
            let cts = if info.video { t.first_cts } else { 0 };
            // each track's first fragment (ffmpeg starts every track at zero)
            out.entry(t.track).or_insert((start_s * info.timescale as f64).round() as i64 - cts);
        }
    }
    out
}

/// Adds `base` to every fragment's decode time, in place. `media` starts at the first `moof`.
pub fn apply_base(media: &mut [u8], base: &HashMap<u32, i64>) {
    let top = boxes(media, 0..media.len());
    let mut edits: Vec<(usize, bool, i64)> = vec![];
    for moof in top.iter().filter(|b| &b.kind == b"moof") {
        for t in trafs(media, moof) {
            if let (Some((at, wide)), Some(b)) = (t.tfdt_at, base.get(&t.track)) {
                edits.push((at, wide, *b));
            }
        }
    }
    for (at, wide, shift) in edits {
        if wide {
            let v = u64::from_be_bytes(media[at..at + 8].try_into().unwrap()) as i64 + shift;
            media[at..at + 8].copy_from_slice(&(v.max(0) as u64).to_be_bytes());
        } else {
            let v = be32(media, at) as i64 + shift;
            media[at..at + 4].copy_from_slice(&(v.clamp(0, u32::MAX as i64) as u32).to_be_bytes());
        }
    }
}

#[cfg(test)]
pub(crate) mod testutil {
    pub fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(body);
        v
    }

    pub fn track(id: u32, timescale: u32, handler: &[u8; 4]) -> Vec<u8> {
        let mut tkhd = vec![0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0];
        tkhd.extend_from_slice(&id.to_be_bytes());
        tkhd.extend_from_slice(&[0; 68]);
        let mut mdhd = vec![0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        mdhd.extend_from_slice(&timescale.to_be_bytes());
        mdhd.extend_from_slice(&[0; 8]);
        let mut hdlr = vec![0; 8];
        hdlr.extend_from_slice(handler);
        hdlr.extend_from_slice(&[0; 12]);
        let mdia = [bx(b"mdhd", &mdhd), bx(b"hdlr", &hdlr)].concat();
        bx(b"trak", &[bx(b"tkhd", &tkhd), bx(b"mdia", &mdia)].concat())
    }

    pub fn init(tracks: &[(u32, u32, &[u8; 4])]) -> Vec<u8> {
        let moov = bx(b"moov", &tracks.iter().flat_map(|(i, t, h)| track(*i, *t, h)).collect::<Vec<_>>());
        [bx(b"ftyp", b"isom\0\0\0\0isom"), moov].concat()
    }

    /// A fragment with one sample: tfdt (64-bit), and a trun carrying a composition offset.
    pub fn fragment(track: u32, tfdt: u64, cts: u32) -> Vec<u8> {
        let tfhd = bx(b"tfhd", &[&[0, 2, 0, 0][..], &track.to_be_bytes()].concat());
        let mut tf = vec![1, 0, 0, 0];
        tf.extend_from_slice(&tfdt.to_be_bytes());
        let tfdt = bx(b"tfdt", &tf);
        // flags: data offset, duration, size, flags, cts
        let mut trun = vec![0, 0x00, 0x0F, 0x01];
        trun.extend_from_slice(&1u32.to_be_bytes());
        trun.extend_from_slice(&0u32.to_be_bytes());
        for v in [1000u32, 10, 0, cts] {
            trun.extend_from_slice(&v.to_be_bytes());
        }
        let traf = bx(b"traf", &[tfhd, tfdt, bx(b"trun", &trun)].concat());
        [bx(b"moof", &[bx(b"mfhd", &[0; 8]), traf].concat()), bx(b"mdat", &[7; 10])].concat()
    }

    pub fn tfdt_values(media: &[u8]) -> Vec<u64> {
        let mut out = vec![];
        let mut i = 0;
        while i + 8 < media.len() {
            if &media[i..i + 4] == b"tfdt" {
                out.push(u64::from_be_bytes(media[i + 8..i + 16].try_into().unwrap()));
                i += 16;
            }
            i += 1;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::*;
    use super::*;

    #[test]
    fn splits_init_from_media() {
        let mut file = init(&[(1, 12288, b"vide"), (2, 44100, b"soun")]);
        let init_end = file.len();
        file.extend(fragment(1, 0, 1024));
        assert_eq!(init_len(&file), Some(init_end));
        assert_eq!(media_start(&file), Some(init_end));
        assert_eq!(init_len(&file[..init_end - 3]), None, "a half-written moov is not an init");
        let tracks = parse_tracks(&file[..init_end]);
        assert_eq!(tracks, vec![TrackInfo { id: 1, timescale: 12288, video: true }, TrackInfo { id: 2, timescale: 44100, video: false }]);
    }

    #[test]
    fn shifts_fragments_onto_the_file_timeline() {
        let tracks = [TrackInfo { id: 1, timescale: 12288, video: true }, TrackInfo { id: 2, timescale: 44100, video: false }];
        // two fragments of video and audio: relative times 0 and 24576 / 0 and 88200
        let mut media = [fragment(1, 0, 1024), fragment(2, 0, 0), fragment(1, 24576, 1024), fragment(2, 88200, 0)].concat();
        let base = segment_base(&media, &tracks, 20.0);
        // video: 20 s * 12288 minus the first sample's 1024 composition offset; audio: 20 s * 44100
        assert_eq!(base[&1], 245_760 - 1024);
        assert_eq!(base[&2], 882_000);
        apply_base(&mut media, &base);
        assert_eq!(tfdt_values(&media), vec![244_736, 882_000, 244_736 + 24_576, 882_000 + 88_200]);
    }

    #[test]
    fn zero_start_is_a_no_op_apart_from_cts() {
        let tracks = [TrackInfo { id: 1, timescale: 1000, video: true }];
        let mut media = fragment(1, 0, 0);
        let base = segment_base(&media, &tracks, 0.0);
        apply_base(&mut media, &base);
        assert_eq!(tfdt_values(&media), vec![0]);
    }
}
