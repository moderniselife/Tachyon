//! Offline downloads: the quality ladder, what a device gets at each rung, and the ffmpeg
//! command line that turns a source into one MP4 (H.264 or HEVC, stereo AAC, text subtitles
//! as `mov_text`, chapters kept).

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::decision::{decide, Method, Selection, VideoCodecOut};
use crate::ffmpeg::{effective_hw, video_chain, FfmpegConfig, Hwaccel};
use crate::media::{is_hdr, is_image_subtitle, MediaInfo};
use crate::profile::{norm_codec, ClientProfile};

/// A rung of the ladder a client picks from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    /// The source file as it is (only when the device can play it directly).
    Original,
    High,
    Medium,
    Low,
}

/// What one rung allows: tallest picture and the bitrates of the video and audio tracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rung {
    pub max_height: i32,
    pub video_kbps: i64,
    pub audio_kbps: i64,
}

impl Quality {
    pub const ALL: [Quality; 4] = [
        Quality::Original,
        Quality::High,
        Quality::Medium,
        Quality::Low,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "original" => Some(Self::Original),
            "high" => Some(Self::High),
            "medium" => Some(Self::Medium),
            "low" => Some(Self::Low),
            _ => None,
        }
    }

    /// The caps of a transcoded rung (None for `Original`).
    pub fn rung(self) -> Option<Rung> {
        match self {
            Self::Original => None,
            Self::High => Some(Rung {
                max_height: 1080,
                video_kbps: 8000,
                audio_kbps: 128,
            }),
            Self::Medium => Some(Rung {
                max_height: 720,
                video_kbps: 4000,
                audio_kbps: 128,
            }),
            Self::Low => Some(Rung {
                max_height: 480,
                video_kbps: 1500,
                audio_kbps: 96,
            }),
        }
    }
}

impl std::str::FromStr for Quality {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        Self::parse(s)
            .ok_or_else(|| format!("unknown quality {s:?}; use original, high, medium or low"))
    }
}

/// What a download of one file will be.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadPlan {
    /// The quality that will be made (`Original` is upgraded to `High` when the device can't play the file).
    pub quality: Quality,
    pub requested: Quality,
    pub upgraded: bool,
    pub hevc: bool,
    pub max_height: i32,
    pub video_kbps: i64,
    pub audio_kbps: i64,
    /// Stream index of the audio track (the default one).
    pub audio_index: Option<i32>,
    pub tonemap: bool,
    /// The source is a picture no hardware decoder reads (10-bit H.264).
    #[serde(default)]
    pub software_decode: bool,
    /// Channels in the source audio track and the gain applied while it is converted to stereo
    /// (see `audio_level`); older stored plans have neither (0, no gain: the old behaviour).
    #[serde(default)]
    pub audio_channels: u8,
    #[serde(default)]
    pub audio_gain_db: f32,
    pub reasons: Vec<String>,
}

impl DownloadPlan {
    pub fn is_original(&self) -> bool {
        self.quality == Quality::Original
    }

    pub fn codec(&self) -> VideoCodecOut {
        if self.hevc {
            VideoCodecOut::Hevc
        } else {
            VideoCodecOut::H264
        }
    }
}

/// Whether the device can play the file as it is.
pub fn can_direct_play(media: &MediaInfo, profile: &ClientProfile) -> bool {
    // a device that can't play HLS still needs a *playable* file here, so judge the file alone
    let p = ClientProfile {
        hls: true,
        ..profile.clone()
    };
    decide(media, &p, &Selection::default()).method == Method::Direct
}

