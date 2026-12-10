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
            (
                16,
                u64::from_be_bytes(b[pos + 8..pos + 16].try_into().unwrap()) as usize,
            )
        } else if size == 0 {
            (8, range.end - pos)
        } else {
            (8, size)
        };
        if size < header || pos + size > range.end.min(b.len()) {
            break;
        }
        out.push(BoxRef {
            kind,
            start: pos,
            header,
            end: pos + size,
        });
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
    let Some(m) = find(&top, b"moov") else {
        return vec![];
    };
    let mut out = vec![];
    for trak in boxes(init, top[m].body())
        .iter()
        .filter(|b| &b.kind == b"trak")
    {
        let kids = boxes(init, trak.body());
        let (Some(tkhd), Some(mdia)) = (find(&kids, b"tkhd"), find(&kids, b"mdia")) else {
            continue;
        };
        let tb = kids[tkhd].body().start;
        let id = if init[tb] == 1 {
            be32(init, tb + 20)
        } else {
            be32(init, tb + 12)
        };
        let mk = boxes(init, kids[mdia].body());
        let (Some(mdhd), Some(hdlr)) = (find(&mk, b"mdhd"), find(&mk, b"hdlr")) else {
            continue;
        };
        let mb = mk[mdhd].body().start;
        let timescale = if init[mb] == 1 {
            be32(init, mb + 20)
        } else {
            be32(init, mb + 12)
        };
        let hb = mk[hdlr].body().start;
        let video = &init[hb + 8..hb + 12] == b"vide";
        out.push(TrackInfo {
            id,
            timescale,
            video,
        });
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
        let Some(tfhd) = find(&kids, b"tfhd") else {
            continue;
        };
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
                first_cts = if version >= 1 {
                    raw as i32 as i64
                } else {
                    raw as i64
                };
            }
        }
        out.push(Traf {
            track,
            tfdt_at,
            first_cts,
        });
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
            let Some(info) = tracks.iter().find(|i| i.id == t.track) else {
                continue;
            };
            let cts = if info.video { t.first_cts } else { 0 };
            // each track's first fragment (ffmpeg starts every track at zero)
            out.entry(t.track)
                .or_insert((start_s * info.timescale as f64).round() as i64 - cts);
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

/// Where each track starts in its ffmpeg run, from a segment file's edit lists: ffmpeg starts
/// every track of every file at zero, and writes in `elst` the presentation time (an empty edit,
/// in the movie timescale) at which the track's `media_time` is shown. That keeps what the zeros
/// throw away: how far apart the audio and video start (tenths of a second at some cuts), and
/// leading frames of an open GOP that display before its keyframe.
#[derive(Debug, Clone, PartialEq)]
pub struct Edits {
    movie_timescale: u32,
    /// track id → (start on the run's timeline in movie units, media_time in track units)
    tracks: HashMap<u32, (u64, i64)>,
}

impl Edits {
    /// The presentation time (seconds into the run) of a track's first shown sample.
    pub fn start_s(&self, track: u32) -> Option<f64> {
        self.tracks
            .get(&track)
            .map(|(e, _)| *e as f64 / self.movie_timescale.max(1) as f64)
    }
}

