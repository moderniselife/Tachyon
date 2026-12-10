//! Chapter list of an M4B audiobook: the Nero `chpl` atom inside `moov/udta`.
//! (QuickTime chapter *tracks* are not read.)

use std::io::{Read, Seek, SeekFrom};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chapter {
    pub title: String,
    pub start_ms: u64,
}

const MAX_MOOV: u64 = 64 << 20;

fn header<R: Read + Seek>(r: &mut R, end: u64) -> Option<([u8; 4], u64, u64)> {
    let at = r.stream_position().ok()?;
    if at + 8 > end {
        return None;
    }
    let mut h = [0u8; 8];
    r.read_exact(&mut h).ok()?;
    let mut size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
    let kind = [h[4], h[5], h[6], h[7]];
    let mut hlen = 8;
    if size == 1 {
        let mut b = [0u8; 8];
        r.read_exact(&mut b).ok()?;
        size = u64::from_be_bytes(b);
        hlen = 16;
    } else if size == 0 {
        size = end - at;
    }
    (size >= hlen && at + size <= end).then_some((kind, at + hlen, at + size))
}

/// Chapters of the file, in order; empty when there is no `chpl` atom.
pub fn read_chapters<R: Read + Seek>(r: &mut R, file_size: u64) -> Vec<Chapter> {
    if r.seek(SeekFrom::Start(0)).is_err() {
        return Vec::new();
    }
    // find moov at the top level, skipping mdat by seeking
    let moov = loop {
        let Some((kind, body, end)) = header(r, file_size) else {
            return Vec::new();
        };
        if &kind == b"moov" {
            break (body, end);
        }
        if r.seek(SeekFrom::Start(end)).is_err() {
            return Vec::new();
        }
    };
    if moov.1 - moov.0 > MAX_MOOV || r.seek(SeekFrom::Start(moov.0)).is_err() {
        return Vec::new();
    }
    let mut buf = vec![0u8; (moov.1 - moov.0) as usize];
    if r.read_exact(&mut buf).is_err() {
        return Vec::new();
    }
    let Some(udta) = find_box(&buf, b"udta") else {
        return Vec::new();
    };
    let Some(chpl) = find_box(udta, b"chpl") else {
        return Vec::new();
    };
    parse_chpl(chpl)
}

/// The body of the first child box of `kind` in `data` (a sequence of boxes).
fn find_box<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    let mut i = 0usize;
    while i + 8 <= data.len() {
        let size = u32::from_be_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
        let size = if size == 0 { data.len() - i } else { size };
        if size < 8 || i + size > data.len() {
            return None;
        }
        if &data[i + 4..i + 8] == kind {
            return Some(&data[i + 8..i + size]);
        }
        i += size;
    }
    None
}

fn parse_chpl(b: &[u8]) -> Vec<Chapter> {
    // version(1) flags(3); version 1 has 4 reserved bytes; then the count (1 byte)
    for skip in [8usize, 4] {
        if let Some(c) = parse_chpl_at(b, skip) {
            return c;
        }
    }
    Vec::new()
}

fn parse_chpl_at(b: &[u8], skip: usize) -> Option<Vec<Chapter>> {
    let count = *b.get(skip)? as usize;
    let mut i = skip + 1;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let t = u64::from_be_bytes(b.get(i..i + 8)?.try_into().ok()?);
        let len = *b.get(i + 8)? as usize;
        let title = String::from_utf8_lossy(b.get(i + 9..i + 9 + len)?).into_owned();
        out.push(Chapter {
            title,
            start_ms: t / 10_000,
        });
        i += 9 + len;
    }
    (i == b.len() && out.windows(2).all(|w| w[0].start_ms <= w[1].start_ms)).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn mp4_box(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend(kind);
        v.extend(body);
        v
    }

    #[test]
    fn chpl_in_moov_after_a_big_mdat() {
        let mut chpl = vec![1, 0, 0, 0, 0, 0, 0, 0, 2];
        for (t, name) in [(0u64, "Intro"), (90_000 * 10_000, "Chapter 1")] {
            chpl.extend(t.to_be_bytes());
            chpl.push(name.len() as u8);
            chpl.extend(name.as_bytes());
        }
        let moov = mp4_box(b"moov", &mp4_box(b"udta", &mp4_box(b"chpl", &chpl)));
        let mut file = mp4_box(b"ftyp", b"M4B \0\0\0\0");
        file.extend(mp4_box(b"mdat", &vec![0u8; 5000]));
        file.extend(moov);
        let size = file.len() as u64;
        let ch = read_chapters(&mut Cursor::new(file), size);
        assert_eq!(
            ch,
            [
                Chapter {
                    title: "Intro".into(),
                    start_ms: 0
                },
                Chapter {
                    title: "Chapter 1".into(),
                    start_ms: 90_000
                }
            ]
        );
    }

    #[test]
    fn no_chapters_is_empty() {
        let file = mp4_box(b"ftyp", b"M4B \0\0\0\0");
        let n = file.len() as u64;
        assert!(read_chapters(&mut Cursor::new(file), n).is_empty());
    }
}
