//! Direct play, direct stream (remux) or transcode, per file and client profile.

use serde::{Deserialize, Serialize};

use crate::media::{is_hdr, MediaInfo};
use crate::profile::{norm_codec, ClientProfile};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Method {
    /// The file as it is, over `/stream`.
    Direct,
    /// Copy the video, repackage (and maybe re-encode the audio) as HLS fMP4.
    Remux,
    /// Re-encode the video (and audio) as HLS fMP4.
    Transcode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoCodecOut {
    H264,
    Hevc,
}

#[derive(Debug, Clone, PartialEq)]
pub enum VideoPlan {
    Copy,
    Encode {
        codec: VideoCodecOut,
        max_height: Option<i32>,
        bitrate_kbps: i64,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum AudioPlan {
    None,
    Copy,
    Aac { channels: u8, bitrate_kbps: u32 },
    Ac3 { channels: u8, bitrate_kbps: u32 },
}

/// What the client asked for besides its capabilities.
#[derive(Debug, Clone, Copy, Default)]
pub struct Selection {
    pub audio_index: Option<i32>,
    pub subtitle_index: Option<i32>,
    /// Set when the video can't be copied for a reason the profile doesn't show (no keyframe
    /// index to cut HLS segments at): a remux becomes a transcode, with this as the reason.
    pub no_video_copy: Option<&'static str>,
    /// The session must be HLS even when the file could be played as it is (an AI dub is offered
    /// as an extra audio rendition, which only HLS can carry).
    pub force_hls: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub method: Method,
    pub reasons: Vec<String>,
    pub video: VideoPlan,
    pub audio: AudioPlan,
    /// Stream index of the audio track to output.
    pub audio_index: Option<i32>,
    /// Image subtitle stream burned into the picture.
    pub burn_subtitle: Option<i32>,
    /// HDR is mapped to SDR.
    pub tonemap: bool,
    /// The source is a picture no hardware decoder reads (see `VideoStream::software_only_h264`).
    pub software_decode: bool,
}

impl Decision {
    fn direct(reasons: Vec<String>) -> Self {
        Self {
            method: Method::Direct,
            reasons,
            video: VideoPlan::Copy,
            audio: AudioPlan::Copy,
            audio_index: None,
            burn_subtitle: None,
            tonemap: false,
            software_decode: false,
        }
    }
}

/// Codecs HLS fMP4 can carry as they are.
fn fmp4_video(c: &str) -> bool {
    matches!(c, "h264" | "hevc" | "av1" | "vp9")
}
fn fmp4_audio(c: &str) -> bool {
    matches!(c, "aac" | "ac3" | "eac3" | "mp3" | "opus" | "flac")
}

fn default_bitrate_kbps(height: i32) -> i64 {
    match height {
        ..=480 => 1_800,
        481..=720 => 4_000,
        721..=1080 => 8_000,
        1081..=1440 => 14_000,
        _ => 20_000,
    }
}

/// One plain sentence for the person watching: why this is not the file as it is. None for direct play and for a
/// repackage that changes neither the picture nor the sound. `reasons` is the longer, technical list.
pub fn conversion_note(
    media: &MediaInfo,
    profile: Option<&ClientProfile>,
    d: &Decision,
) -> Option<String> {
    let loud = |c: &str| match norm_codec(c).as_str() {
        "h264" => "H.264".to_string(),
        "mpeg2video" => "MPEG-2".into(),
        "mpeg4" => "MPEG-4".into(),
        "vc1" => "VC-1".into(),
        "eac3" => "Dolby Digital Plus".into(),
        "ac3" => "Dolby Digital".into(),
        "truehd" => "Dolby TrueHD".into(),
        "opus" => "Opus".into(),
        "vorbis" => "Vorbis".into(),
        c => c.to_ascii_uppercase(),
    };
    match d.method {
        Method::Direct => None,
        Method::Remux => {
            let a = media
                .audio
                .iter()
                .find(|a| Some(a.index) == d.audio_index)?;
            matches!(d.audio, AudioPlan::Aac { .. } | AudioPlan::Ac3 { .. }).then(|| {
                if profile.is_some_and(|p| p.supports_audio(&a.codec) && p.wants_stereo()) {
                    return "Mixing the surround sound down to stereo so voices are louder. The picture is untouched.".to_string();
                }
                format!(
                    "Converting the sound: this device can't play {} in a video. The picture is untouched.",
                    loud(&a.codec)
                )
            })
        }
        Method::Transcode => {
            let v = media.video.as_ref()?;
            let why = if d.burn_subtitle.is_some() {
                "to put the picture subtitles on it".to_string()
            } else if profile.is_some_and(|p| !p.supports_video(&v.codec)) {
                format!("because this device can't play {} video", loud(&v.codec))
            } else if profile.is_some_and(|p| p.hardware_h264_only) && v.software_only_h264() {
                format!(
                    "because this device can't play {} H.264 video",
                    v.format_name()
                )
            } else if d.tonemap {
                "because this screen can't show HDR".into()
            } else if matches!(
                d.video,
                VideoPlan::Encode {
                    max_height: Some(_),
                    ..
                }
            ) {
                "because the picture is larger than this screen".into()
            } else if profile.is_some_and(|p| {
                p.max_bitrate_kbps
                    .zip(media.total_bitrate_kbps())
                    .is_some_and(|(max, b)| b > max)
            }) {
                "to fit the speed of this connection".into()
            } else {
                "because this file can't be sent as it is".into()
            };
            Some(format!("Converting this video {why}."))
        }
    }
}

pub fn decide(media: &MediaInfo, profile: &ClientProfile, sel: &Selection) -> Decision {
    let mut reasons: Vec<String> = vec![];
    let mut hard: Vec<String> = vec![]; // reasons the video must be re-encoded
    let mut remux: Vec<String> = vec![]; // reasons a repackage is enough

    let container = &media.container;
    if !profile.supports_container(container) {
        remux.push(format!(
            "container {container} is not supported by the client"
        ));
    }

    // Audio track
    let chosen = sel
        .audio_index
        .and_then(|i| media.audio.iter().find(|a| a.index == i))
        .or_else(|| media.default_audio());
    let default_audio = media.default_audio();
    if let (Some(c), Some(d)) = (chosen, default_audio) {
        if c.index != d.index {
            remux.push(format!("audio track {} selected", c.index));
        }
    }
    // Surround for a client that plays stereo: mixed down here, where dialogue keeps its level
    // (a player's own downmix makes it about 8 dB quieter).
    let downmix = profile.wants_stereo() && chosen.is_some_and(|a| a.channels.unwrap_or(2) > 2);
    if let Some(a) = chosen {
        if !profile.supports_audio(&a.codec) {
            remux.push(format!(
                "audio codec {} is not supported by the client",
                norm_codec(&a.codec)
            ));
        } else if downmix {
            remux.push(format!(
                "the client plays stereo, so the {}-channel audio is mixed down here",
                a.channels.unwrap_or(2)
            ));
        }
    }

    // Video
    let mut tonemap = false;
    let mut vcodec = String::new();
    let mut src_height = None;
    if let Some(v) = &media.video {
        vcodec = norm_codec(&v.codec);
        src_height = v.height;
        if !profile.supports_video(&v.codec) {
            hard.push(format!(
                "video codec {vcodec} is not supported by the client"
            ));
        } else if profile.hardware_h264_only && v.software_only_h264() {
            hard.push(format!(
                "{} H.264 needs a software decoder, which the client does not have",
                v.format_name()
            ));
        }
        if let (Some(h), Some(max)) = (v.height, profile.max_height) {
            if h > max {
                hard.push(format!("{h}p is taller than the client's {max}p limit"));
            }
        }
        if v.hdr.as_deref().is_some_and(is_hdr) && !profile.hdr {
            hard.push("HDR needs tone-mapping to SDR for this client".into());
            tonemap = true;
        }
        if let Some(max) = profile.max_bitrate_kbps {
            if let Some(b) = media.total_bitrate_kbps() {
                if b > max {
                    hard.push(format!(
                        "bitrate {b} kbps is above the client's {max} kbps limit"
                    ));
                }
            }
        }
    }

    // Subtitles the client can't show itself are burned in (image formats only)
    let mut burn = None;
    if let Some(i) = sel.subtitle_index {
        if let Some(s) = media.subs.iter().find(|s| s.index == i) {
            if s.is_image() && !profile.renders_subtitle(&s.codec) {
                hard.push(format!(
                    "{} subtitles must be burned in",
                    norm_codec(&s.codec).to_ascii_uppercase()
                ));
                burn = Some(i);
            }
        }
    }

    if sel.force_hls && profile.hls {
        remux.push("an AI dub is offered, which needs HLS".into());
    }

    // Remuxing needs a video codec fMP4 can hold
    if hard.is_empty() && media.video.is_some() && !fmp4_video(&vcodec) && !remux.is_empty() {
        hard.push(format!("video codec {vcodec} cannot be repackaged for HLS"));
    }

    if hard.is_empty() && remux.is_empty() {
        let mut d = Decision::direct(vec![]);
        d.audio_index = chosen.map(|a| a.index);
        return d;
    }

    if !profile.hls {
        reasons.extend(hard);
        reasons.extend(remux);
        reasons.push("the client does not play HLS, so the file is sent as it is".into());
        let mut d = Decision::direct(reasons);
        d.audio_index = chosen.map(|a| a.index);
        return d;
    }

    let audio_plan = match chosen {
        None => AudioPlan::None,
        Some(a) => {
            let ch = a.channels.unwrap_or(2).clamp(1, 8);
            let codec = norm_codec(&a.codec);
            if downmix {
                AudioPlan::Aac {
                    channels: 2,
                    bitrate_kbps: 192,
                }
            } else if profile.supports_audio(&a.codec) && fmp4_audio(&codec) {
                AudioPlan::Copy
            } else if ch > 2 && profile.lists_audio("ac3") {
                AudioPlan::Ac3 {
                    channels: ch.min(6) as u8,
                    bitrate_kbps: if ch >= 6 { 640 } else { 384 },
                }
            } else {
                AudioPlan::Aac {
                    channels: 2,
                    bitrate_kbps: 192,
                }
            }
        }
    };
    if matches!(audio_plan, AudioPlan::Aac { .. } | AudioPlan::Ac3 { .. })
        && !downmix
        && chosen.is_some_and(|a| profile.supports_audio(&a.codec))
    {
        remux.push(format!(
            "audio codec {} cannot be carried in HLS fMP4",
            chosen.map(|a| norm_codec(&a.codec)).unwrap_or_default()
        ));
    }

    if hard.is_empty() {
        if let Some(why) = sel.no_video_copy {
            hard.push(why.to_string());
        }
    }

    if hard.is_empty() {
        reasons.extend(remux);
        return Decision {
            method: Method::Remux,
            reasons,
            video: VideoPlan::Copy,
            audio: audio_plan,
            audio_index: chosen.map(|a| a.index),
            burn_subtitle: None,
            tonemap: false,
            software_decode: false,
        };
    }

    // Transcode
    reasons.extend(hard);
    reasons.extend(remux);
    let src_codec_hevc = vcodec == "hevc";
    let codec = if src_codec_hevc && profile.lists_video("hevc") {
        VideoCodecOut::Hevc
    } else {
        VideoCodecOut::H264
    };
    let max_height = match (src_height, profile.max_height) {
        (Some(h), Some(m)) if h > m => Some(m),
        _ => None,
    };
    let out_h = max_height.or(src_height).unwrap_or(1080);
    let mut bitrate = profile
        .max_bitrate_kbps
        .map(|m| (m - 200).max(500))
        .unwrap_or_else(|| default_bitrate_kbps(out_h));
    if let Some(src) = media.video.as_ref().and_then(|v| v.bitrate_kbps) {
        // never ask for more than the source had
        bitrate = bitrate.min(src.max(800));
    }
    Decision {
        method: Method::Transcode,
        reasons,
        video: VideoPlan::Encode {
            codec,
            max_height,
            bitrate_kbps: bitrate,
        },
        audio: audio_plan,
        audio_index: chosen.map(|a| a.index),
        burn_subtitle: burn,
        tonemap,
        software_decode: media.video.as_ref().is_some_and(|v| v.software_only_h264()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::*;

    fn file(container: &str, v: &str, h: i32, a: &str, ch: i32) -> MediaInfo {
        MediaInfo {
            container: container.into(),
            duration_ms: Some(3_600_000),
            bitrate_kbps: Some(8000),
            video: Some(VideoStream {
                index: 0,
                codec: v.into(),
                width: Some(h * 16 / 9),
                height: Some(h),
                bitrate_kbps: Some(7500),
                hdr: None,
                pix_fmt: None,
            }),
            audio: vec![AudioStream {
                index: 1,
                codec: a.into(),
                language: Some("eng".into()),
                title: None,
                channels: Some(ch),
                bitrate_kbps: Some(448),
                default: true,
            }],
            subs: vec![],
        }
    }
    fn s(l: &[&str]) -> Vec<String> {
        l.iter().map(|x| x.to_string()).collect()
    }
    fn browser() -> ClientProfile {
        ClientProfile {
            containers: s(&["mp4", "webm"]),
            video_codecs: s(&["h264", "vp9"]),
            audio_codecs: s(&["aac", "opus", "mp3"]),
            max_height: Some(1080),
            hdr: false,
            subtitles: s(&["vtt"]),
            hls: true,
            ..Default::default()
        }
    }
    fn safari() -> ClientProfile {
        ClientProfile {
            containers: s(&["mp4"]),
            video_codecs: s(&["h264", "hevc"]),
            audio_codecs: s(&["aac", "ac3", "eac3"]),
            hdr: true,
            hls: true,
            ..Default::default()
        }
    }
    fn tv() -> ClientProfile {
        ClientProfile {
            containers: s(&["mkv", "mp4"]),
            video_codecs: s(&["h264", "hevc"]),
            audio_codecs: s(&["aac", "ac3", "eac3", "dts"]),
            hdr: true,
            subtitles: s(&["vtt", "srt", "ass", "pgs"]),
            hls: true,
            ..Default::default()
        }
    }

    #[test]
    fn table() {
        struct Case {
            name: &'static str,
            media: MediaInfo,
            profile: ClientProfile,
            want: Method,
            reason: &'static str,
        }
        let mut hdr4k = file("mkv", "hevc", 2160, "truehd", 8);
        hdr4k.video.as_mut().unwrap().hdr = Some("hdr10".into());
        hdr4k.bitrate_kbps = Some(60_000);
        hdr4k.video.as_mut().unwrap().bitrate_kbps = Some(58_000);
        let cases = vec![
            Case {
                name: "mp4 h264 aac in a browser",
                media: file("mp4", "h264", 1080, "aac", 2),
                profile: browser(),
                want: Method::Direct,
                reason: "",
            },
            Case {
                name: "mkv h264 aac needs a new container",
                media: file("mkv", "h264", 1080, "aac", 2),
                profile: browser(),
                want: Method::Remux,
                reason: "container mkv",
            },
            Case {
                name: "mkv h264 ac3 in a browser: copy video, AAC audio",
                media: file("mkv", "h264", 1080, "ac3", 6),
                profile: browser(),
                want: Method::Remux,
                reason: "audio codec ac3",
            },
            Case {
                name: "mkv hevc in a browser: re-encode",
                media: file("mkv", "hevc", 1080, "aac", 2),
                profile: browser(),
                want: Method::Transcode,
                reason: "video codec hevc",
            },
            Case {
                name: "mp4 hevc ac3 in safari: direct",
                media: file("mp4", "hevc", 2160, "ac3", 6),
                profile: safari(),
                want: Method::Direct,
                reason: "",
            },
            Case {
                name: "mkv hevc ac3 in safari: remux only",
                media: file("mkv", "hevc", 1080, "ac3", 6),
                profile: safari(),
                want: Method::Remux,
                reason: "container mkv",
            },
            Case {
                name: "mkv hevc dts on a TV: dts is fine",
                media: file("mkv", "hevc", 1080, "dts", 6),
                profile: tv(),
                want: Method::Direct,
                reason: "",
            },
            Case {
                name: "mkv hevc truehd on a TV: audio only",
                media: file("mkv", "hevc", 1080, "truehd", 8),
                profile: tv(),
                want: Method::Remux,
                reason: "audio codec truehd",
            },
            Case {
                name: "4K HDR in an SDR browser",
                media: hdr4k.clone(),
                profile: browser(),
                want: Method::Transcode,
                reason: "HDR",
            },
            Case {
                name: "4K tall for a 1080p client",
                media: file("mp4", "h264", 2160, "aac", 2),
                profile: browser(),
                want: Method::Transcode,
                reason: "2160p is taller",
            },
            Case {
                name: "bitrate cap",
                media: file("mp4", "h264", 1080, "aac", 2),
                profile: ClientProfile {
                    max_bitrate_kbps: Some(4000),
                    ..browser()
                },
                want: Method::Transcode,
                reason: "bitrate 8000 kbps",
            },
            Case {
                name: "empty profile restricts nothing",
                media: file("mkv", "hevc", 2160, "truehd", 8),
                profile: ClientProfile {
                    hls: true,
                    ..Default::default()
                },
                want: Method::Direct,
                reason: "",
            },
            Case {
                name: "no HLS: direct anyway",
                media: file("mkv", "hevc", 1080, "aac", 2),
                profile: ClientProfile {
                    hls: false,
                    ..browser()
                },
                want: Method::Direct,
                reason: "does not play HLS",
            },
            Case {
                name: "mpeg2 in avi can't be remuxed",
                media: file("avi", "mpeg2video", 480, "ac3", 2),
                profile: browser(),
                want: Method::Transcode,
                reason: "video codec mpeg2video",
            },
            Case {
                name: "matroska codec ids",
                media: file("mkv", "V_MPEGH/ISO/HEVC", 1080, "A_EAC3", 6),
                profile: safari(),
                want: Method::Remux,
                reason: "container mkv",
            },
        ];
        for c in cases {
            let d = decide(&c.media, &c.profile, &Selection::default());
            assert_eq!(d.method, c.want, "{}: {:?}", c.name, d.reasons);
            assert!(
                c.reason.is_empty() || d.reasons.iter().any(|r| r.contains(c.reason)),
                "{}: wanted a reason containing {:?}, got {:?}",
                c.name,
                c.reason,
                d.reasons
            );
        }
    }

    #[test]
    fn audio_plans() {
        let d = decide(
            &file("mkv", "h264", 1080, "ac3", 6),
            &browser(),
            &Selection::default(),
        );
        assert_eq!(
            d.audio,
            AudioPlan::Aac {
                channels: 2,
                bitrate_kbps: 192
            }
        );
        assert_eq!(d.video, VideoPlan::Copy);
        // a client that lists AC3 keeps surround, re-encoded when the source codec isn't allowed
        let p = ClientProfile {
            audio_codecs: s(&["aac", "ac3"]),
            containers: s(&["mp4"]),
            ..safari()
        };
        let d = decide(
            &file("mkv", "h264", 1080, "dts", 6),
            &p,
            &Selection::default(),
        );
        assert_eq!(
            d.audio,
            AudioPlan::Ac3 {
                channels: 6,
                bitrate_kbps: 640
            }
        );
        let d = decide(
            &file("mkv", "h264", 1080, "ac3", 6),
            &safari(),
            &Selection::default(),
        );
        assert_eq!(d.audio, AudioPlan::Copy);
    }

    #[test]
    fn a_client_that_wants_stereo_gets_surround_mixed_down_here() {
        let stereo = |p: ClientProfile| ClientProfile {
            max_audio_channels: Some(2),
            ..p
        };
        let aac2 = AudioPlan::Aac {
            channels: 2,
            bitrate_kbps: 192,
        };
        // AC-3 5.1 a TV app would play as it is (then downmix itself, quieter): now mixed here,
        // the picture still copied. Same for E-AC-3 and AAC 5.1.
        for codec in ["ac3", "eac3", "aac", "dts"] {
            let d = decide(
                &file("mkv", "h264", 1080, codec, 6),
                &stereo(tv()),
                &Selection::default(),
            );
            assert_eq!(d.method, Method::Remux, "{codec}");
            assert_eq!(d.video, VideoPlan::Copy, "{codec}");
            assert_eq!(d.audio, aac2, "{codec}");
        }
        // a file the client could play as it is (mp4, 5.1 AAC): direct before, a remux now
        let mp4 = file("mp4", "h264", 1080, "aac", 6);
        assert_eq!(
            decide(&mp4, &safari(), &Selection::default()).method,
            Method::Direct
        );
        let d = decide(&mp4, &stereo(safari()), &Selection::default());
        assert_eq!((d.method, d.audio.clone()), (Method::Remux, aac2.clone()));
        assert!(d.reasons.iter().any(|r| r.contains("mixed down here")));
        // the note people see says what is happening
        let note = conversion_note(&mp4, Some(&stereo(safari())), &d).unwrap();
        assert!(note.contains("stereo"), "{note}");
        // stereo sources, and clients that did not ask, are left alone
        let st = file("mp4", "h264", 1080, "aac", 2);
        assert_eq!(
            decide(&st, &stereo(safari()), &Selection::default()).method,
            Method::Direct
        );
        assert_eq!(
            decide(&mp4, &safari(), &Selection::default()).audio,
            AudioPlan::Copy
        );
        // 8 channels is not "stereo" either: only 1 or 2 asks for it
        let eight = ClientProfile {
            max_audio_channels: Some(8),
            ..safari()
        };
        assert_eq!(
            decide(&mp4, &eight, &Selection::default()).method,
            Method::Direct
        );
        // the field parses from the apps' JSON
        let p: ClientProfile = serde_json::from_str(r#"{"maxAudioChannels":2}"#).unwrap();
        assert!(p.wants_stereo());
    }

    #[test]
    fn transcode_targets() {
        let mut m = file("mkv", "hevc", 2160, "aac", 2);
        m.video.as_mut().unwrap().bitrate_kbps = Some(40_000);
        m.bitrate_kbps = Some(40_500);
        let d = decide(&m, &browser(), &Selection::default());
        assert_eq!(
            d.video,
            VideoPlan::Encode {
                codec: VideoCodecOut::H264,
                max_height: Some(1080),
                bitrate_kbps: 8000
            }
        );
        // HEVC out when the client lists it and the source is HEVC
        let p = ClientProfile {
            max_height: Some(1080),
            ..safari()
        };
        let d = decide(&m, &p, &Selection::default());
        assert!(
            matches!(
                d.video,
                VideoPlan::Encode {
                    codec: VideoCodecOut::Hevc,
                    ..
                }
            ),
            "{d:?}"
        );
        // a bitrate cap wins over the resolution default
        let p = ClientProfile {
            max_bitrate_kbps: Some(3000),
            ..browser()
        };
        let d = decide(&m, &p, &Selection::default());
        assert_eq!(
            d.video,
            VideoPlan::Encode {
                codec: VideoCodecOut::H264,
                max_height: Some(1080),
                bitrate_kbps: 2800
            }
        );
    }

    #[test]
    fn hdr_tonemap_only_for_sdr_clients() {
        let mut m = file("mp4", "hevc", 2160, "aac", 2);
        m.video.as_mut().unwrap().hdr = Some("dolby-vision".into());
        let d = decide(
            &m,
            &ClientProfile {
                hdr: true,
                ..safari()
            },
            &Selection::default(),
        );
        assert_eq!(d.method, Method::Direct);
        let d = decide(
            &m,
            &ClientProfile {
                hdr: false,
                ..safari()
            },
            &Selection::default(),
        );
        assert_eq!(d.method, Method::Transcode);
        assert!(d.tonemap);
    }

    #[test]
    fn remux_without_keyframes_becomes_a_transcode() {
        let m = file("mkv", "h264", 1080, "aac", 2);
        let d = decide(
            &m,
            &browser(),
            &Selection {
                no_video_copy: Some("no keyframe index"),
                ..Default::default()
            },
        );
        assert_eq!(d.method, Method::Transcode);
        assert!(d.reasons.iter().any(|r| r == "no keyframe index"));
        // direct play is untouched
        let d = decide(
            &file("mp4", "h264", 1080, "aac", 2),
            &browser(),
            &Selection {
                no_video_copy: Some("x"),
                ..Default::default()
            },
        );
        assert_eq!(d.method, Method::Direct);
    }

    #[test]
    fn a_dub_forces_hls_for_a_file_that_would_play_as_it_is() {
        let m = file("mp4", "h264", 1080, "aac", 2);
        let d = decide(&m, &browser(), &Selection::default());
        assert_eq!(d.method, Method::Direct);
        let sel = Selection {
            force_hls: true,
            ..Default::default()
        };
        let d = decide(&m, &browser(), &sel);
        assert_eq!(d.method, Method::Remux);
        assert!(d.reasons[0].contains("dub"));
        // a client that does not play HLS still gets the file as it is
        let d = decide(
            &m,
            &ClientProfile {
                hls: false,
                ..browser()
            },
            &sel,
        );
        assert_eq!(d.method, Method::Direct);
    }

    #[test]
    fn audio_track_selection_forces_hls() {
        let mut m = file("mp4", "h264", 1080, "aac", 2);
        m.audio.push(AudioStream {
            index: 2,
            codec: "aac".into(),
            language: Some("jpn".into()),
            channels: Some(2),
            ..Default::default()
        });
        let d = decide(
            &m,
            &browser(),
            &Selection {
                audio_index: Some(1),
                ..Default::default()
            },
        );
        assert_eq!(d.method, Method::Direct);
        let d = decide(
            &m,
            &browser(),
            &Selection {
                audio_index: Some(2),
                ..Default::default()
            },
        );
        assert_eq!(d.method, Method::Remux);
        assert_eq!(d.audio_index, Some(2));
        assert_eq!(d.audio, AudioPlan::Copy);
        assert!(d.reasons[0].contains("audio track 2"));
    }

    #[test]
    fn image_subtitles_burn_in_unless_rendered() {
        let mut m = file("mkv", "h264", 1080, "aac", 2);
        m.subs.push(SubStream {
            index: 3,
            codec: "hdmv_pgs_subtitle".into(),
            ..Default::default()
        });
        m.subs.push(SubStream {
            index: 4,
            codec: "subrip".into(),
            ..Default::default()
        });
        let sel = |i| Selection {
            subtitle_index: Some(i),
            ..Default::default()
        };
        let d = decide(&m, &browser(), &sel(3));
        assert_eq!(d.method, Method::Transcode);
        assert_eq!(d.burn_subtitle, Some(3));
        assert!(d
            .reasons
            .iter()
            .any(|r| r.contains("PGS subtitles must be burned in")));
        // a client that renders PGS only needs the container fixed
        let d = decide(&m, &tv_mp4(), &sel(3));
        assert_eq!(d.burn_subtitle, None);
        assert_ne!(d.method, Method::Transcode);
        // text subtitles never force a transcode
        let d = decide(&m, &browser(), &sel(4));
        assert_eq!(d.method, Method::Remux);
        assert_eq!(d.burn_subtitle, None);
    }

    fn tv_mp4() -> ClientProfile {
        ClientProfile {
            containers: s(&["mp4"]),
            ..tv()
        }
    }

    fn frasier(pix_fmt: Option<&str>, audio: &str) -> MediaInfo {
        MediaInfo {
            container: "mkv".into(),
            video: Some(VideoStream {
                codec: "h264".into(),
                width: Some(1440),
                height: Some(1080),
                pix_fmt: pix_fmt.map(str::to_owned),
                ..Default::default()
            }),
            audio: vec![crate::media::AudioStream {
                index: 1,
                codec: audio.into(),
                channels: Some(2),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    /// The Xbox's profile as the app sends it.
    fn console() -> ClientProfile {
        serde_json::from_str(
            r#"{"containers":["mp4","mkv","ts"],"videoCodecs":["h264","mpeg2","hevc"],"audioCodecs":["aac","mp3","pcm","ac3"],
                "maxHeight":2160,"hdr":true,"subtitles":["srt","ass","vtt"],"hls":true,"hardwareH264Only":true}"#,
        )
        .unwrap()
    }

    #[test]
    fn h264_no_hardware_decoder_reads_is_converted_for_a_client_that_says_so() {
        for (fmt, name) in [
            ("yuv420p10le", "10-bit"),
            ("yuv444p", "4:4:4"),
            ("yuv422p10le", "10-bit 4:2:2"),
        ] {
            let m = frasier(Some(fmt), "aac");
            let d = decide(&m, &console(), &Selection::default());
            assert_eq!(d.method, Method::Transcode, "{fmt}");
            assert!(
                d.software_decode,
                "the server's own decoder chip can't either"
            );
            assert!(d.reasons[0].starts_with(name), "{:?}", d.reasons);
            assert_eq!(
                conversion_note(&m, Some(&console()), &d).unwrap(),
                format!("Converting this video because this device can't play {name} H.264 video.")
            );
            // a client that says nothing keeps getting the file
            let old = ClientProfile {
                hardware_h264_only: false,
                ..console()
            };
            assert_eq!(
                decide(&m, &old, &Selection::default()).method,
                Method::Direct
            );
        }
    }

    #[test]
    fn ordinary_and_unknown_h264_still_goes_as_it_is() {
        for fmt in [Some("yuv420p"), Some("yuvj420p"), None] {
            let m = frasier(fmt, "aac");
            let d = decide(&m, &console(), &Selection::default());
            assert_eq!(d.method, Method::Direct, "{fmt:?}");
            assert_eq!(conversion_note(&m, Some(&console()), &d), None);
        }
    }

    #[test]
    fn flac_the_console_does_not_list_is_converted_and_the_picture_is_kept() {
        let m = frasier(Some("yuv420p"), "flac");
        let d = decide(&m, &console(), &Selection::default());
        assert_eq!((d.method, &d.video), (Method::Remux, &VideoPlan::Copy));
        assert_eq!(
            conversion_note(&m, Some(&console()), &d).unwrap(),
            "Converting the sound: this device can't play FLAC in a video. The picture is untouched."
        );
    }
}