/// The edit lists of a segment file's `moov`; None when it has none (an older ffmpeg run, or
/// one that wrote them off).
pub fn edits(raw: &[u8]) -> Option<Edits> {
    let top = boxes(raw, 0..raw.len());
    let m = find(&top, b"moov")?;
    let moov = boxes(raw, top[m].body());
    let mvhd = &moov[find(&moov, b"mvhd")?];
    let mb = mvhd.body().start;
    let movie_timescale = if raw[mb] == 1 {
        be32(raw, mb + 20)
    } else {
        be32(raw, mb + 12)
    };
    let mut tracks = HashMap::new();
    for trak in moov.iter().filter(|b| &b.kind == b"trak") {
        let kids = boxes(raw, trak.body());
        let Some(tkhd) = find(&kids, b"tkhd") else {
            continue;
        };
        let tb = kids[tkhd].body().start;
        let id = if raw[tb] == 1 {
            be32(raw, tb + 20)
        } else {
            be32(raw, tb + 12)
        };
        let Some(edts) = find(&kids, b"edts") else {
            continue;
        };
        let ek = boxes(raw, kids[edts].body());
        let Some(elst) = find(&ek, b"elst") else {
            continue;
        };
        let at = ek[elst].body().start;
        let (v, n) = (raw[at], be32(raw, at + 4) as usize);
        let (mut empty, mut media_time, mut p) = (0u64, 0i64, at + 8);
        for _ in 0..n {
            let (dur, mt) = if v == 1 {
                if p + 20 > ek[elst].end {
                    break;
                }
                (
                    u64::from_be_bytes(raw[p..p + 8].try_into().unwrap()),
                    i64::from_be_bytes(raw[p + 8..p + 16].try_into().unwrap()),
                )
            } else {
                if p + 12 > ek[elst].end {
                    break;
                }
                (be32(raw, p) as u64, be32(raw, p + 4) as i32 as i64)
            };
            p += if v == 1 { 20 } else { 12 };
            if mt == -1 {
                empty += dur;
            } else {
                media_time = mt;
                break;
            }
        }
        tracks.insert(id, (empty, media_time));
    }
    (!tracks.is_empty()).then_some(Edits {
        movie_timescale,
        tracks,
    })
}

/// The init segment without edit lists: they describe the first file's offsets only, and a
/// player applies them to every fragment (a later run, a seek, put its audio and video far
/// apart). Fragment times carry the offsets instead (`anchored_base`).
pub fn strip_edits(init: &[u8]) -> Vec<u8> {
    let top = boxes(init, 0..init.len());
    let Some(m) = find(&top, b"moov") else {
        return init.to_vec();
    };
    if top[m].header != 8 {
        return init.to_vec();
    }
    let mut moov_body = vec![];
    for child in boxes(init, top[m].body()) {
        if &child.kind != b"trak" || child.header != 8 {
            moov_body.extend_from_slice(&init[child.start..child.end]);
            continue;
        }
        let mut trak_body = vec![];
        for k in boxes(init, child.body())
            .iter()
            .filter(|k| &k.kind != b"edts")
        {
            trak_body.extend_from_slice(&init[k.start..k.end]);
        }
        moov_body.extend_from_slice(&((trak_body.len() + 8) as u32).to_be_bytes());
        moov_body.extend_from_slice(b"trak");
        moov_body.extend_from_slice(&trak_body);
    }
    let mut out = init[..top[m].start].to_vec();
    out.extend_from_slice(&((moov_body.len() + 8) as u32).to_be_bytes());
    out.extend_from_slice(b"moov");
    out.extend_from_slice(&moov_body);
    out.extend_from_slice(&init[top[m].end..]);
    out
}

/// Where a run's zero is on the file's timeline: its first file's video keyframe is the plan
/// boundary the run started at (`first_boundary_s`), shown at the time the edit list gives it.
pub fn run_zero(first_file: &Edits, tracks: &[TrackInfo], first_boundary_s: f64) -> Option<f64> {
    let t = tracks.iter().find(|t| t.video).or(tracks.first())?;
    Some(first_boundary_s - first_file.start_s(t.id)?)
}

/// Per-track shift that puts a segment file's samples where they are in the source: the run's
/// zero (`run_zero_s`) plus each track's own start in the run, so audio and video keep the
/// offsets they had, and a cut that landed off the plan still joins up with its neighbours.
pub fn anchored_base(
    edits: &Edits,
    tracks: &[TrackInfo],
    run_zero_s: f64,
) -> Option<HashMap<u32, i64>> {
    let mut out = HashMap::new();
    for t in tracks {
        let (empty, media_time) = *edits.tracks.get(&t.id)?;
        let start = run_zero_s + empty as f64 / edits.movie_timescale.max(1) as f64;
        out.insert(
            t.id,
            (start * t.timescale as f64).round() as i64 - media_time,
        );
    }
    Some(out)
}

