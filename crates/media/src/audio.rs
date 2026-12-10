//! Audio tags and properties with lofty, plus the gapless facts lofty does not expose
//! (the LAME encoder delay and padding of an MP3, the iTunSMPB atom of an M4A).

use std::io::{Read, Seek, SeekFrom};

use lofty::config::ParseOptions;
use lofty::file::{AudioFile, FileType, TaggedFileExt};
use lofty::mp4::{Mp4Codec, Mp4File};
use lofty::picture::PictureType;
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, Tag};

use crate::{MediaError, Result};

/// Embedded cover art.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cover {
    pub bytes: Vec<u8>,
    pub mime: Option<String>,
}

/// Everything the catalog keeps about one audio file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AudioMeta {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album_artist: Option<String>,
    pub album: Option<String>,
    pub track: Option<u32>,
    pub track_total: Option<u32>,
    pub disc: Option<u32>,
    pub disc_total: Option<u32>,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub compilation: bool,
    pub duration_ms: Option<u64>,
    pub codec: String,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u8>,
    pub bit_depth: Option<u8>,
    pub rg_track_gain: Option<f32>,
    pub rg_track_peak: Option<f32>,
    pub rg_album_gain: Option<f32>,
    pub rg_album_peak: Option<f32>,
    /// Samples of silence the encoder put before and after the music (0 = none, `None` = unknown).
    pub encoder_delay: Option<u32>,
    pub encoder_padding: Option<u32>,
    pub lyrics: Option<String>,
    pub mbid_release: Option<String>,
    pub mbid_track: Option<String>,
    pub cover: Option<Cover>,
}

fn codec_name(t: FileType) -> &'static str {
    match t {
        FileType::Mpeg => "mp3",
        FileType::Flac => "flac",
        FileType::Opus => "opus",
        FileType::Vorbis => "vorbis",
        FileType::Speex => "speex",
        FileType::Aac => "aac",
        FileType::Wav => "pcm",
        FileType::Aiff => "pcm",
        FileType::Ape => "ape",
        FileType::Mpc => "mpc",
        FileType::WavPack => "wavpack",
        _ => "unknown",
    }
}

