//! Live TV: ffmpeg arguments that turn a live MPEG-TS stream into a sliding-window HLS fMP4
//! playlist (`index.m3u8`, `init.mp4`, `seg_*.m4s`), copying the video when the client can play it
//! and re-encoding it (with the configured hardware path, if any) when it cannot.

use std::path::Path;

use crate::decision::VideoCodecOut;
use crate::ffmpeg::{effective_hw, FfmpegConfig, Hwaccel};
use crate::profile::{norm_codec, ClientProfile};

/// What happens to the picture.
#[derive(Debug, Clone, PartialEq)]
pub enum LiveVideo {
    /// Copy the H.264/HEVC stream as it is.
    Copy { hevc: bool },
    /// Re-encode to H.264, scaled down to `max_height` if given. `deinterlace` is false only when
    /// the source is known to be progressive.
    Encode {
        max_height: Option<i32>,
        bitrate_kbps: i64,
        deinterlace: bool,
    },
}

/// What happens to the sound.
#[derive(Debug, Clone, PartialEq)]
pub enum LiveAudio {
    /// Copy the first audio stream (AAC, or AC-3/E-AC-3 when the client lists it).
    Copy { codec: String },
    /// AAC stereo.
    Aac,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiveDecision {
    pub video: LiveVideo,
    pub audio: LiveAudio,
    /// Why the video or audio is re-encoded; empty when both are copied.
    pub reasons: Vec<String>,
}

impl LiveDecision {
    /// `remux` when the picture is copied, `transcode` when it is re-encoded.
    pub fn method(&self) -> &'static str {
        match self.video {
            LiveVideo::Copy { .. } => "remux",
            LiveVideo::Encode { .. } => "transcode",
        }
    }
}

/// What is known about the stream before (or after) it is looked at. `None` = unknown.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LiveSource {
    pub video_codec: Option<String>,
    pub height: Option<i32>,
    /// From ffprobe's `field_order` (`tt`, `bb`, `tb`, `bt` are interlaced, `progressive` is not).
    pub interlaced: Option<bool>,
    pub audio_codec: Option<String>,
}

/// ffprobe's `field_order` as interlaced / not; unknown or missing is `None`.
pub fn interlaced_from_field_order(field_order: Option<&str>) -> Option<bool> {
    match field_order.map(str::trim) {
        Some("tt" | "bb" | "tb" | "bt") => Some(true),
        Some("progressive") => Some(false),
        _ => None,
    }
}

/// Copy or encode the picture and the sound, from what the client says it plays and what the
/// stream carries. An unknown video codec is assumed H.264 (Australian and most IPTV streams);
/// an unknown audio codec is encoded to AAC, which is cheap and plays everywhere.
pub fn decide_live(profile: Option<&ClientProfile>, src: &LiveSource) -> LiveDecision {
    let codec = norm_codec(src.video_codec.as_deref().unwrap_or("h264"));
    let source_height = src.height;
    let mut reasons = vec![];
    if !matches!(codec.as_str(), "h264" | "hevc") {
        reasons.push(format!("{codec} video cannot be carried in HLS fMP4"));
    }
    if src.interlaced == Some(true) {
        reasons.push("the picture is interlaced and is deinterlaced for the client".into());
    }
    if let Some(p) = profile {
        if !p.hls {
            reasons.push("client does not play HLS".into());
        }
        if !p.supports_video(&codec) {
            reasons.push(format!("client does not play {codec}"));
        }
        if let (Some(max), Some(h)) = (p.max_height, source_height) {
            if h > max {
                reasons.push(format!("picture is taller than the client's {max}p limit"));
            }
        }
    }
    let video = if reasons.is_empty() {
        LiveVideo::Copy {
            hevc: codec == "hevc",
        }
    } else {
        let max_height = profile.and_then(|p| p.max_height).filter(|h| *h > 0);
        let bitrate_kbps = match max_height.or(source_height).unwrap_or(1080) {
            ..=480 => 1_800,
            481..=720 => 3_500,
            _ => 6_000,
        };
        let bitrate_kbps = profile
            .and_then(|p| p.max_bitrate_kbps)
            .map_or(bitrate_kbps, |m| m.min(bitrate_kbps));
        LiveVideo::Encode {
            max_height,
            bitrate_kbps,
            deinterlace: src.interlaced != Some(false),
        }
    };
    let latm = src
        .audio_codec
        .as_deref()
        .is_some_and(|c| c.to_ascii_lowercase().contains("latm"));
    let audio = match src.audio_codec.as_deref().map(norm_codec).as_deref() {
        None | Some("") => LiveAudio::Aac,
        // LATM-wrapped AAC (DVB/ATSC broadcast) is not what an fMP4 track wants: re-encode it
        Some("aac") if latm => {
            reasons.push("aac_latm audio is converted to AAC stereo".into());
            LiveAudio::Aac
        }
        Some("aac") => LiveAudio::Copy {
            codec: "aac".into(),
        },
        Some(c @ ("ac3" | "eac3")) if profile.is_some_and(|p| p.lists_audio(c)) => {
            LiveAudio::Copy { codec: c.into() }
        }
        Some(c) => {
            reasons.push(format!("{c} audio is converted to AAC stereo"));
            LiveAudio::Aac
        }
    };
    LiveDecision {
        video,
        audio,
        reasons,
    }
}