/// Decides what a request for `requested` produces for this file and device.
pub fn plan(media: &MediaInfo, profile: &ClientProfile, requested: Quality) -> DownloadPlan {
    let mut reasons = vec![];
    let mut quality = requested;
    let mut upgraded = false;
    if requested == Quality::Original && !can_direct_play(media, profile) {
        quality = Quality::High;
        upgraded = true;
        reasons.push(
            "this device cannot play the original file, so it is converted (high quality)".into(),
        );
    }
    let audio_index = media.default_audio().map(|a| a.index);
    let Some(rung) = quality.rung() else {
        return DownloadPlan {
            quality,
            requested,
            upgraded,
            hevc: false,
            max_height: 0,
            video_kbps: 0,
            audio_kbps: 0,
            audio_index,
            tonemap: false,
            software_decode: false,
            audio_channels: 0,
            audio_gain_db: 0.0,
            reasons,
        };
    };
    let src_h = media
        .video
        .as_ref()
        .and_then(|v| v.height)
        .filter(|h| *h > 0);
    let mut max_height = rung.max_height;
    if let Some(h) = src_h {
        max_height = max_height.min(h);
    }
    if let Some(m) = profile.max_height {
        max_height = max_height.min(m.max(144));
    }
    let mut video_kbps = rung.video_kbps;
    if let Some(m) = profile.max_bitrate_kbps {
        video_kbps = video_kbps.min((m - rung.audio_kbps).max(300));
    }
    // a picture scaled down needs proportionally fewer bits than the cap assumes
    if let Some(h) = src_h {
        if max_height < rung.max_height && h < rung.max_height {
            video_kbps = video_kbps
                .min(rung.video_kbps * (max_height as i64).pow(2) / (rung.max_height as i64).pow(2))
                .max(400);
        }
    }
    if let Some(src) = media
        .video
        .as_ref()
        .and_then(|v| v.bitrate_kbps)
        .filter(|b| *b > 0)
    {
        // never ask for more than the source had
        video_kbps = video_kbps.min(src.max(400));
    }
    let hevc = profile.lists_video("hevc");
    if hevc {
        // HEVC holds the same picture in about 70% of the bits
        video_kbps = (video_kbps * 7 / 10).max(300);
    }
    let tonemap = media
        .video
        .as_ref()
        .and_then(|v| v.hdr.as_deref())
        .is_some_and(is_hdr)
        && !profile.hdr;
    if tonemap {
        reasons.push("HDR is tone-mapped to SDR".into());
    }
    let (audio_channels, audio_gain_db) = crate::audio_level::for_track(
        media,
        audio_index,
        &crate::decision::AudioPlan::Aac {
            channels: 2,
            bitrate_kbps: rung.audio_kbps as u32,
        },
        None,
    );
    DownloadPlan {
        quality,
        requested,
        upgraded,
        hevc,
        max_height,
        video_kbps,
        audio_kbps: rung.audio_kbps,
        audio_index,
        tonemap,
        software_decode: media.video.as_ref().is_some_and(|v| v.software_only_h264()),
        audio_channels,
        audio_gain_db,
        reasons,
    }
}

/// Estimated size of the finished file, in bytes. `source_bytes` is the original's size.
pub fn estimate_bytes(plan: &DownloadPlan, duration_ms: Option<i64>, source_bytes: i64) -> i64 {
    if plan.is_original() {
        return source_bytes;
    }
    let secs = duration_ms.unwrap_or(0).max(0) as f64 / 1000.0;
    // 3% container and subtitle overhead
    ((plan.video_kbps + plan.audio_kbps) as f64 * 1000.0 / 8.0 * secs * 1.03) as i64
}

/// A text subtitle track to carry in the MP4.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextTrack {
    /// Stream index in the source.
    pub index: i32,
    pub language: Option<String>,
}

/// The embedded text subtitle tracks worth carrying (image formats can't be converted).
pub fn text_tracks(media: &MediaInfo) -> Vec<TextTrack> {
    media
        .subs
        .iter()
        .filter(|s| {
            !is_image_subtitle(&s.codec)
                && !matches!(norm_codec(&s.codec).as_str(), "eia_608" | "cc_dec")
        })
        .take(12)
        .map(|s| TextTrack {
            index: s.index,
            language: s.language.clone(),
        })
        .collect()
}