fn text(tag: &Tag, key: &ItemKey) -> Option<String> {
    tag.get_string(key)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// "-6.48 dB", "+3.2dB", "0.98" to a number.
fn number(s: &str) -> Option<f32> {
    let t = s
        .trim()
        .trim_end_matches(|c: char| c.is_alphabetic())
        .trim();
    t.trim_start_matches('+')
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
}

/// A year from "2019", "2019-05-03" or "2019-05-03T10:00".
fn year_of(s: &str) -> Option<i32> {
    let y: i32 = s.trim().get(..4)?.parse().ok()?;
    (1000..=2999).contains(&y).then_some(y)
}

/// Reads tags and properties. `Err` when lofty cannot make sense of the file.
pub fn read_audio<R: Read + Seek>(mut reader: R) -> Result<AudioMeta> {
    let opts = ParseOptions::new().read_cover_art(true);
    let probe = Probe::new(&mut reader)
        .guess_file_type()
        .map_err(|e| MediaError::Unreadable(e.to_string()))?;
    let file_type = probe
        .file_type()
        .ok_or_else(|| MediaError::Unsupported("not a known audio format".into()))?;
    reader.seek(SeekFrom::Start(0))?;

    let mut m = AudioMeta {
        codec: codec_name(file_type).to_string(),
        ..Default::default()
    };
    let tag: Option<Tag> = if file_type == FileType::Mp4 {
        let f = Mp4File::read_from(&mut reader, opts)
            .map_err(|e| MediaError::Unreadable(e.to_string()))?;
        let p = f.properties();
        m.codec = match p.codec() {
            Mp4Codec::ALAC => "alac",
            Mp4Codec::MP3 => "mp3",
            Mp4Codec::FLAC => "flac",
            _ => "aac",
        }
        .into();
        m.duration_ms = Some(p.duration().as_millis() as u64);
        m.bitrate_kbps = Some(p.audio_bitrate()).filter(|b| *b > 0);
        m.sample_rate = Some(p.sample_rate()).filter(|b| *b > 0);
        m.channels = Some(p.channels()).filter(|b| *b > 0);
        m.bit_depth = p.bit_depth();
        f.ilst().cloned().map(Tag::from)
    } else {
        let tagged = lofty::probe::Probe::with_file_type(&mut reader, file_type)
            .options(opts)
            .read()
            .map_err(|e| MediaError::Unreadable(e.to_string()))?;
        let p = tagged.properties();
        m.duration_ms = Some(p.duration().as_millis() as u64);
        m.bitrate_kbps = p.audio_bitrate().filter(|b| *b > 0);
        m.sample_rate = p.sample_rate().filter(|b| *b > 0);
        m.channels = p.channels().filter(|b| *b > 0);
        m.bit_depth = p.bit_depth();
        tagged.primary_tag().or_else(|| tagged.first_tag()).cloned()
    };

    if let Some(tag) = tag {
        m.title = tag
            .title()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        m.artist = tag
            .artist()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        m.album = tag
            .album()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        m.genre = tag
            .genre()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        m.album_artist = text(&tag, &ItemKey::AlbumArtist);
        m.track = tag.track();
        m.track_total = tag.track_total();
        m.disc = tag.disk();
        m.disc_total = tag.disk_total();
        if m.disc.is_none() {
            if let Some(v) = tag.get_string(&ItemKey::DiscNumber) {
                let (a, b) = v.split_once('/').unwrap_or((v, ""));
                m.disc = a.trim().parse().ok();
                m.disc_total = m.disc_total.or(b.trim().parse().ok());
            }
        }
        if m.disc.is_none() {
            // Vorbis comments written as DISC=2/3 (ffmpeg, some taggers) instead of DISCNUMBER
            for item in tag.items() {
                if matches!(item.key(), ItemKey::Unknown(k) if k.eq_ignore_ascii_case("disc")) {
                    if let Some(v) = item.value().text() {
                        let (a, b) = v.split_once('/').unwrap_or((v, ""));
                        m.disc = a.trim().parse().ok();
                        m.disc_total = m.disc_total.or(b.trim().parse().ok());
                    }
                }
            }
        }
        m.year = tag
            .year()
            .map(|y| y as i32)
            .filter(|y| (1000..=2999).contains(y))
            .or_else(|| {
                text(&tag, &ItemKey::RecordingDate)
                    .as_deref()
                    .and_then(year_of)
            })
            .or_else(|| {
                text(&tag, &ItemKey::ReleaseDate)
                    .as_deref()
                    .and_then(year_of)
            })
            .or_else(|| {
                text(&tag, &ItemKey::OriginalReleaseDate)
                    .as_deref()
                    .and_then(year_of)
            });
        m.compilation = matches!(
            text(&tag, &ItemKey::FlagCompilation).as_deref(),
            Some("1") | Some("true")
        );
        m.rg_track_gain = text(&tag, &ItemKey::ReplayGainTrackGain)
            .as_deref()
            .and_then(number);
        m.rg_track_peak = text(&tag, &ItemKey::ReplayGainTrackPeak)
            .as_deref()
            .and_then(number);
        m.rg_album_gain = text(&tag, &ItemKey::ReplayGainAlbumGain)
            .as_deref()
            .and_then(number);
        m.rg_album_peak = text(&tag, &ItemKey::ReplayGainAlbumPeak)
            .as_deref()
            .and_then(number);
        m.lyrics = text(&tag, &ItemKey::Lyrics);
        m.mbid_release = text(&tag, &ItemKey::MusicBrainzReleaseId);
        m.mbid_track = text(&tag, &ItemKey::MusicBrainzRecordingId);
        let pic = tag
            .pictures()
            .iter()
            .find(|p| p.pic_type() == PictureType::CoverFront)
            .or_else(|| tag.pictures().first());
        m.cover = pic.map(|p| Cover {
            bytes: p.data().to_vec(),
            mime: p.mime_type().map(|t| t.to_string()),
        });
        // M4A: iTunSMPB carries the encoder delay and padding
        for item in tag.items() {
            if format!("{:?}", item.key())
                .to_ascii_lowercase()
                .contains("itunsmpb")
            {
                if let Some(s) = item.value().text() {
                    if let Some((d, p)) = parse_itunsmpb(s) {
                        m.encoder_delay = Some(d);
                        m.encoder_padding = Some(p);
                    }
                }
            }
        }
    }

    if file_type == FileType::Mpeg && m.encoder_delay.is_none() {
        reader.seek(SeekFrom::Start(0))?;
        let mut head = vec![0u8; 16 << 10];
        let n = read_up_to(&mut reader, &mut head)?;
        head.truncate(n);
        if let Some((d, p)) = lame_gapless(&head) {
            m.encoder_delay = Some(d);
            m.encoder_padding = Some(p);
        }
    }
    Ok(m)
}

fn read_up_to<R: Read>(r: &mut R, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// `" 00000000 00000840 000001CA 0000000000A9E8E6 ..."`: delay and padding are the 2nd and 3rd fields.
pub fn parse_itunsmpb(s: &str) -> Option<(u32, u32)> {
    let mut f = s.split_whitespace();
    f.next()?;
    let delay = u32::from_str_radix(f.next()?, 16).ok()?;
    let padding = u32::from_str_radix(f.next()?, 16).ok()?;
    Some((delay, padding))
}

/// The LAME tag in the Xing/Info frame at the start of an MP3: `(encoder delay, padding)` in samples.
/// `head` is the start of the file (an ID3v2 tag is skipped).
pub fn lame_gapless(head: &[u8]) -> Option<(u32, u32)> {
    let mut at = 0usize;
    if head.len() > 10 && &head[..3] == b"ID3" {
        let size = ((head[6] as usize & 0x7f) << 21)
            | ((head[7] as usize & 0x7f) << 14)
            | ((head[8] as usize & 0x7f) << 7)
            | (head[9] as usize & 0x7f);
        at = 10 + size + if head[5] & 0x10 != 0 { 10 } else { 0 };
    }
    // find the first frame header near `at`
    let limit = (at + 4096).min(head.len().saturating_sub(4));
    let mut i = at;
    while i < limit {
        if head[i] == 0xFF && head[i + 1] & 0xE0 == 0xE0 {
            let version = (head[i + 1] >> 3) & 3; // 3 = MPEG1, 2 = MPEG2, 0 = MPEG2.5
            let layer = (head[i + 1] >> 1) & 3;
            if version != 1 && layer == 1 {
                let mono = (head[i + 3] >> 6) & 3 == 3;
                let side = match (version == 3, mono) {
                    (true, false) => 32,
                    (true, true) => 17,
                    (false, false) => 17,
                    (false, true) => 9,
                };
                let crc = if head[i + 1] & 1 == 0 { 2 } else { 0 };
                let xing = i + 4 + crc + side;
                if head
                    .get(xing..xing + 4)
                    .is_some_and(|t| t == b"Xing" || t == b"Info")
                {
                    let lame = xing + 120;
                    let ext = head.get(lame..lame + 24)?;
                    if &ext[..4] != b"LAME"
                        && &ext[..4] != b"Lavf"
                        && &ext[..4] != b"Lavc"
                        && &ext[..4] != b"GOGO"
                    {
                        return None;
                    }
                    let delay = ((ext[21] as u32) << 4) | ((ext[22] as u32) >> 4);
                    let padding = (((ext[22] & 0x0F) as u32) << 8) | ext[23] as u32;
                    return Some((delay, padding));
                }
                return None;
            }
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_years() {
        assert_eq!(number("-6.48 dB"), Some(-6.48));
        assert_eq!(number("+3.2dB"), Some(3.2));
        assert_eq!(number("0.98"), Some(0.98));
        assert_eq!(number("loud"), None);
        assert_eq!(year_of("2019-05-03"), Some(2019));
        assert_eq!(year_of("19"), None);
    }

    #[test]
    fn itunsmpb() {
        assert_eq!(
            parse_itunsmpb(" 00000000 00000840 000001CA 0000000000A9E8E6 00000000"),
            Some((0x840, 0x1CA))
        );
        assert_eq!(parse_itunsmpb("junk"), None);
    }

    #[test]
    fn lame_tag_in_a_synthetic_frame() {
        // MPEG1 layer 3, stereo, no CRC: header FF FB 90 00, 32 bytes side info, then "Info"
        let mut f = vec![0xFF, 0xFB, 0x90, 0x00];
        f.extend(vec![0u8; 32]);
        f.extend(b"Info");
        f.extend(vec![0u8; 116]); // flags, frames, bytes, toc, quality = 4 + 4 + 4 + 100 + 4
        f.extend(b"LAME3.99r");
        f.extend(vec![0u8; 12]); // up to byte 21
        f.extend([0x24, 0x00, 0x8C]); // delay 576 (0x240), padding 140 (0x08C)... packed 12+12 bits
        assert_eq!(lame_gapless(&f), Some((0x240, 0x08C)));
        assert_eq!(lame_gapless(&[0u8; 100]), None);
    }
}