/// Drops an open GOP's leading frames from the first fragment of `track`: the frames that follow
/// the keyframe in decode order but display before it. At the start of an ffmpeg run they can't
/// be decoded (what they refer to was never read), and ffmpeg has no decode times for them, so it
/// stacks them on one timestamp with no duration. The fragment's sample table is split around
/// them; their bytes stay in the `mdat`, unreferenced. None: nothing to drop, or a layout this
/// doesn't handle (left as it is).
pub fn drop_leading(media: &[u8], track: u32) -> Option<Vec<u8>> {
    let top = boxes(media, 0..media.len());
    let moof = top.iter().find(|b| &b.kind == b"moof")?;
    if moof.header != 8 {
        return None;
    }
    let kids = boxes(media, moof.body());
    let ti = kids.iter().position(|t| {
        &t.kind == b"traf"
            && boxes(media, t.body())
                .iter()
                .any(|k| &k.kind == b"tfhd" && be32(media, k.body().start + 4) == track)
    })?;
    let traf = &kids[ti];
    let tk = boxes(media, traf.body());
    let tfhd = &tk[find(&tk, b"tfhd")?];
    let hb = tfhd.body().start;
    let hflags = u32::from_be_bytes([0, media[hb + 1], media[hb + 2], media[hb + 3]]);
    if hflags & 0x1 != 0 || tk.iter().filter(|k| &k.kind == b"trun").count() != 1 {
        return None;
    }
    let mut p = hb + 8;
    if hflags & 0x2 != 0 {
        p += 4;
    }
    let default_dur = (hflags & 0x8 != 0).then(|| be32(media, p));
    if hflags & 0x8 != 0 {
        p += 4;
    }
    let default_size = (hflags & 0x10 != 0).then(|| be32(media, p));
    let trun = &tk[find(&tk, b"trun")?];
    let rb = trun.body().start;
    let (version, flags, count) = (
        media[rb],
        u32::from_be_bytes([0, media[rb + 1], media[rb + 2], media[rb + 3]]),
        be32(media, rb + 4) as usize,
    );
    if flags & 0x1 == 0 || flags & 0x800 == 0 || count < 2 {
        return None;
    }
    let mut q = rb + 8;
    let data_offset = be32(media, q) as i32 as i64;
    q += 4;
    let first_flags = (flags & 0x4 != 0).then(|| be32(media, q));
    if flags & 0x4 != 0 {
        q += 4;
    }
    // (duration, size, flags, composition offset)
    let mut samples = Vec::with_capacity(count);
    for _ in 0..count {
        let mut field = |bit: u32| {
            (flags & bit != 0).then(|| {
                let v = be32(media, q);
                q += 4;
                v
            })
        };
        let (d, sz, fl, c) = (field(0x100), field(0x200), field(0x400), field(0x800));
        let c = c
            .map(|c| {
                if version >= 1 {
                    c as i32 as i64
                } else {
                    c as i64
                }
            })
            .unwrap_or(0);
        samples.push((d.or(default_dur)?, sz.or(default_size)?, fl, c));
    }
    if q > trun.end {
        return None;
    }
    let mut t = 0i64;
    let comps: Vec<i64> = samples
        .iter()
        .map(|s| {
            let c = t + s.3;
            t += s.0 as i64;
            c
        })
        .collect();
    let leading = comps[1..].iter().take_while(|c| **c < comps[0]).count();
    if leading == 0 {
        return None;
    }
    // trun A: the keyframe, holding the dropped frames' durations so the decode times after it
    // don't move; trun B: everything after the leading frames
    let mut first = samples[0];
    first.0 += samples[1..=leading].iter().map(|s| s.0).sum::<u32>();
    let skipped: i64 = samples[..=leading].iter().map(|s| s.1 as i64).sum();
    let write = |list: &[(u32, u32, Option<u32>, i64)], offset: i64, first_flags: Option<u32>| {
        let f = (flags & !0x4) | 0x1 | 0x100 | 0x200 | if first_flags.is_some() { 0x4 } else { 0 };
        let mut body = vec![version];
        body.extend_from_slice(&f.to_be_bytes()[1..]);
        body.extend_from_slice(&(list.len() as u32).to_be_bytes());
        body.extend_from_slice(&(offset as i32).to_be_bytes());
        if let Some(ff) = first_flags {
            body.extend_from_slice(&ff.to_be_bytes());
        }
        for (d, sz, fl, c) in list {
            body.extend_from_slice(&d.to_be_bytes());
            body.extend_from_slice(&sz.to_be_bytes());
            if let Some(fl) = fl {
                body.extend_from_slice(&fl.to_be_bytes());
            }
            body.extend_from_slice(&(*c as i32 as u32).to_be_bytes());
        }
        let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        b.extend_from_slice(b"trun");
        b.extend_from_slice(&body);
        b
    };
    let a_len = write(&[first], 0, first_flags).len();
    let rest = &samples[leading + 1..];
    let b_len = if rest.is_empty() {
        0
    } else {
        write(rest, 0, None).len()
    };
    let delta = (a_len + b_len) as i64 - (trun.end - trun.start) as i64;
    // rebuild this traf with the two truns, every other traf as it is; every trun in the moof
    // points into the mdat after it, which moves by `delta`
    let mut new_traf_body = vec![];
    for k in &tk {
        if &k.kind == b"trun" {
            new_traf_body.extend(write(&[first], data_offset + delta, first_flags));
            if !rest.is_empty() {
                new_traf_body.extend(write(rest, data_offset + delta + skipped, None));
            }
        } else {
            new_traf_body.extend_from_slice(&media[k.start..k.end]);
        }
    }
    let mut moof_body = vec![];
    for (i, k) in kids.iter().enumerate() {
        if i == ti {
            moof_body.extend_from_slice(&((new_traf_body.len() + 8) as u32).to_be_bytes());
            moof_body.extend_from_slice(b"traf");
            moof_body.extend_from_slice(&new_traf_body);
        } else if &k.kind == b"traf" {
            let mut b = media[k.start..k.end].to_vec();
            for r in boxes(media, k.body()).iter().filter(|r| &r.kind == b"trun") {
                let at = r.body().start - k.start;
                let rflags = u32::from_be_bytes([0, b[at + 1], b[at + 2], b[at + 3]]);
                if rflags & 0x1 != 0 {
                    let off =
                        i32::from_be_bytes(b[at + 8..at + 12].try_into().unwrap()) as i64 + delta;
                    b[at + 8..at + 12].copy_from_slice(&(off as i32).to_be_bytes());
                }
            }
            moof_body.extend(b);
        } else {
            moof_body.extend_from_slice(&media[k.start..k.end]);
        }
    }
    let mut out = media[..moof.start].to_vec();
    out.extend_from_slice(&((moof_body.len() + 8) as u32).to_be_bytes());
    out.extend_from_slice(b"moof");
    out.extend_from_slice(&moof_body);
    out.extend_from_slice(&media[moof.end..]);
    Some(out)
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
        let moov = bx(
            b"moov",
            &tracks
                .iter()
                .flat_map(|(i, t, h)| track(*i, *t, h))
                .collect::<Vec<_>>(),
        );
        [bx(b"ftyp", b"isom\0\0\0\0isom"), moov].concat()
    }

    /// An init with an `mvhd` (movie timescale 1000) and, per track, an edit list: an empty edit
    /// of `empty` ms, then the media from `media_time`.
    pub fn init_with_edits(tracks: &[(u32, u32, &[u8; 4], u32, i32)]) -> Vec<u8> {
        let mut mvhd = vec![0u8; 12];
        mvhd.extend_from_slice(&1000u32.to_be_bytes());
        mvhd.extend_from_slice(&[0; 84]);
        let mut body = bx(b"mvhd", &mvhd);
        for (id, ts, h, empty, mt) in tracks {
            let t = track(*id, *ts, h);
            let mut elst = vec![0, 0, 0, 0];
            elst.extend_from_slice(&2u32.to_be_bytes());
            for (d, m) in [(*empty, -1i32), (0, *mt)] {
                elst.extend_from_slice(&d.to_be_bytes());
                elst.extend_from_slice(&m.to_be_bytes());
                elst.extend_from_slice(&[0, 1, 0, 0]);
            }
            let edts = bx(b"edts", &bx(b"elst", &elst));
            // trak = tkhd, edts, mdia
            let kids = &t[8..];
            let tkhd_len = u32::from_be_bytes(kids[..4].try_into().unwrap()) as usize;
            body.extend(bx(
                b"trak",
                &[&kids[..tkhd_len], &edts[..], &kids[tkhd_len..]].concat(),
            ));
        }
        [bx(b"ftyp", b"isom\0\0\0\0isom"), bx(b"moov", &body)].concat()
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
        [
            bx(b"moof", &[bx(b"mfhd", &[0; 8]), traf].concat()),
            bx(b"mdat", &[7; 10]),
        ]
        .concat()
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
        assert_eq!(
            init_len(&file[..init_end - 3]),
            None,
            "a half-written moov is not an init"
        );
        let tracks = parse_tracks(&file[..init_end]);
        assert_eq!(
            tracks,
            vec![
                TrackInfo {
                    id: 1,
                    timescale: 12288,
                    video: true
                },
                TrackInfo {
                    id: 2,
                    timescale: 44100,
                    video: false
                }
            ]
        );
    }

    #[test]
    fn shifts_fragments_onto_the_file_timeline() {
        let tracks = [
            TrackInfo {
                id: 1,
                timescale: 12288,
                video: true,
            },
            TrackInfo {
                id: 2,
                timescale: 44100,
                video: false,
            },
        ];
        // two fragments of video and audio: relative times 0 and 24576 / 0 and 88200
        let mut media = [
            fragment(1, 0, 1024),
            fragment(2, 0, 0),
            fragment(1, 24576, 1024),
            fragment(2, 88200, 0),
        ]
        .concat();
        let base = segment_base(&media, &tracks, 20.0);
        // video: 20 s * 12288 minus the first sample's 1024 composition offset; audio: 20 s * 44100
        assert_eq!(base[&1], 245_760 - 1024);
        assert_eq!(base[&2], 882_000);
        apply_base(&mut media, &base);
        assert_eq!(
            tfdt_values(&media),
            vec![244_736, 882_000, 244_736 + 24_576, 882_000 + 88_200]
        );
    }

    #[test]
    fn edit_lists_place_each_track_where_it_is_in_the_source() {
        // a run's first file: video shown from 83 ms (its keyframe, composition offset 1328 of
        // 16000), audio from 22 ms
        let first = init_with_edits(&[(1, 16000, b"vide", 83, 1328), (2, 48000, b"soun", 22, 0)]);
        let tracks = parse_tracks(&first);
        let e = edits(&first).unwrap();
        assert_eq!(e.start_s(1), Some(0.083));
        // the run began at the keyframe at 1119.16 s
        let zero = run_zero(&e, &tracks, 1119.16).unwrap();
        assert!((zero - 1119.077).abs() < 1e-9);
        // a later file of the run, cut at an open-GOP keyframe: video shown from 111.027 s at
        // media time 4000 (leading frames before it), audio from 110.806 s
        let later = edits(&init_with_edits(&[
            (1, 16000, b"vide", 111_027, 4000),
            (2, 48000, b"soun", 110_806, 0),
        ]))
        .unwrap();
        let base = anchored_base(&later, &tracks, zero).unwrap();
        // video's keyframe (composition 4000) lands at 1230.104 s, audio's first sample 0.221 s earlier
        assert_eq!(base[&1] + 4000, (1230.104 * 16000.0_f64).round() as i64);
        assert_eq!(base[&2], (1229.883 * 48000.0_f64).round() as i64);
        // a file without edit lists has none
        assert!(edits(&init(&[(1, 1000, b"vide")])).is_none());
    }

    #[test]
    fn the_init_goes_out_without_edit_lists() {
        let with = init_with_edits(&[(1, 16000, b"vide", 83, 1328), (2, 48000, b"soun", 22, 0)]);
        let without = strip_edits(&with);
        assert!(edits(&without).is_none());
        assert!(!without.windows(4).any(|w| w == b"edts"));
        assert_eq!(init_len(&without), Some(without.len()));
        assert_eq!(parse_tracks(&without), parse_tracks(&with));
        assert_eq!(strip_edits(&without), without);
    }

    /// A moof with a video traf (samples: duration, size, composition offset) and an audio traf
    /// of one 10-byte sample, then an mdat with each sample's bytes set to its index.
    fn open_gop_fragment(video: &[(u32, u32, u32)]) -> Vec<u8> {
        let trun = |list: &[(u32, u32, u32)], offset: u32, cts: bool| {
            let mut b = vec![0, 0, 0x0B | if cts { 0x08 } else { 0 }, 0x01];
            b[2] = if cts { 0x0B } else { 0x03 };
            b.extend_from_slice(&(list.len() as u32).to_be_bytes());
            b.extend_from_slice(&offset.to_be_bytes());
            for (d, sz, c) in list {
                b.extend_from_slice(&d.to_be_bytes());
                b.extend_from_slice(&sz.to_be_bytes());
                if cts {
                    b.extend_from_slice(&c.to_be_bytes());
                }
            }
            bx(b"trun", &b)
        };
        let traf = |id: u32, t: Vec<u8>| {
            bx(
                b"traf",
                &[
                    bx(b"tfhd", &[&[0, 2, 0, 0][..], &id.to_be_bytes()].concat()),
                    bx(b"tfdt", &[0; 12]),
                    t,
                ]
                .concat(),
            )
        };
        let build = |vo: u32, ao: u32| {
            bx(
                b"moof",
                &[
                    bx(b"mfhd", &[0; 8]),
                    traf(1, trun(video, vo, true)),
                    traf(2, trun(&[(1024, 10, 0)], ao, false)),
                ]
                .concat(),
            )
        };
        let moof_len = build(0, 0).len() as u32;
        let vbytes: u32 = video.iter().map(|v| v.1).sum();
        let moof = build(moof_len + 8, moof_len + 8 + vbytes);
        let mut mdat = vec![];
        for (i, (_, sz, _)) in video.iter().enumerate() {
            mdat.extend(std::iter::repeat_n(i as u8 + 1, *sz as usize));
        }
        mdat.extend([0xAA; 10]);
        [moof, bx(b"mdat", &mdat)].concat()
    }

    /// (track, duration, first byte of its data) of every sample, read the way a player does.
    fn samples(media: &[u8]) -> Vec<(u32, u32, u8)> {
        let top = boxes(media, 0..media.len());
        let moof = &top[0];
        let mut out = vec![];
        for traf in boxes(media, moof.body())
            .iter()
            .filter(|b| &b.kind == b"traf")
        {
            let tk = boxes(media, traf.body());
            let id = be32(media, tk[0].body().start + 4);
            for trun in tk.iter().filter(|b| &b.kind == b"trun") {
                let rb = trun.body().start;
                let flags = be32(media, rb) & 0xFFFFFF;
                let n = be32(media, rb + 4);
                let mut at = moof.start + be32(media, rb + 8) as usize;
                let mut q = rb + 12 + if flags & 4 != 0 { 4 } else { 0 };
                for _ in 0..n {
                    let d = be32(media, q);
                    let sz = be32(media, q + 4) as usize;
                    q += 8 + if flags & 0x800 != 0 { 4 } else { 0 };
                    out.push((id, d, media[at]));
                    at += sz;
                }
            }
        }
        out
    }

    #[test]
    fn a_runs_first_keyframe_loses_its_leading_frames() {
        // keyframe shown at 4 (cts 4), three leading frames shown at 1..3, stacked with no
        // duration as ffmpeg leaves them at a run's start, then frames shown at 5, 6
        let media = open_gop_fragment(&[
            (0, 5, 4),
            (0, 3, 1),
            (0, 3, 1),
            (1, 3, 1),
            (1, 4, 4),
            (1, 4, 4),
        ]);
        assert_eq!(samples(&media).len(), 7);
        let out = drop_leading(&media, 1).unwrap();
        // the keyframe (data 1), then the frames after the leading ones (data 5, 6); the audio
        // still points at its own bytes; the keyframe takes the dropped durations
        assert_eq!(
            samples(&out),
            vec![(1, 1, 1), (1, 1, 5), (1, 1, 6), (2, 1024, 0xAA)]
        );
        assert_eq!(media_start(&out), Some(0));
        // nothing to drop: a closed GOP
        assert!(drop_leading(&open_gop_fragment(&[(1, 5, 2), (1, 3, 3), (1, 3, 1)]), 1).is_none());
        // a GOP that is only its keyframe and leading frames
        assert_eq!(
            samples(&drop_leading(&open_gop_fragment(&[(1, 5, 3), (1, 3, 1)]), 1).unwrap()),
            vec![(1, 2, 1), (2, 1024, 0xAA)]
        );
    }

    #[test]
    fn zero_start_is_a_no_op_apart_from_cts() {
        let tracks = [TrackInfo {
            id: 1,
            timescale: 1000,
            video: true,
        }];
        let mut media = fragment(1, 0, 0);
        let base = segment_base(&media, &tracks, 0.0);
        apply_base(&mut media, &base);
        assert_eq!(tfdt_values(&media), vec![0]);
    }
}
