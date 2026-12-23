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
    /// ffprobe's pixel format ("yuv420p", "yuv420p10le", ...). None = not known.
    pub pix_fmt: Option<String>,
}

impl VideoStream {
    /// H.264 in a form only software decodes: 10-bit, 4:2:2 or 4:4:4. Hardware decoders (consoles, TVs, phones)
    /// do 8-bit 4:2:0 only, yet list plain "H.264" as supported. An unknown format counts as the ordinary one.
    pub fn software_only_h264(&self) -> bool {
        norm_codec(&self.codec) == "h264"
            && self
                .pix_fmt
                .as_deref()
                .is_some_and(|p| !matches!(p, "yuv420p" | "yuvj420p" | "nv12"))
    }

    /// What is special about the picture, for people: "10-bit", "4:4:4", "10-bit 4:2:2".
    pub fn format_name(&self) -> String {
        let p = self.pix_fmt.as_deref().unwrap_or("");
        let mut out = vec![];
        if let Some(bits) = ["16", "14", "12", "10", "9"]
            .into_iter()
            .find(|b| p.ends_with(&format!("p{b}le")) || p.ends_with(&format!("p{b}be")))
        {
            out.push(format!("{bits}-bit"));
        }
        if p.contains("444") {
            out.push("4:4:4".into());
        } else if p.contains("422") {
            out.push("4:2:2".into());
        }
        out.join(" ")
    }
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
    /// The audio track to play when the viewer picked none and the file's default isn't in a
    /// wanted language (`wanted`: every name they go by, lower case: "en", "eng", "english"): the
    /// first track tagged with one. None keeps the default: it is wanted already, or no track is.
    pub fn preferred_audio(&self, wanted: &[String]) -> Option<i32> {
        preferred_audio(&self.audio, wanted)
    }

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

/// See `MediaInfo::preferred_audio`. Works on (index, language, default) so callers with their own
/// stream rows can use it too.
pub fn preferred_audio(audio: &[AudioStream], wanted: &[String]) -> Option<i32> {
    preferred_track(
        audio
            .iter()
            .map(|a| (a.index, a.language.as_deref(), a.default)),
        wanted,
    )
}

pub fn preferred_track<'a>(
    tracks: impl Iterator<Item = (i32, Option<&'a str>, bool)> + Clone,
    wanted: &[String],
) -> Option<i32> {
    let is_wanted = |l: Option<&str>| l.is_some_and(|l| wanted.contains(&l.trim().to_lowercase()));
    let default = tracks
        .clone()
        .find(|t| t.2)
        .or_else(|| tracks.clone().next())?;
    if is_wanted(default.1) {
        return None;
    }
    tracks.clone().find(|t| is_wanted(t.1)).map(|t| t.0)
}

#[cfg(test)]
mod preferred_audio_tests {
    use super::*;

    fn a(index: i32, lang: Option<&str>, default: bool) -> AudioStream {
        AudioStream {
            index,
            codec: "aac".into(),
            language: lang.map(str::to_string),
            default,
            ..Default::default()
        }
    }

    #[test]
    fn the_servers_language_wins_over_a_foreign_or_untagged_default() {
        let en = vec!["en".to_string(), "eng".into(), "english".into()];
        assert_eq!(
            preferred_audio(&[a(1, Some("ger"), true), a(2, Some("eng"), false)], &en),
            Some(2)
        );
        assert_eq!(
            preferred_audio(&[a(1, Some("ger"), false), a(2, Some("ENG"), false)], &en),
            Some(2),
            "no default: the first is it"
        );
        assert_eq!(
            preferred_audio(&[a(1, Some("eng"), true), a(2, Some("ger"), false)], &en),
            None
        );
        assert_eq!(
            preferred_audio(&[a(1, None, true), a(2, Some("eng"), false)], &en),
            Some(2),
            "an untagged default gives way too"
        );
        assert_eq!(
            preferred_audio(&[a(1, Some("ger"), true), a(2, Some("fre"), false)], &en),
            None,
            "nothing wanted: the default"
        );
        assert_eq!(preferred_audio(&[a(1, Some("ger"), true)], &en), None);
        assert_eq!(preferred_audio(&[], &en), None);
    }
}