/// ffmpeg arguments for a transcoded download: `input` is a URL or a path. Progress goes to
/// stdout as `key=value` lines (`out_time_us=`).
pub fn build_args(
    cfg: &FfmpegConfig,
    plan: &DownloadPlan,
    input: &str,
    out: &Path,
    tracks: &[TextTrack],
) -> Vec<String> {
    let mut a: Vec<String> = vec![];
    let mut push = |items: &[&str]| a.extend(items.iter().map(|s| s.to_string()));
    push(&[
        "-hide_banner",
        "-loglevel",
        "warning",
        "-nostdin",
        "-y",
        "-progress",
        "pipe:1",
        "-nostats",
    ]);
    let codec = plan.codec();
    let hw = effective_hw(cfg, codec);
    let d = crate::decision::Decision {
        method: Method::Transcode,
        reasons: vec![],
        video: crate::decision::VideoPlan::Encode {
            codec,
            max_height: Some(plan.max_height),
            bitrate_kbps: plan.video_kbps,
        },
        audio: crate::decision::AudioPlan::Aac {
            channels: 2,
            bitrate_kbps: plan.audio_kbps as u32,
        },
        audio_index: plan.audio_index,
        burn_subtitle: None,
        tonemap: plan.tonemap,
        software_decode: plan.software_decode,
    };
    let (hw, chain) = video_chain(cfg, hw, &d, Some(plan.max_height));
    let hw_decode = hw != Hwaccel::None && crate::ffmpeg::hw_decodes(cfg, &d);
    match hw {
        Hwaccel::Vaapi => {
            let dev = cfg.device.as_deref().unwrap_or("/dev/dri/renderD128");
            push(&[
                "-init_hw_device",
                &format!("vaapi=hw:{dev}"),
                "-filter_hw_device",
                "hw",
            ]);
            if hw_decode {
                push(&[
                    "-hwaccel",
                    "vaapi",
                    "-hwaccel_device",
                    "hw",
                    "-hwaccel_output_format",
                    "vaapi",
                ]);
            }
        }
        Hwaccel::Qsv => {
            let dev = cfg.device.as_deref().unwrap_or("/dev/dri/renderD128");
            push(&[
                "-init_hw_device",
                &format!("vaapi=va:{dev}"),
                "-init_hw_device",
                "qsv=hw@va",
                "-filter_hw_device",
                "hw",
            ]);
            if hw_decode {
                push(&[
                    "-hwaccel",
                    "qsv",
                    "-hwaccel_device",
                    "hw",
                    "-hwaccel_output_format",
                    "qsv",
                ]);
            }
        }
        Hwaccel::Nvenc => {
            if hw_decode {
                push(&["-hwaccel", "cuda", "-hwaccel_output_format", "cuda"]);
                if let Some(dev) = &cfg.device {
                    push(&["-hwaccel_device", dev]);
                }
            }
        }
        Hwaccel::None => {}
    }
    push(&["-i", input, "-map", "0:v:0"]);
    if let Some(ai) = plan.audio_index {
        push(&["-map", &format!("0:{ai}")]);
    }
    for t in tracks {
        push(&["-map", &format!("0:{}", t.index)]);
    }
    push(&["-map_metadata:g", "-1", "-map_chapters", "0", "-dn"]);
    push(&["-vf", &chain]);
    let b = plan.video_kbps;
    let (maxrate, bufsize) = (format!("{b}k"), format!("{}k", b * 2));
    match (hw, codec) {
        (Hwaccel::None, VideoCodecOut::H264) => push(&[
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-profile:v",
            "high",
            "-crf",
            "23",
            "-maxrate",
            &maxrate,
            "-bufsize",
            &bufsize,
            "-pix_fmt",
            "yuv420p",
        ]),
        (Hwaccel::None, VideoCodecOut::Hevc) => push(&[
            "-c:v", "libx265", "-preset", "veryfast", "-crf", "25", "-maxrate", &maxrate,
            "-bufsize", &bufsize, "-pix_fmt", "yuv420p",
        ]),
        (Hwaccel::Vaapi, c) => push(&[
            "-c:v",
            if c == VideoCodecOut::H264 {
                "h264_vaapi"
            } else {
                "hevc_vaapi"
            },
            "-b:v",
            &maxrate,
            "-maxrate",
            &maxrate,
        ]),
        (Hwaccel::Qsv, c) => push(&[
            "-c:v",
            if c == VideoCodecOut::H264 {
                "h264_qsv"
            } else {
                "hevc_qsv"
            },
            "-preset",
            "veryfast",
            "-b:v",
            &maxrate,
            "-maxrate",
            &maxrate,
        ]),
        (Hwaccel::Nvenc, c) => push(&[
            "-c:v",
            if c == VideoCodecOut::H264 {
                "h264_nvenc"
            } else {
                "hevc_nvenc"
            },
            "-preset",
            "p4",
            "-rc",
            "vbr",
            "-b:v",
            &maxrate,
            "-maxrate",
            &maxrate,
            "-bufsize",
            &bufsize,
        ]),
    }
    if codec == VideoCodecOut::Hevc {
        push(&["-tag:v", "hvc1"]);
    }
    if plan.audio_index.is_some() {
        let stereo = crate::decision::AudioPlan::Aac {
            channels: 2,
            bitrate_kbps: plan.audio_kbps as u32,
        };
        if let Some(f) =
            crate::audio_level::filter(&stereo, plan.audio_channels, plan.audio_gain_db)
        {
            push(&["-af", &f]);
        }
        push(&[
            "-c:a",
            "aac",
            "-ac",
            "2",
            "-b:a",
            &format!("{}k", plan.audio_kbps),
        ]);
    }
    if !tracks.is_empty() {
        push(&["-c:s", "mov_text"]);
        for (k, t) in tracks.iter().enumerate() {
            let lang = t
                .language
                .as_deref()
                .filter(|l| !l.is_empty())
                .unwrap_or("und");
            push(&[&format!("-metadata:s:s:{k}"), &format!("language={lang}")]);
        }
    }
    push(&[
        "-max_muxing_queue_size",
        "2048",
        "-movflags",
        "+faststart",
        "-f",
        "mp4",
    ]);
    a.push(out.to_string_lossy().into_owned());
    a
}

