//! What a client says it can play (the optional body of `POST /titles/{id}/play`).

use serde::{Deserialize, Serialize};

fn yes() -> bool {
    true
}

/// A client's capabilities. An empty list means "not declared": that dimension is not
/// restricted. Names are matched case-insensitively with common aliases (`h265` = `hevc`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClientProfile {
    /// `mp4`, `mkv`, `webm`, `ts`, `avi`, ...
    pub containers: Vec<String>,
    /// `h264`, `hevc`, `av1`, `vp9`, ...
    pub video_codecs: Vec<String>,
    /// `aac`, `ac3`, `eac3`, `opus`, `dts`, `truehd`, ...
    pub audio_codecs: Vec<String>,
    /// Tallest picture the client wants (a transcode scales down to this).
    pub max_height: Option<i32>,
    /// Bitrate cap in kbit/s (network or decoder limit).
    pub max_bitrate_kbps: Option<i64>,
    /// Can show HDR (otherwise HDR is tone-mapped to SDR when transcoding).
    pub hdr: bool,
    /// Decodes H.264 in hardware only, so 10-bit, 4:2:2 and 4:4:4 H.264 must be converted. False (the default)
    /// keeps the old behaviour: any H.264 goes to a client that lists `h264`.
    #[serde(rename = "hardwareH264Only")]
    pub hardware_h264_only: bool,
    /// Text/image subtitle formats the client renders: `vtt`, `srt`, `ass`, `pgs`. Empty = WebVTT only.
    pub subtitles: Vec<String>,
    /// Plays HLS (fMP4). Defaults to true.
    #[serde(default = "yes")]
    pub hls: bool,
    /// The most audio channels the client wants. `2` asks for stereo: the server mixes surround
    /// down itself (see `audio_level`: dialogue stays at full level) instead of leaving it to the
    /// player, whose own downmix makes dialogue about 8 dB quieter. Absent: surround stays as it is.
    pub max_audio_channels: Option<i32>,
}

impl ClientProfile {
    /// The client plays stereo only (a TV's speakers, headphones, a phone), so surround is mixed down here.
    pub fn wants_stereo(&self) -> bool {
        self.max_audio_channels.is_some_and(|c| c <= 2)
    }
}

/// The body of `POST /titles/{id}/play`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlayRequest {
    pub profile: Option<ClientProfile>,
    /// Stream index (as in `tracks[].index`) of the audio track to play.
    pub audio_index: Option<i32>,
    /// Subtitle track index (`subtitles[].index`) the client will show; image subtitles
    /// it cannot render are burned in.
    pub subtitle_index: Option<i32>,
    /// Start position, overriding the saved one.
    pub start_ms: Option<i64>,
    /// Play this version (`versions[].fileId` of the title) instead of the best one.
    #[serde(deserialize_with = "id_or_number")]
    pub file_id: Option<i64>,
    /// Picture quality: `auto` (the original, and the server may advise a step down when it
    /// can't be kept up), `original`, `high`, `medium` or `low`. Absent: the original.
    pub quality: Option<String>,
    /// Set by a player that is following the server's advice to step down: the advice's cause
    /// (`connection`, `server`), so the session says it was lowered automatically.
    pub quality_reason: Option<String>,
    /// Set by the server, not by clients: play over HLS even when the file could be sent as it
    /// is (an AI dub is offered as an extra audio rendition).
    #[serde(skip_deserializing)]
    pub force_hls: bool,
}

/// An id sent as a JSON string or number.
fn id_or_number<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum V {
        N(i64),
        S(String),
    }
    match Option::<V>::deserialize(d)? {
        None => Ok(None),
        Some(V::N(n)) => Ok(Some(n)),
        Some(V::S(s)) => s
            .trim()
            .parse()
            .map(Some)
            .map_err(|_| serde::de::Error::custom("fileId must be a number")),
    }
}

pub fn norm_container(c: &str) -> String {
    match c.trim().to_ascii_lowercase().as_str() {
        "matroska" | "mkv" | "matroska,webm" | "x-matroska" => "mkv".into(),
        "mp4" | "m4v" | "mov" | "m4a" | "quicktime" | "mov,mp4,m4a,3gp,3g2,mj2" | "isom" => {
            "mp4".into()
        }
        "mpegts" | "ts" | "m2ts" | "mts" => "ts".into(),
        o => o.to_string(),
    }
}

