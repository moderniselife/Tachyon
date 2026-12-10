//! File facts the decision needs, independent of where they were stored.

use crate::profile::norm_codec;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct VideoStream {
    pub index: i32,
    pub codec: String,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub bitrate_kbps: Option<i64>,
    /// "hdr10", "hlg", "dolby-vision", ... None = SDR.
    pub hdr: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AudioStream {
    pub index: i32,
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub channels: Option<i32>,
    pub bitrate_kbps: Option<i64>,
    pub default: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct SubStream {
    pub index: i32,
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub default: bool,
    pub forced: bool,
}

impl SubStream {
    /// Bitmap subtitles (PGS, VobSub, DVB) can't be converted to text.
    pub fn is_image(&self) -> bool {
        is_image_subtitle(&self.codec)
    }
}

pub fn is_image_subtitle(codec: &str) -> bool {
    matches!(
        norm_codec(codec).as_str(),
        "pgs" | "vobsub" | "dvbsub" | "xsub"
    )
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaInfo {
    /// Normalised: `mkv`, `mp4`, `ts`, ...
    pub container: String,
    pub duration_ms: Option<i64>,
    /// Whole-file bitrate when known.
    pub bitrate_kbps: Option<i64>,
    pub video: Option<VideoStream>,
    pub audio: Vec<AudioStream>,
    pub subs: Vec<SubStream>,
}

impl MediaInfo {
    /// The audio track a player picks without being told: the flagged default, else the first.
    pub fn default_audio(&self) -> Option<&AudioStream> {
        self.audio
            .iter()
            .find(|a| a.default)
            .or_else(|| self.audio.first())
    }

    pub fn total_bitrate_kbps(&self) -> Option<i64> {
        self.bitrate_kbps.or_else(|| {
            let v = self.video.as_ref()?.bitrate_kbps?;
            Some(
                v + self
                    .default_audio()
                    .and_then(|a| a.bitrate_kbps)
                    .unwrap_or(0),
            )
        })
    }
}

pub fn is_hdr(tag: &str) -> bool {
    let t = tag.to_ascii_lowercase();
    !t.is_empty() && t != "sdr" && t != "none"
}
