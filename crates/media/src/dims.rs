//! Image dimensions from the file header (JPEG, PNG, GIF, WebP, BMP) without decoding pixels.

use std::io::{Read, Seek, SeekFrom};

fn u16be(b: &[u8]) -> u32 {
    u16::from_be_bytes([b[0], b[1]]) as u32
}

fn u32be(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// `(width, height)` as stored (before any EXIF rotation), or `None` for a format we do not know.
pub fn image_size<R: Read + Seek>(r: &mut R) -> Option<(u32, u32)> {
    r.seek(SeekFrom::Start(0)).ok()?;
    let mut head = [0u8; 32];
    let n = read_up_to(r, &mut head);
    let h = &head[..n];
    if h.len() >= 24 && h.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((u32be(&h[16..20]), u32be(&h[20..24])));
    }
    if h.len() >= 10 && (h.starts_with(b"GIF87a") || h.starts_with(b"GIF89a")) {
        return Some((
            u16::from_le_bytes([h[6], h[7]]) as u32,
            u16::from_le_bytes([h[8], h[9]]) as u32,
        ));
    }
    if h.len() >= 26 && h.starts_with(b"BM") {
        let w = i32::from_le_bytes([h[18], h[19], h[20], h[21]]);
        let hh = i32::from_le_bytes([h[22], h[23], h[24], h[25]]);
        return Some((w.unsigned_abs(), hh.unsigned_abs()));
    }
    if h.len() >= 30 && h.starts_with(b"RIFF") && &h[8..12] == b"WEBP" {
        return match &h[12..16] {
            b"VP8X" => Some((
                1 + (h[24] as u32 | (h[25] as u32) << 8 | (h[26] as u32) << 16),
                1 + (h[27] as u32 | (h[28] as u32) << 8 | (h[29] as u32) << 16),
            )),
            b"VP8L" => {
                let b = u32::from_le_bytes([h[21], h[22], h[23], h[24]]);
                Some((1 + (b & 0x3FFF), 1 + ((b >> 14) & 0x3FFF)))
            }
            b"VP8 " => Some((
                (u16::from_le_bytes([h[26], h[27]]) & 0x3FFF) as u32,
                (u16::from_le_bytes([h[28], h[29]]) & 0x3FFF) as u32,
            )),
            _ => None,
        };
    }
    if h.starts_with(&[0xFF, 0xD8]) {
        return jpeg_size(r);
    }
    None
}

fn read_up_to<R: Read>(r: &mut R, buf: &mut [u8]) -> usize {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => n += k,
        }
    }
    n
}

fn jpeg_size<R: Read + Seek>(r: &mut R) -> Option<(u32, u32)> {
    r.seek(SeekFrom::Start(2)).ok()?;
    for _ in 0..256 {
        // find the next marker
        let mut b = [0u8; 1];
        loop {
            r.read_exact(&mut b).ok()?;
            if b[0] == 0xFF {
                break;
            }
        }
        let mut m = b;
        while m[0] == 0xFF {
            r.read_exact(&mut m).ok()?;
        }
        let marker = m[0];
        if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) || marker == 0x00 {
            continue;
        }
        if marker == 0xD9 || marker == 0xDA {
            return None;
        }
        let mut len = [0u8; 2];
        r.read_exact(&mut len).ok()?;
        let len = u16be(&len) as i64;
        if (0xC0..=0xCF).contains(&marker) && marker != 0xC4 && marker != 0xC8 && marker != 0xCC {
            let mut sof = [0u8; 5];
            r.read_exact(&mut sof).ok()?;
            return Some((u16be(&sof[3..5]), u16be(&sof[1..3])));
        }
        r.seek(SeekFrom::Current(len - 2)).ok()?;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn png_gif_and_jpeg_headers() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        png.extend(300u32.to_be_bytes());
        png.extend(200u32.to_be_bytes());
        png.extend([0u8; 16]);
        assert_eq!(image_size(&mut Cursor::new(png)), Some((300, 200)));

        let mut gif = b"GIF89a".to_vec();
        gif.extend([0x40, 0x01, 0xC8, 0x00]);
        gif.extend([0u8; 20]);
        assert_eq!(image_size(&mut Cursor::new(gif)), Some((320, 200)));

        // SOI, APP0 (len 4), SOF0: len 11, precision 8, height 480, width 640
        let mut jpg = vec![
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0, 0, 0xFF, 0xC0, 0x00, 0x0B, 8,
        ];
        jpg.extend([0x01, 0xE0, 0x02, 0x80, 3, 0, 0, 0]);
        assert_eq!(image_size(&mut Cursor::new(jpg)), Some((640, 480)));
        assert_eq!(
            image_size(&mut Cursor::new(b"not an image at all".to_vec())),
            None
        );
    }
}
