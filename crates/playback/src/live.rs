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
    /// Re-encode to H.264 (deinterlaced), scaled down to `max_height` if given.
    Encode { max_height: Option<i32>, bitrate_kbps: i64 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiveDecision {
    pub video: LiveVideo,
    /// Why the video is re-encoded; empty when it is copied.
    pub reasons: Vec<String>,
}

impl LiveDecision {
    pub fn method(&self) -> &'static str {
        match self.video {
            LiveVideo::Copy { .. } => "remux",
            LiveVideo::Encode { .. } => "transcode",
        }
    }
}

/// Copy or encode, from what the client says it plays and the stream's video codec (`None` =
/// unknown, assumed H.264: what Australian and most IPTV streams carry).
pub fn decide_live(profile: Option<&ClientProfile>, source_codec: Option<&str>, source_height: Option<i32>) -> LiveDecision {
    let codec = norm_codec(source_codec.unwrap_or("h264"));
    let mut reasons = vec![];
    if !matches!(codec.as_str(), "h264" | "hevc") {
        reasons.push(format!("{codec} video cannot be carried in HLS fMP4"));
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
    if reasons.is_empty() {
        return LiveDecision { video: LiveVideo::Copy { hevc: codec == "hevc" }, reasons };
    }
    let max_height = profile.and_then(|p| p.max_height).filter(|h| *h > 0);
    let bitrate_kbps = match max_height.or(source_height).unwrap_or(1080) {
        ..=480 => 1_800,
        481..=720 => 3_500,
        _ => 6_000,
    };
    let bitrate_kbps = profile.and_then(|p| p.max_bitrate_kbps).map_or(bitrate_kbps, |m| m.min(bitrate_kbps));
    LiveDecision { video: LiveVideo::Encode { max_height, bitrate_kbps }, reasons }
}

pub struct LiveJob<'a> {
    pub input_url: &'a str,
    pub out_dir: &'a Path,
    pub video: &'a LiveVideo,
    /// Target segment length in seconds.
    pub segment_secs: u32,
    /// Segments kept in the playlist (older ones are deleted from disk).
    pub list_size: u32,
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
        Hwaccel::Vaapi => push(&["-init_hw_device", &format!("vaapi=hw:{dev}"), "-filter_hw_device", "hw"]),
        Hwaccel::Qsv => push(&["-init_hw_device", &format!("vaapi=va:{dev}"), "-init_hw_device", "qsv=hw@va", "-filter_hw_device", "hw"]),
        _ => {}
    }

    push(&["-fflags", "+genpts+discardcorrupt", "-analyzeduration", "2000000", "-probesize", "4000000"]);
    push(&["-i", job.input_url, "-map", "0:v:0", "-map", "0:a:0?", "-sn", "-dn", "-map_metadata", "-1"]);

    match job.video {
        LiveVideo::Copy { hevc } => {
            push(&["-c:v", "copy"]);
            if *hevc {
                push(&["-tag:v", "hvc1"]);
            }
        }
        LiveVideo::Encode { max_height, bitrate_kbps } => {
            let mut chain = vec!["yadif=deint=interlaced".to_string()];
            if let Some(h) = max_height {
                chain.push(format!("scale=-2:'min({h},ih)'"));
            }
            chain.push(match hw {
                Hwaccel::Vaapi | Hwaccel::Qsv => "format=nv12,hwupload".to_string(),
                _ => "format=yuv420p".to_string(),
            });
            push(&["-vf", &chain.join(",")]);
            let rate = format!("{bitrate_kbps}k");
            let buf = format!("{}k", bitrate_kbps * 2);
            match hw {
                Hwaccel::None => push(&["-c:v", "libx264", "-preset", "veryfast", "-tune", "zerolatency", "-profile:v", "high", "-level", "4.1", "-crf", "23", "-maxrate", &rate, "-bufsize", &buf]),
                Hwaccel::Vaapi => push(&["-c:v", "h264_vaapi", "-b:v", &rate, "-maxrate", &rate]),
                Hwaccel::Qsv => push(&["-c:v", "h264_qsv", "-preset", "veryfast", "-b:v", &rate, "-maxrate", &rate]),
                Hwaccel::Nvenc => push(&["-c:v", "h264_nvenc", "-preset", "p4", "-rc", "vbr", "-b:v", &rate, "-maxrate", &rate, "-bufsize", &buf]),
            }
            push(&["-force_key_frames", &format!("expr:gte(t,n_forced*{})", job.segment_secs), "-sc_threshold", "0"]);
        }
    }
    // Audio is always AAC stereo: cheap, and every client plays it.
    push(&["-c:a", "aac", "-ac", "2", "-b:a", "160k", "-af", "aresample=async=1000"]);

    let dir = job.out_dir;
    let seg = dir.join("seg_%05d.m4s");
    let playlist = dir.join("index.m3u8");
    push(&["-max_muxing_queue_size", "2048", "-f", "hls", "-hls_time", &job.segment_secs.to_string(), "-hls_list_size", &job.list_size.to_string()]);
    push(&["-hls_flags", "delete_segments+independent_segments+omit_endlist+temp_file", "-hls_delete_threshold", "2"]);
    push(&["-hls_segment_type", "fmp4", "-hls_fmp4_init_filename", "init.mp4", "-hls_segment_filename", &seg.to_string_lossy()]);
    push(&[&playlist.to_string_lossy()]);
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(video: &[&str], max_height: Option<i32>) -> ClientProfile {
        ClientProfile { video_codecs: video.iter().map(|s| s.to_string()).collect(), max_height, hls: true, ..Default::default() }
    }

    #[test]
    fn copies_h264_for_a_capable_client() {
        let d = decide_live(Some(&profile(&["h264"], None)), Some("h264"), Some(1080));
        assert_eq!(d.video, LiveVideo::Copy { hevc: false });
        assert_eq!(d.method(), "remux");
        assert!(d.reasons.is_empty());
        assert_eq!(decide_live(None, None, None).video, LiveVideo::Copy { hevc: false });
    }

    #[test]
    fn transcodes_when_it_must() {
        let d = decide_live(Some(&profile(&["h264"], None)), Some("mpeg2video"), None);
        assert!(matches!(d.video, LiveVideo::Encode { .. }));
        assert!(d.reasons[0].contains("mpeg2video"));
        let d = decide_live(Some(&profile(&["h264"], None)), Some("hevc"), Some(1080));
        assert!(matches!(d.video, LiveVideo::Encode { .. }), "client lists only h264");
        let d = decide_live(Some(&profile(&["h264"], Some(720))), Some("h264"), Some(1080));
        assert_eq!(d.video, LiveVideo::Encode { max_height: Some(720), bitrate_kbps: 3_500 });
        let mut p = profile(&["h264"], None);
        p.hls = false;
        assert!(!decide_live(Some(&p), Some("h264"), None).reasons.is_empty());
    }

    #[test]
    fn args_for_copy_and_encode() {
        let cfg = FfmpegConfig::software("ffmpeg");
        let dir = Path::new("/tmp/live1");
        let copy = live_hls_args(&cfg, &LiveJob { input_url: "http://t/1", out_dir: dir, video: &LiveVideo::Copy { hevc: false }, segment_secs: 2, list_size: 8 });
        let joined = copy.join(" ");
        assert!(joined.contains("-c:v copy"));
        assert!(joined.contains("-f hls") && joined.contains("-hls_segment_type fmp4"));
        assert!(joined.contains("delete_segments") && joined.contains("omit_endlist"));
        assert!(joined.ends_with("/tmp/live1/index.m3u8"));
        assert!(!joined.contains("libx264"));
        let enc = live_hls_args(&cfg, &LiveJob { input_url: "http://t/1", out_dir: dir, video: &LiveVideo::Encode { max_height: Some(720), bitrate_kbps: 3500 }, segment_secs: 2, list_size: 8 });
        let joined = enc.join(" ");
        assert!(joined.contains("libx264") && joined.contains("yadif") && joined.contains("min(720,ih)"));
        assert!(joined.contains("-b:a 160k"));
    }

    #[test]
    fn hardware_encoder_is_used_when_present() {
        let mut cfg = FfmpegConfig::software("ffmpeg");
        cfg.hwaccel = Hwaccel::Vaapi;
        cfg.caps = crate::ffmpeg::FfmpegCaps::all();
        let args = live_hls_args(&cfg, &LiveJob { input_url: "u", out_dir: Path::new("/x"), video: &LiveVideo::Encode { max_height: None, bitrate_kbps: 4000 }, segment_secs: 2, list_size: 6 }).join(" ");
        assert!(args.contains("h264_vaapi") && args.contains("hwupload"));
    }
}