pub struct LiveJob<'a> {
    pub input_url: &'a str,
    pub out_dir: &'a Path,
    pub video: &'a LiveVideo,
    pub audio: &'a LiveAudio,
    /// Target segment length in seconds.
    pub segment_secs: u32,
    /// Segments kept in the playlist (older ones are deleted from disk).
    pub list_size: u32,
}

/// Whether the NVENC path also deinterlaces on the GPU (needs a CUDA deinterlacer in this ffmpeg).
fn cuda_deinterlace(cfg: &FfmpegConfig, video: &LiveVideo) -> bool {
    matches!(
        video,
        LiveVideo::Encode {
            deinterlace: true,
            ..
        }
    ) && cfg.caps.has_filter("hwupload_cuda")
        && (cfg.caps.has_filter("bwdif_cuda") || cfg.caps.has_filter("yadif_cuda"))
}

pub fn live_hls_args(cfg: &FfmpegConfig, job: &LiveJob) -> Vec<String> {
    let mut a: Vec<String> = vec![];
    let mut push = |items: &[&str]| a.extend(items.iter().map(|s| s.to_string()));
    push(&["-hide_banner", "-loglevel", "warning", "-nostdin", "-y"]);

    let hw = match job.video {
        LiveVideo::Copy { .. } => Hwaccel::None,
        LiveVideo::Encode { .. } => effective_hw(cfg, VideoCodecOut::H264),
    };
    let dev = cfg.device.as_deref().unwrap_or("/dev/dri/renderD128");
    match hw {
        Hwaccel::Vaapi => push(&[
            "-init_hw_device",
            &format!("vaapi=hw:{dev}"),
            "-filter_hw_device",
            "hw",
        ]),
        Hwaccel::Qsv => push(&[
            "-init_hw_device",
            &format!("vaapi=va:{dev}"),
            "-init_hw_device",
            "qsv=hw@va",
            "-filter_hw_device",
            "hw",
        ]),
        Hwaccel::Nvenc if cuda_deinterlace(cfg, job.video) => {
            let dev = cfg
                .device
                .as_deref()
                .filter(|d| d.bytes().all(|b| b.is_ascii_digit()))
                .unwrap_or("0");
            push(&[
                "-init_hw_device",
                &format!("cuda=cu:{dev}"),
                "-filter_hw_device",
                "cu",
            ]);
        }
        _ => {}
    }

    push(&[
        "-fflags",
        "+genpts+discardcorrupt",
        "-analyzeduration",
        "2000000",
        "-probesize",
        "4000000",
    ]);
    push(&[
        "-i",
        job.input_url,
        "-map",
        "0:v:0?",
        "-map",
        "0:a:0?",
        "-sn",
        "-dn",
        "-map_metadata",
        "-1",
    ]);

    match job.video {
        LiveVideo::Copy { hevc } => {
            push(&["-c:v", "copy"]);
            if *hevc {
                push(&["-tag:v", "hvc1"]);
            }
        }
        LiveVideo::Encode {
            max_height,
            bitrate_kbps,
            deinterlace,
        } => {
            let chain = if hw == Hwaccel::Nvenc && cuda_deinterlace(cfg, job.video) {
                // upload once, deinterlace and scale on the GPU, hand the frames straight to NVENC
                let filter = if cfg.caps.has_filter("bwdif_cuda") {
                    "bwdif_cuda=mode=send_frame:parity=auto:deint=interlaced"
                } else {
                    "yadif_cuda=mode=0:parity=-1:deint=1"
                };
                let mut chain = vec![
                    "format=nv12".to_string(),
                    "hwupload_cuda".to_string(),
                    filter.to_string(),
                ];
                if let Some(h) = max_height {
                    chain.push(format!("scale_cuda=-2:'min({h},ih)'"));
                }
                chain
            } else {
                let mut chain = vec![];
                if *deinterlace {
                    chain.push("yadif=mode=0:parity=auto:deint=interlaced".to_string());
                }
                if let Some(h) = max_height {
                    chain.push(format!("scale=-2:'min({h},ih)'"));
                }
                chain.push(match hw {
                    Hwaccel::Vaapi | Hwaccel::Qsv => "format=nv12,hwupload".to_string(),
                    _ => "format=yuv420p".to_string(),
                });
                chain
            };
            push(&["-vf", &chain.join(",")]);
            let rate = format!("{bitrate_kbps}k");
            let buf = format!("{}k", bitrate_kbps * 2);
            match hw {
                Hwaccel::None => push(&[
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-tune",
                    "zerolatency",
                    "-profile:v",
                    "high",
                    "-level",
                    "4.1",
                    "-crf",
                    "23",
                    "-maxrate",
                    &rate,
                    "-bufsize",
                    &buf,
                ]),
                Hwaccel::Vaapi => push(&["-c:v", "h264_vaapi", "-b:v", &rate, "-maxrate", &rate]),
                Hwaccel::Qsv => push(&[
                    "-c:v", "h264_qsv", "-preset", "veryfast", "-b:v", &rate, "-maxrate", &rate,
                ]),
                Hwaccel::Nvenc => push(&[
                    "-c:v",
                    "h264_nvenc",
                    "-preset",
                    "p4",
                    "-rc",
                    "vbr",
                    "-b:v",
                    &rate,
                    "-maxrate",
                    &rate,
                    "-bufsize",
                    &buf,
                ]),
            }
            push(&[
                "-force_key_frames",
                &format!("expr:gte(t,n_forced*{})", job.segment_secs),
                "-sc_threshold",
                "0",
            ]);
        }
    }
    match job.audio {
        LiveAudio::Copy { .. } => push(&["-c:a", "copy"]),
        // AAC stereo: cheap, and every client plays it.
        LiveAudio::Aac => push(&[
            "-c:a",
            "aac",
            "-ac",
            "2",
            "-b:a",
            "160k",
            "-af",
            "aresample=async=1000",
        ]),
    }

    let dir = job.out_dir;
    let seg = dir.join("seg_%05d.m4s");
    let playlist = dir.join("index.m3u8");
    push(&[
        "-max_muxing_queue_size",
        "2048",
        "-f",
        "hls",
        "-hls_time",
        &job.segment_secs.to_string(),
        "-hls_list_size",
        &job.list_size.to_string(),
    ]);
    push(&[
        "-hls_flags",
        "delete_segments+independent_segments+omit_endlist+temp_file",
        "-hls_delete_threshold",
        "2",
    ]);
    push(&[
        "-hls_segment_type",
        "fmp4",
        "-hls_fmp4_init_filename",
        "init.mp4",
        "-hls_segment_filename",
        &seg.to_string_lossy(),
    ]);
    push(&[&playlist.to_string_lossy()]);
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ffmpeg::FfmpegCaps;

    fn profile(video: &[&str], max_height: Option<i32>) -> ClientProfile {
        ClientProfile {
            video_codecs: video.iter().map(|s| s.to_string()).collect(),
            max_height,
            hls: true,
            ..Default::default()
        }
    }

    fn src(
        v: Option<&str>,
        h: Option<i32>,
        interlaced: Option<bool>,
        a: Option<&str>,
    ) -> LiveSource {
        LiveSource {
            video_codec: v.map(str::to_string),
            height: h,
            interlaced,
            audio_codec: a.map(str::to_string),
        }
    }

    #[test]
    fn copies_h264_for_a_capable_client() {
        let d = decide_live(
            Some(&profile(&["h264"], None)),
            &src(Some("h264"), Some(1080), None, None),
        );
        assert_eq!(d.video, LiveVideo::Copy { hevc: false });
        assert_eq!(d.method(), "remux");
        assert!(d.reasons.is_empty());
        assert_eq!(
            decide_live(None, &LiveSource::default()).video,
            LiveVideo::Copy { hevc: false }
        );
    }

    #[test]
    fn transcodes_when_it_must() {
        let d = decide_live(
            Some(&profile(&["h264"], None)),
            &src(Some("mpeg2video"), None, None, None),
        );
        assert!(matches!(d.video, LiveVideo::Encode { .. }));
        assert!(d.reasons[0].contains("mpeg2video"));
        let d = decide_live(
            Some(&profile(&["h264"], None)),
            &src(Some("hevc"), Some(1080), None, None),
        );
        assert!(
            matches!(d.video, LiveVideo::Encode { .. }),
            "client lists only h264"
        );
        let d = decide_live(
            Some(&profile(&["h264"], Some(720))),
            &src(Some("h264"), Some(1080), Some(false), None),
        );
        assert_eq!(
            d.video,
            LiveVideo::Encode {
                max_height: Some(720),
                bitrate_kbps: 3_500,
                deinterlace: false
            }
        );
        let mut p = profile(&["h264"], None);
        p.hls = false;
        assert!(!decide_live(Some(&p), &src(Some("h264"), None, None, None))
            .reasons
            .is_empty());
    }

    #[test]
    fn mpeg2_interlaced_ac3_is_transcoded_deinterlaced_with_aac() {
        let p = profile(&["h264"], None);
        let d = decide_live(
            Some(&p),
            &src(Some("mpeg2video"), Some(1080), Some(true), Some("ac3")),
        );
        assert!(matches!(
            d.video,
            LiveVideo::Encode {
                deinterlace: true,
                bitrate_kbps: 6_000,
                ..
            }
        ));
        assert_eq!(d.audio, LiveAudio::Aac);
        assert!(
            d.reasons.iter().any(|r| r.contains("interlaced"))
                && d.reasons.iter().any(|r| r.contains("ac3"))
        );
    }

    #[test]
    fn h264_progressive_aac_is_a_pure_remux() {
        let d = decide_live(
            Some(&profile(&["h264"], None)),
            &src(Some("h264"), Some(720), Some(false), Some("aac")),
        );
        assert_eq!(d.video, LiveVideo::Copy { hevc: false });
        assert_eq!(
            d.audio,
            LiveAudio::Copy {
                codec: "aac".into()
            }
        );
        assert!(d.reasons.is_empty());
    }

    #[test]
    fn h264_interlaced_is_transcoded_with_deinterlace() {
        let d = decide_live(
            Some(&profile(&["h264"], None)),
            &src(
                Some("h264"),
                Some(1080),
                interlaced_from_field_order(Some("tt")),
                Some("aac"),
            ),
        );
        assert!(matches!(
            d.video,
            LiveVideo::Encode {
                deinterlace: true,
                ..
            }
        ));
        assert_eq!(
            d.audio,
            LiveAudio::Copy {
                codec: "aac".into()
            }
        );
    }

    #[test]
    fn hevc_with_ac4_changes_both() {
        let d = decide_live(
            Some(&profile(&["h264"], None)),
            &src(Some("hevc"), Some(2160), Some(false), Some("ac4")),
        );
        assert!(matches!(
            d.video,
            LiveVideo::Encode {
                deinterlace: false,
                ..
            }
        ));
        assert_eq!(d.audio, LiveAudio::Aac);
        assert!(
            d.reasons.iter().any(|r| r.contains("hevc"))
                && d.reasons.iter().any(|r| r.contains("ac4"))
        );
        // a client that plays HEVC gets it copied, the AC-4 audio is still converted
        let d = decide_live(
            Some(&profile(&["h264", "hevc"], None)),
            &src(Some("hevc"), Some(2160), Some(false), Some("ac4")),
        );
        assert_eq!(
            (d.video, d.audio),
            (LiveVideo::Copy { hevc: true }, LiveAudio::Aac)
        );
    }

    #[test]
    fn ac3_is_copied_only_when_the_client_lists_it() {
        let mut p = profile(&["h264"], None);
        let s = src(Some("h264"), None, Some(false), Some("ac3"));
        assert_eq!(decide_live(Some(&p), &s).audio, LiveAudio::Aac);
        assert_eq!(decide_live(None, &s).audio, LiveAudio::Aac);
        p.audio_codecs = vec!["aac".into(), "AC-3".into()];
        assert_eq!(
            decide_live(Some(&p), &s).audio,
            LiveAudio::Copy {
                codec: "ac3".into()
            }
        );
        for c in ["mp2", "aac_latm", "mp3"] {
            assert_eq!(
                decide_live(Some(&p), &src(Some("h264"), None, None, Some(c))).audio,
                LiveAudio::Aac,
                "{c}"
            );
        }
        assert_eq!(
            decide_live(None, &src(None, None, None, None)).audio,
            LiveAudio::Aac
        );
    }

    #[test]
    fn field_order_values() {
        assert_eq!(interlaced_from_field_order(Some("tt")), Some(true));
        assert_eq!(interlaced_from_field_order(Some("bt")), Some(true));
        assert_eq!(
            interlaced_from_field_order(Some("progressive")),
            Some(false)
        );
        assert_eq!(interlaced_from_field_order(Some("unknown")), None);
        assert_eq!(interlaced_from_field_order(None), None);
    }

    fn job<'a>(video: &'a LiveVideo, audio: &'a LiveAudio) -> LiveJob<'a> {
        LiveJob {
            input_url: "http://t/1",
            out_dir: Path::new("/tmp/live1"),
            video,
            audio,
            segment_secs: 2,
            list_size: 8,
        }
    }

    #[test]
    fn args_for_copy_and_encode() {
        let cfg = FfmpegConfig::software("ffmpeg");
        let joined = live_hls_args(
            &cfg,
            &job(
                &LiveVideo::Copy { hevc: false },
                &LiveAudio::Copy {
                    codec: "aac".into(),
                },
            ),
        )
        .join(" ");
        assert!(joined.contains("-c:v copy") && joined.contains("-c:a copy"));
        assert!(joined.contains("-f hls") && joined.contains("-hls_segment_type fmp4"));
        assert!(joined.contains("delete_segments") && joined.contains("omit_endlist"));
        assert!(joined.ends_with("/tmp/live1/index.m3u8"));
        assert!(!joined.contains("libx264") && !joined.contains("yadif"));
        let joined = live_hls_args(
            &cfg,
            &job(
                &LiveVideo::Encode {
                    max_height: Some(720),
                    bitrate_kbps: 3500,
                    deinterlace: true,
                },
                &LiveAudio::Aac,
            ),
        )
        .join(" ");
        assert!(
            joined.contains("libx264")
                && joined.contains("yadif")
                && joined.contains("min(720,ih)")
        );
        assert!(joined.contains("-b:a 160k") && !joined.contains("-c:a copy"));
        let joined = live_hls_args(
            &cfg,
            &job(
                &LiveVideo::Encode {
                    max_height: None,
                    bitrate_kbps: 3500,
                    deinterlace: false,
                },
                &LiveAudio::Aac,
            ),
        )
        .join(" ");
        assert!(!joined.contains("yadif"));
    }

    #[test]
    fn hardware_encoder_is_used_when_present() {
        let mut cfg = FfmpegConfig::software("ffmpeg");
        cfg.hwaccel = Hwaccel::Vaapi;
        cfg.caps = FfmpegCaps::all();
        let args = live_hls_args(
            &cfg,
            &job(
                &LiveVideo::Encode {
                    max_height: None,
                    bitrate_kbps: 4000,
                    deinterlace: true,
                },
                &LiveAudio::Aac,
            ),
        )
        .join(" ");
        assert!(args.contains("h264_vaapi") && args.contains("hwupload"));
    }

    #[test]
    fn nvenc_deinterlaces_on_the_gpu_when_ffmpeg_can() {
        let mut cfg = FfmpegConfig::software("ffmpeg");
        cfg.hwaccel = Hwaccel::Nvenc;
        cfg.caps = FfmpegCaps::new(
            &["hwupload_cuda", "bwdif_cuda", "scale_cuda"],
            &["h264_nvenc", "libx264"],
        );
        let v = LiveVideo::Encode {
            max_height: Some(720),
            bitrate_kbps: 3500,
            deinterlace: true,
        };
        let args = live_hls_args(&cfg, &job(&v, &LiveAudio::Aac)).join(" ");
        assert!(args.contains("h264_nvenc") && args.contains("-init_hw_device cuda=cu:0"));
        assert!(
            args.contains("hwupload_cuda,bwdif_cuda")
                && args.contains("scale_cuda=-2:'min(720,ih)'")
                && !args.contains("yadif=")
        );
        cfg.caps = FfmpegCaps::new(&["hwupload_cuda", "yadif_cuda"], &["h264_nvenc"]);
        assert!(live_hls_args(&cfg, &job(&v, &LiveAudio::Aac))
            .join(" ")
            .contains("yadif_cuda"));
        // no CUDA deinterlacer in this ffmpeg: software yadif, then NVENC
        cfg.caps = FfmpegCaps::new(&[], &["h264_nvenc"]);
        let args = live_hls_args(&cfg, &job(&v, &LiveAudio::Aac)).join(" ");
        assert!(args.contains("h264_nvenc") && args.contains("yadif=") && !args.contains("cuda"));
        // progressive source: nothing to deinterlace
        cfg.caps = FfmpegCaps::new(&["hwupload_cuda", "bwdif_cuda"], &["h264_nvenc"]);
        let p = LiveVideo::Encode {
            max_height: None,
            bitrate_kbps: 3500,
            deinterlace: false,
        };
        assert!(!live_hls_args(&cfg, &job(&p, &LiveAudio::Aac))
            .join(" ")
            .contains("bwdif"));
    }
}