/// Seconds of output written, from one `-progress` line (`out_time_us=1234`).
pub fn progress_seconds(line: &str) -> Option<f64> {
    let v = line
        .trim()
        .strip_prefix("out_time_us=")
        .or_else(|| line.trim().strip_prefix("out_time_ms="))?;
    let n: f64 = v.trim().parse().ok()?;
    (n >= 0.0).then_some(n / 1_000_000.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ffmpeg::FfmpegCaps;
    use crate::media::{AudioStream, SubStream, VideoStream};

    fn media(h: i32, vcodec: &str, hdr: Option<&str>) -> MediaInfo {
        MediaInfo {
            container: "mkv".into(),
            duration_ms: Some(3_600_000),
            bitrate_kbps: Some(12_000),
            video: Some(VideoStream {
                index: 0,
                codec: vcodec.into(),
                width: Some(h * 16 / 9),
                height: Some(h),
                bitrate_kbps: Some(11_000),
                hdr: hdr.map(str::to_owned),
                pix_fmt: None,
            }),
            audio: vec![AudioStream {
                index: 1,
                codec: "dts".into(),
                language: Some("eng".into()),
                title: None,
                channels: Some(6),
                bitrate_kbps: Some(1500),
                default: true,
            }],
            subs: vec![
                SubStream {
                    index: 2,
                    codec: "subrip".into(),
                    language: Some("eng".into()),
                    title: None,
                    default: false,
                    forced: false,
                },
                SubStream {
                    index: 3,
                    codec: "hdmv_pgs_subtitle".into(),
                    language: Some("eng".into()),
                    title: None,
                    default: false,
                    forced: false,
                },
            ],
        }
    }
    fn browser() -> ClientProfile {
        ClientProfile {
            containers: vec!["mp4".into()],
            video_codecs: vec!["h264".into()],
            audio_codecs: vec!["aac".into()],
            ..Default::default()
        }
    }
    fn phone() -> ClientProfile {
        ClientProfile {
            containers: vec!["mp4".into(), "mkv".into()],
            video_codecs: vec!["h264".into(), "hevc".into()],
            audio_codecs: vec!["aac".into(), "ac3".into(), "dts".into()],
            hdr: true,
            ..Default::default()
        }
    }

    #[test]
    fn ladder() {
        assert_eq!(
            Quality::High.rung(),
            Some(Rung {
                max_height: 1080,
                video_kbps: 8000,
                audio_kbps: 128
            })
        );
        assert_eq!(Quality::Medium.rung().unwrap().max_height, 720);
        assert_eq!(Quality::Low.rung().unwrap().video_kbps, 1500);
        assert_eq!(Quality::Original.rung(), None);
        for q in Quality::ALL {
            assert_eq!(Quality::parse(q.as_str()), Some(q));
        }
        assert_eq!(Quality::parse("ultra"), None);
    }

    #[test]
    fn original_is_kept_when_playable_and_upgraded_otherwise() {
        let m = media(1080, "h264", None);
        let p = plan(&m, &phone(), Quality::Original);
        assert!(p.is_original() && !p.upgraded);
        let p = plan(&m, &browser(), Quality::Original);
        assert_eq!(p.quality, Quality::High);
        assert!(p.upgraded);
        assert_eq!(p.requested, Quality::Original);
        assert!(!p.reasons.is_empty());
    }

    #[test]
    fn rungs_cap_height_and_bitrate() {
        let m = media(2160, "h264", None);
        let hi = plan(&m, &browser(), Quality::High);
        assert_eq!((hi.max_height, hi.video_kbps, hi.hevc), (1080, 8000, false));
        let mid = plan(&m, &browser(), Quality::Medium);
        assert_eq!((mid.max_height, mid.video_kbps), (720, 4000));
        let low = plan(&m, &browser(), Quality::Low);
        assert_eq!(
            (low.max_height, low.video_kbps, low.audio_kbps),
            (480, 1500, 96)
        );
        // never upscale or exceed the source
        let small = media(480, "h264", None);
        let p = plan(&small, &browser(), Quality::High);
        assert_eq!(p.max_height, 480);
        assert!(p.video_kbps < 8000);
        // the device's own limits count too
        let limited = ClientProfile {
            max_height: Some(540),
            max_bitrate_kbps: Some(2000),
            ..browser()
        };
        let p = plan(&m, &limited, Quality::High);
        assert_eq!(p.max_height, 540);
        assert!(p.video_kbps <= 1872);
    }

    #[test]
    fn hevc_for_devices_that_list_it_and_hdr_tonemapped_for_the_rest() {
        let m = media(1080, "hevc", Some("hdr10"));
        let p = plan(&m, &phone(), Quality::Medium);
        assert!(p.hevc && !p.tonemap);
        assert_eq!(p.video_kbps, 2800);
        let p = plan(&m, &browser(), Quality::Medium);
        assert!(!p.hevc && p.tonemap);
    }

    #[test]
    fn estimates() {
        let m = media(1080, "h264", None);
        let p = plan(&m, &browser(), Quality::Low);
        let est = estimate_bytes(&p, Some(3_600_000), 5_000_000_000);
        // (1500 + 96) kbps for an hour is about 718 MB, plus overhead
        assert!((700_000_000..780_000_000).contains(&est), "{est}");
        let o = plan(&m, &phone(), Quality::Original);
        assert_eq!(
            estimate_bytes(&o, Some(3_600_000), 5_000_000_000),
            5_000_000_000
        );
    }

    #[test]
    fn text_subtitles_only() {
        let t = text_tracks(&media(1080, "h264", None));
        assert_eq!(
            t,
            vec![TextTrack {
                index: 2,
                language: Some("eng".into())
            }]
        );
    }

    #[test]
    fn args_make_one_mp4_with_subs_and_chapters() {
        let cfg = FfmpegConfig {
            path: "ffmpeg".into(),
            hwaccel: Hwaccel::None,
            device: None,
            caps: FfmpegCaps::all(),
        };
        let m = media(1080, "h264", None);
        let p = plan(&m, &browser(), Quality::Medium);
        let a = build_args(
            &cfg,
            &p,
            "http://x/stream/a.mkv",
            Path::new("/tmp/o.mp4"),
            &text_tracks(&m),
        );
        let s = a.join(" ");
        assert!(s.contains("-map 0:v:0 -map 0:1 -map 0:2"), "{s}");
        assert!(s.contains("-map_chapters 0"));
        assert!(s.contains("-c:v libx264") && s.contains("-maxrate 4000k"));
        assert!(s.contains("-c:a aac -ac 2 -b:a 128k"));
        assert!(s.contains("-c:s mov_text") && s.contains("-metadata:s:s:0 language=eng"));
        assert!(s.contains("scale=-2:720"));
        assert!(s.contains("+faststart"));
        assert_eq!(a.last().unwrap(), "/tmp/o.mp4");
        // hardware encoders are used when configured
        let hw = FfmpegConfig {
            hwaccel: Hwaccel::Nvenc,
            ..cfg.clone()
        };
        let p = plan(&m, &phone(), Quality::High);
        let s = build_args(&hw, &p, "x", Path::new("/tmp/o.mp4"), &[]).join(" ");
        assert!(s.contains("hevc_nvenc") && s.contains("hvc1"), "{s}");
    }

    #[test]
    fn progress_lines() {
        assert_eq!(progress_seconds("out_time_us=2500000"), Some(2.5));
        assert_eq!(progress_seconds("progress=continue"), None);
        assert_eq!(progress_seconds("out_time_us=N/A"), None);
    }
}