/// Canonical codec names; accepts ffprobe names, Matroska codec IDs and common aliases.
pub fn norm_codec(c: &str) -> String {
    let l = c.trim().to_ascii_lowercase();
    match l.as_str() {
        "avc" | "avc1" | "h.264" | "x264" | "v_mpeg4/iso/avc" => "h264".into(),
        "h265" | "h.265" | "x265" | "hevc" | "hev1" | "hvc1" | "v_mpegh/iso/hevc" => "hevc".into(),
        "v_av1" | "av01" => "av1".into(),
        "v_vp9" => "vp9".into(),
        "v_vp8" => "vp8".into(),
        "v_mpeg2" | "mpeg2" | "mpeg2video" => "mpeg2video".into(),
        "v_ms/vfw/fourcc" | "mpeg4" | "v_mpeg4/iso/asp" => "mpeg4".into(),
        "vc1" | "wmv3" => "vc1".into(),
        "a_aac" | "aac_latm" | "mp4a" | "mp4a.40.2" => "aac".into(),
        "a_ac3" | "ac-3" => "ac3".into(),
        "a_eac3" | "e-ac-3" | "ec-3" | "ddp" => "eac3".into(),
        "a_dts" | "dca" | "dts-hd" | "dts-hd ma" | "dtshd" => "dts".into(),
        "a_truehd" | "mlp" => "truehd".into(),
        "a_opus" => "opus".into(),
        "a_vorbis" => "vorbis".into(),
        "a_flac" => "flac".into(),
        "a_mpeg/l3" | "mp3float" => "mp3".into(),
        s if s.starts_with("a_pcm") || s.starts_with("pcm_") => "pcm".into(),
        "s_text/utf8" | "srt" | "subrip" | "text" => "subrip".into(),
        "s_text/ass" | "s_text/ssa" | "ssa" => "ass".into(),
        "s_text/webvtt" | "vtt" => "webvtt".into(),
        "s_hdmv/pgs" | "pgs" | "pgssub" | "hdmv_pgs_subtitle" => "pgs".into(),
        "s_vobsub" | "vobsub" | "dvd_subtitle" => "vobsub".into(),
        "dvb_subtitle" | "dvbsub" => "dvbsub".into(),
        _ => l,
    }
}

impl ClientProfile {
    fn has(list: &[String], norm: impl Fn(&str) -> String, value: &str) -> bool {
        list.is_empty() || list.iter().any(|x| norm(x) == value)
    }

    pub fn supports_container(&self, c: &str) -> bool {
        Self::has(&self.containers, norm_container, &norm_container(c))
    }
    pub fn supports_video(&self, c: &str) -> bool {
        Self::has(&self.video_codecs, norm_codec, &norm_codec(c))
    }
    pub fn supports_audio(&self, c: &str) -> bool {
        Self::has(&self.audio_codecs, norm_codec, &norm_codec(c))
    }
    /// True only when the codec is listed explicitly (an empty list does not count).
    pub fn lists_video(&self, c: &str) -> bool {
        self.video_codecs
            .iter()
            .any(|x| norm_codec(x) == norm_codec(c))
    }
    pub fn lists_audio(&self, c: &str) -> bool {
        self.audio_codecs
            .iter()
            .any(|x| norm_codec(x) == norm_codec(c))
    }
    /// Whether the client renders this subtitle codec itself (image formats must be listed;
    /// text formats are always delivered as WebVTT).
    pub fn renders_subtitle(&self, codec: &str) -> bool {
        let c = norm_codec(codec);
        let listed = |names: &[&str]| {
            self.subtitles
                .iter()
                .any(|s| names.contains(&s.to_ascii_lowercase().as_str()))
        };
        match c.as_str() {
            "pgs" => listed(&["pgs", "hdmv_pgs_subtitle"]),
            "vobsub" => listed(&["vobsub", "dvd_subtitle"]),
            "dvbsub" => listed(&["dvbsub", "dvb_subtitle"]),
            _ => true,
        }
    }
}
