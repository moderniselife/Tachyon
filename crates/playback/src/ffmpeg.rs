//! Building ffmpeg command lines. ffmpeg reads the file from the server's own `/stream` URL
//! and writes plain fragmented-MP4 segment files (`raw_%05d.mp4`) cut at exactly the
//! boundaries of the session's [`SegmentPlan`]; [`crate::fmp4`] turns them into HLS segments.

use std::collections::HashSet;
use std::path::Path;
use std::str::FromStr;

use crate::audio_level;
use crate::decision::{AudioPlan, Decision, VideoCodecOut, VideoPlan};
use crate::plan::SegmentPlan;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Hwaccel {
    #[default]
    None,
    Vaapi,
    Qsv,
    Nvenc,
}

impl Hwaccel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Vaapi => "vaapi",
            Self::Qsv => "qsv",
            Self::Nvenc => "nvenc",
        }
    }
}

impl FromStr for Hwaccel {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "none" | "off" | "software" => Ok(Self::None),
            "vaapi" => Ok(Self::Vaapi),
            "qsv" => Ok(Self::Qsv),
            "nvenc" | "cuda" | "nvidia" => Ok(Self::Nvenc),
            o => Err(format!(
                "unknown hwaccel {o:?}; use none, vaapi, qsv or nvenc"
            )),
        }
    }
}

/// Filters and encoders this ffmpeg build has.
#[derive(Debug, Clone, Default)]
pub struct FfmpegCaps {
    filters: HashSet<String>,
    encoders: HashSet<String>,
}

impl FfmpegCaps {
    pub fn new(filters: &[&str], encoders: &[&str]) -> Self {
        Self {
            filters: filters.iter().map(|s| s.to_string()).collect(),
            encoders: encoders.iter().map(|s| s.to_string()).collect(),
        }
    }

    pub fn from_names(
        filters: impl IntoIterator<Item = String>,
        encoders: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            filters: filters.into_iter().collect(),
            encoders: encoders.into_iter().collect(),
        }
    }

    /// Sorted names of the filters (a remote worker reports them when it registers).
    pub fn filter_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.filters.iter().cloned().collect();
        v.sort();
        v
    }

    /// Sorted names of the encoders.
    pub fn encoder_names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.encoders.iter().cloned().collect();
        v.sort();
        v
    }

    /// Everything we may use (for tests).
    pub fn all() -> Self {
        Self::new(
            &[
                "zscale",
                "tonemap",
                "tonemap_vaapi",
                "scale_vaapi",
                "vpp_qsv",
                "scale_cuda",
                "tonemap_cuda",
                "overlay",
            ],
            &[
                "libx264",
                "libx265",
                "aac",
                "ac3",
                "h264_vaapi",
                "hevc_vaapi",
                "h264_qsv",
                "hevc_qsv",
                "h264_nvenc",
                "hevc_nvenc",
            ],
        )
    }

    pub fn has_filter(&self, f: &str) -> bool {
        self.filters.contains(f)
    }
    pub fn has_encoder(&self, e: &str) -> bool {
        self.encoders.contains(e)
    }

    /// Reads `ffmpeg -filters` and `-encoders`.
    pub async fn detect(ffmpeg: &str) -> Self {
        async fn names(ffmpeg: &str, what: &str) -> HashSet<String> {
            let out = tokio::process::Command::new(ffmpeg)
                .args(["-hide_banner", what])
                .output()
                .await;
            let text = out
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            text.lines()
                .filter_map(|l| {
                    let mut it = l.split_whitespace();
                    let flags = it.next()?;
                    let name = it.next()?;
                    (flags.len() >= 3
                        && flags
                            .chars()
                            .all(|c| c.is_ascii_alphabetic() || c == '.' || c == '|' || c == '='))
                    .then(|| name.to_string())
                })
                .collect()
        }
        Self {
            filters: names(ffmpeg, "-filters").await,
            encoders: names(ffmpeg, "-encoders").await,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FfmpegConfig {
    pub path: String,
    pub hwaccel: Hwaccel,
    /// Render node (`/dev/dri/renderD128`) for VAAPI/QSV, device number for NVENC.
    pub device: Option<String>,
    pub caps: FfmpegCaps,
}

impl FfmpegConfig {
    pub fn software(path: &str) -> Self {
        Self {
            path: path.into(),
            hwaccel: Hwaccel::None,
            device: None,
            caps: FfmpegCaps::default(),
        }
    }
}

/// What ffmpeg needs to know about the source picture.
#[derive(Debug, Clone, Copy, Default)]
pub struct SourceFacts {
    pub width: Option<i32>,
    pub height: Option<i32>,
    /// The source video is HEVC (copying it into MP4 needs the `hvc1` tag for Safari).
    pub hevc: bool,
    /// Channels in the source audio track (0: unknown); the downmix matrix depends on it.
    pub audio_channels: u8,
    /// Gain (dB, 0 or more) applied while the audio is converted; see `audio_level`.
    pub audio_gain_db: f32,
}

pub struct Job<'a> {
    pub input_url: &'a str,
    /// First segment to produce (ffmpeg seeks to its start).
    pub first_segment: usize,
    pub plan: &'a SegmentPlan,
    pub decision: &'a Decision,
    pub source: SourceFacts,
    pub out_dir: &'a Path,
}

/// Safety margin on cut times: ffmpeg cuts at the first keyframe at or after the time, and
/// the first packet of a run may sit a frame past its segment start.
const CUT_MARGIN: f64 = 0.1;
/// How far past a keyframe boundary a copied-video run aims its seek: more than ffmpeg's 3/23 s
/// B-frame allowance, far less than the gap to the next keyframe.
const COPY_SEEK_PAD: f64 = 0.2;

const SW_TONEMAP: &str = "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv";

/// The hardware path actually usable for this job (encoder present, no feature it can't do).
pub fn effective_hw(cfg: &FfmpegConfig, codec: VideoCodecOut) -> Hwaccel {
    let enc = match (cfg.hwaccel, codec) {
        (Hwaccel::Vaapi, VideoCodecOut::H264) => "h264_vaapi",
        (Hwaccel::Vaapi, VideoCodecOut::Hevc) => "hevc_vaapi",
        (Hwaccel::Qsv, VideoCodecOut::H264) => "h264_qsv",
        (Hwaccel::Qsv, VideoCodecOut::Hevc) => "hevc_qsv",
        (Hwaccel::Nvenc, VideoCodecOut::H264) => "h264_nvenc",
        (Hwaccel::Nvenc, VideoCodecOut::Hevc) => "hevc_nvenc",
        (Hwaccel::None, _) => return Hwaccel::None,
    };
    if cfg.caps.has_encoder(enc) {
        cfg.hwaccel
    } else {
        Hwaccel::None
    }
}

pub fn build_args(cfg: &FfmpegConfig, job: &Job) -> Vec<String> {
    let d = job.decision;
    let mut a: Vec<String> = vec![];
    let mut push = |items: &[&str]| a.extend(items.iter().map(|s| s.to_string()));
    push(&["-hide_banner", "-loglevel", "warning", "-nostdin", "-y"]);

    let start = job.plan.boundary(job.first_segment);

    // ---- video path ----
    let (hw, vf_graph, vmap) = match &d.video {
        VideoPlan::Copy => (Hwaccel::None, None, "0:v:0?".to_string()),
        VideoPlan::Encode {
            codec, max_height, ..
        } => {
            let hw = effective_hw(cfg, *codec);
            let (hw, chain) = video_chain(cfg, hw, d, *max_height);
            let burn = d.burn_subtitle;
            let g = match (burn, chain) {
                (Some(s), c) => Some(burn_graph(&c, s, hw)),
                (None, c) => Some(c),
            };
            let hw = if burn.is_some() {
                effective_hw_after_burn(hw)
            } else {
                hw
            };
            (
                hw,
                g,
                if d.burn_subtitle.is_some() {
                    "[v]".to_string()
                } else {
                    "0:v:0?".to_string()
                },
            )
        }
    };
    let hw_decode = hw != Hwaccel::None && d.burn_subtitle.is_none() && hw_decodes(cfg, d);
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

    // ---- input ----
    push(&["-analyzeduration", "3000000", "-probesize", "5000000"]);
    if start > 0.0 {
        // Copied video starts on the keyframe at `start` (a plan boundary). For video with
        // B-frames ffmpeg aims its seek 3/23 s early (its dts heuristic), which lands on the
        // keyframe *before* `start`: the run then began seconds early, every cut fell on the
        // wrong keyframe, and the segments overlapped and left holes (South Park S28E02: the
        // picture repeated, jumped back, then froze under the sound). Aiming just past the
        // boundary lands on it; the timestamps start from the first packet kept either way.
        let seek = if matches!(d.video, VideoPlan::Copy) {
            start + COPY_SEEK_PAD
        } else {
            start
        };
        push(&["-ss", &format!("{seek:.3}")]);
    }
    push(&["-protocol_whitelist", INPUT_PROTOCOLS, "-i", job.input_url]);

    if let Some(g) = &vf_graph {
        if d.burn_subtitle.is_some() {
            push(&["-filter_complex", g]);
        }
    }
    push(&["-map", &vmap]);
    if let Some(ai) = d.audio_index {
        if d.audio != AudioPlan::None {
            push(&["-map", &format!("0:{ai}")]);
        }
    }
    push(&["-sn", "-dn", "-map_metadata", "-1", "-map_chapters", "-1"]);

    // ---- video codec ----
    match &d.video {
        VideoPlan::Copy => {
            push(&["-c:v", "copy"]);
            if job.source.hevc {
                push(&["-tag:v", "hvc1"]);
                // Dolby Vision files carry its metadata (NAL 62) and, on Blu-ray rips, a second
                // layer (NAL 63) inside every picture. The output declares no Dolby Vision (no
                // dvvC box), so a player gets data it was not told about: AVPlayer on Apple TV
                // is the one that cannot be trusted with it. The HDR10 picture underneath is whole
                // without them, and the segments are smaller by the second layer.
                push(&["-bsf:v", "filter_units=remove_types=62|63"]);
            }
        }
        VideoPlan::Encode {
            codec,
            bitrate_kbps,
            ..
        } => {
            if let (Some(g), None) = (&vf_graph, d.burn_subtitle) {
                push(&["-vf", g]);
            }
            let b = *bitrate_kbps;
            let (maxrate, bufsize) = (format!("{b}k"), format!("{}k", b * 2));
            match (hw, codec) {
                (Hwaccel::None, VideoCodecOut::H264) => push(&[
                    "-c:v",
                    "libx264",
                    "-preset",
                    "veryfast",
                    "-profile:v",
                    "high",
                    "-level",
                    "4.1",
                    "-crf",
                    "22",
                    "-maxrate",
                    &maxrate,
                    "-bufsize",
                    &bufsize,
                ]),
                (Hwaccel::None, VideoCodecOut::Hevc) => push(&[
                    "-c:v", "libx265", "-preset", "veryfast", "-crf", "24", "-maxrate", &maxrate,
                    "-bufsize", &bufsize, "-tag:v", "hvc1",
                ]),
                (Hwaccel::Vaapi, c) => push(&[
                    "-c:v",
                    if *c == VideoCodecOut::H264 {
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
                    if *c == VideoCodecOut::H264 {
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
                    if *c == VideoCodecOut::H264 {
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
            if *codec == VideoCodecOut::Hevc && hw != Hwaccel::None {
                push(&["-tag:v", "hvc1"]);
            }
            // Keyframe at the first frame of every grid slot, so cuts land on the plan
            if job.plan.keyframe_aligned {
                // The plan follows another file's keyframes (a session that switched to a
                // re-encoded version): force one at every remaining boundary, as they are
                let ts: Vec<String> = (job.first_segment + 1..job.plan.len())
                    .map(|i| format!("{:.3}", (job.plan.boundary(i) - start).max(0.001)))
                    .collect();
                // The init segment the client holds describes the first file's encode: repeat
                // this encode's own parameter sets in the stream at every keyframe
                push(&["-bsf:v", "dump_extra=freq=keyframe"]);
                if ts.is_empty() {
                    push(&["-force_key_frames", "0"]);
                } else {
                    push(&["-force_key_frames", &format!("0,{}", ts.join(","))]);
                }
            } else {
                let len = job
                    .plan
                    .segments
                    .first()
                    .map(|s| s.dur)
                    .unwrap_or(4.0)
                    .max(1.0);
                push(&["-force_key_frames", &format!("expr:if(isnan(prev_forced_t),1,gte(floor(t/{len}),floor(prev_forced_t/{len})+1))")]);
            }
        }
    }

    // ---- audio ----
    match &d.audio {
        AudioPlan::None => push(&["-an"]),
        AudioPlan::Copy => {
            push(&["-c:a", "copy"]);
            // A run that starts mid-file seeks to the keyframe before `start`. Re-encoded video is
            // trimmed to `start` exactly, but copied audio kept everything from that keyframe, up
            // to a whole GOP early: the run's timestamps started at the audio, every cut landed
            // that much before its boundary, and the first segment's audio ran ahead of its
            // picture. Drop the copied audio from before `start` too. (Copied video starts on the
            // keyframe at `start` itself, so a remux needs nothing.)
            if matches!(d.video, VideoPlan::Encode { .. }) && start > 0.0 {
                push(&["-copypriorss:a", "0"]);
            }
        }
        AudioPlan::Aac {
            channels,
            bitrate_kbps,
        }
        | AudioPlan::Ac3 {
            channels,
            bitrate_kbps,
        } => {
            // The downmix and level of converted audio: see `audio_level` for why `-ac` alone is
            // about 8 dB too quiet. A fixed chain, so a run that starts at a seek matches one
            // that has been going for an hour.
            if let Some(f) = audio_level::filter(
                &d.audio,
                job.source.audio_channels,
                job.source.audio_gain_db,
            ) {
                push(&["-af", &f]);
            }
            let codec = if matches!(d.audio, AudioPlan::Aac { .. }) {
                "aac"
            } else {
                "ac3"
            };
            push(&[
                "-c:a",
                codec,
                "-ac",
                &channels.to_string(),
                "-b:a",
                &format!("{bitrate_kbps}k"),
            ]);
        }
    }

    // ---- output: segments cut at the plan's boundaries after the first one ----
    let times: Vec<String> = (job.first_segment + 1..job.plan.len())
        .map(|i| {
            format!(
                "{:.3}",
                (job.plan.boundary(i) - start - CUT_MARGIN).max(0.001)
            )
        })
        .collect();
    push(&["-max_muxing_queue_size", "2048", "-f", "segment"]);
    if !times.is_empty() {
        push(&["-segment_times", &times.join(",")]);
    } else {
        push(&["-segment_time", "100000"]);
    }
    push(&["-segment_start_number", &job.first_segment.to_string()]);
    // AC-3 and E-AC-3, copied or encoded, have no parameters to put in an empty moov until their
    // first packet: ffmpeg 8 refuses ("Cannot write moov atom before AC3 packets") and the session
    // fails on its first segment. delay_moov writes the same moov, at the start of the file, once
    // every stream has a packet in; it costs nothing for the other codecs, so it is always on.
    // A delayed moov also gets edit lists: where each track starts in the run. Every file's
    // timestamps start at zero, so they are the only record of how far apart the audio and video
    // start, and of an open GOP's leading frames; the server places segments by them, and takes
    // them out of the init it hands the player.
    let movflags = "movflags=+frag_keyframe+empty_moov+default_base_moof+delay_moov";
    push(&[
        "-segment_format",
        "mp4",
        "-segment_format_options",
        movflags,
        "-reset_timestamps",
        "0",
    ]);
    let pattern = job.out_dir.join("raw_%05d.mp4");
    push(&[&pattern.to_string_lossy()]);
    a
}

/// Whether hardware decoding is attempted: only when every filter we need exists in hardware.
pub(crate) fn hw_decodes(cfg: &FfmpegConfig, d: &Decision) -> bool {
    if d.software_decode {
        return false;
    }
    match cfg.hwaccel {
        Hwaccel::Vaapi => {
            cfg.caps.has_filter("scale_vaapi")
                && (!d.tonemap || cfg.caps.has_filter("tonemap_vaapi"))
        }
        Hwaccel::Qsv => cfg.caps.has_filter("vpp_qsv"),
        Hwaccel::Nvenc => {
            cfg.caps.has_filter("scale_cuda") && (!d.tonemap || cfg.caps.has_filter("tonemap_cuda"))
        }
        Hwaccel::None => false,
    }
}

fn effective_hw_after_burn(hw: Hwaccel) -> Hwaccel {
    hw
}

/// The video filter chain (without labels) and the hardware path it assumes.
pub(crate) fn video_chain(
    cfg: &FfmpegConfig,
    hw: Hwaccel,
    d: &Decision,
    max_height: Option<i32>,
) -> (Hwaccel, String) {
    let h = max_height.map(|h| h.to_string());
    let sw_scale = |h: &Option<String>| h.as_ref().map(|h| format!("scale=-2:{h}"));
    if hw != Hwaccel::None && d.burn_subtitle.is_none() && hw_decodes(cfg, d) {
        // everything stays on the GPU
        let chain = match hw {
            Hwaccel::Vaapi => {
                let mut parts = vec![];
                if d.tonemap {
                    parts.push("tonemap_vaapi=format=nv12:p=bt709:t=bt709:m=bt709".to_string());
                }
                parts.push(format!(
                    "scale_vaapi=w=-2:h={}:format=nv12",
                    h.as_deref().unwrap_or("-2")
                ));
                parts.join(",")
            }
            Hwaccel::Qsv => format!(
                "vpp_qsv=w=-1:h={}:format=nv12{}",
                h.as_deref().unwrap_or("0"),
                if d.tonemap { ":tonemap=1" } else { "" }
            ),
            Hwaccel::Nvenc => {
                let mut parts = vec![];
                if d.tonemap {
                    parts.push("tonemap_cuda=format=nv12:p=bt709:t=bt709:m=bt709".to_string());
                }
                parts.push(format!(
                    "scale_cuda=w=-2:h={}:format=nv12",
                    h.as_deref().unwrap_or("-2")
                ));
                parts.join(",")
            }
            Hwaccel::None => unreachable!(),
        };
        return (hw, chain);
    }
    // software chain; hardware encoders get the frames uploaded at the end
    let mut parts: Vec<String> = vec![];
    if d.tonemap {
        if cfg.caps.has_filter("zscale") && cfg.caps.has_filter("tonemap") {
            parts.push(SW_TONEMAP.to_string());
        } else {
            tracing::warn!("this ffmpeg has no zscale/tonemap filters: HDR is not tone-mapped");
        }
    }
    if let Some(s) = sw_scale(&h) {
        parts.push(s);
    }
    match hw {
        Hwaccel::Vaapi | Hwaccel::Qsv => {
            parts.push("format=nv12".into());
            parts.push("hwupload".into());
        }
        _ => parts.push("format=yuv420p".into()),
    }
    (hw, parts.join(","))
}

/// A filter graph that overlays the image subtitle `sub` on the (software) video chain.
/// The overlay runs at the source's resolution, before scaling, so bitmap subtitles line up.
fn burn_graph(chain: &str, sub: i32, hw: Hwaccel) -> String {
    // split the chain: tone mapping first, then overlay, then scale and format
    let (pre, post): (Vec<&str>, Vec<&str>) = chain.split(',').partition(|f| {
        f.starts_with("zscale") || f.starts_with("tonemap") || f.starts_with("format=gbrpf32le")
    });
    let pre = if pre.is_empty() {
        "null".to_string()
    } else {
        pre.join(",")
    };
    let post = if post.is_empty() {
        "null".to_string()
    } else {
        post.join(",")
    };
    let _ = hw;
    format!("[0:v:0]{pre}[a];[a][0:{sub}]overlay=eof_action=pass[b];[b]{post}[v]")
}

/// What an input may be read over: local files and HTTP(S). A playlist or container from a
/// remote server can't point ffmpeg at anything else (another protocol, a local socket).
pub const INPUT_PROTOCOLS: &str = "file,http,https,tcp,tls,crypto";

/// `ffmpeg` arguments that extract embedded text subtitles to WebVTT files, one pass.
pub fn subtitle_args(
    input_url: &str,
    outputs: &[(i32, std::path::PathBuf)],
    format: &str,
) -> Vec<String> {
    let mut a: Vec<String> = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-y",
        "-protocol_whitelist",
        INPUT_PROTOCOLS,
        "-i",
        input_url,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    for (idx, path) in outputs {
        a.extend([
            "-map".to_string(),
            format!("0:{idx}"),
            "-vn".into(),
            "-an".into(),
            "-f".into(),
            format.to_string(),
            path.to_string_lossy().into_owned(),
        ]);
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decision::*;
    use std::path::PathBuf;

    fn decision(video: VideoPlan, audio: AudioPlan) -> Decision {
        Decision {
            method: Method::Transcode,
            reasons: vec![],
            video,
            audio,
            audio_index: Some(1),
            burn_subtitle: None,
            tonemap: false,
            software_decode: false,
        }
    }
    fn enc(h: Option<i32>) -> VideoPlan {
        VideoPlan::Encode {
            codec: VideoCodecOut::H264,
            max_height: h,
            bitrate_kbps: 6000,
        }
    }
    fn run(cfg: &FfmpegConfig, d: &Decision, first: usize) -> Vec<String> {
        let plan = SegmentPlan::grid(40.0);
        build_args(
            cfg,
            &Job {
                input_url: "http://127.0.0.1:8790/stream/s/a.mkv",
                first_segment: first,
                plan: &plan,
                decision: d,
                source: SourceFacts {
                    width: Some(3840),
                    height: Some(2160),
                    hevc: false,
                    audio_channels: 6,
                    audio_gain_db: 6.0,
                },
                out_dir: &PathBuf::from("/tmp/x"),
            },
        )
    }
    fn cfg(h: Hwaccel) -> FfmpegConfig {
        FfmpegConfig {
            path: "ffmpeg".into(),
            hwaccel: h,
            device: Some("/dev/dri/renderD129".into()),
            caps: FfmpegCaps::all(),
        }
    }
    fn has(a: &[String], seq: &[&str]) -> bool {
        a.windows(seq.len())
            .any(|w| w.iter().zip(seq).all(|(x, y)| x == y))
    }
    fn val<'a>(a: &'a [String], key: &str) -> &'a str {
        let i = a
            .iter()
            .position(|x| x == key)
            .unwrap_or_else(|| panic!("no {key} in {a:?}"));
        &a[i + 1]
    }

    #[test]
    fn remux_copies_video_and_converts_audio() {
        let d = decision(
            VideoPlan::Copy,
            AudioPlan::Aac {
                channels: 2,
                bitrate_kbps: 192,
            },
        );
        let a = run(&FfmpegConfig::software("ffmpeg"), &d, 0);
        assert!(has(&a, &["-c:v", "copy"]));
        assert!(has(&a, &["-c:a", "aac", "-ac", "2", "-b:a", "192k"]));
        assert!(has(&a, &["-map", "0:v:0?", "-map", "0:1"]));
        assert!(
            !a.contains(&"-ss".to_string()),
            "no seek when starting at 0"
        );
        assert!(!a.contains(&"-vf".to_string()));
        assert!(!a.contains(&"-force_key_frames".to_string()));
        assert_eq!(val(&a, "-segment_start_number"), "0");
        // cuts at 4, 8, ... 36 s less the margin
        assert!(val(&a, "-segment_times").starts_with("3.900,7.900,11.900"));
        assert!(a.last().unwrap().ends_with("raw_%05d.mp4"));
    }

    #[test]
    fn converted_audio_is_mixed_down_and_levelled_before_it_is_encoded() {
        let aac = run(
            &FfmpegConfig::software("ffmpeg"),
            &decision(
                VideoPlan::Copy,
                AudioPlan::Aac {
                    channels: 2,
                    bitrate_kbps: 192,
                },
            ),
            0,
        );
        let af = val(&aac, "-af");
        assert!(af.starts_with("pan=stereo|FL=0.6*c0+0.8*c2"), "{af}");
        assert!(
            af.contains("volume=6.0dB") && af.contains("alimiter"),
            "{af}"
        );
        let (af_at, codec_at) = (
            aac.iter().position(|x| x == "-af").unwrap(),
            aac.iter().position(|x| x == "-c:a").unwrap(),
        );
        assert!(
            af_at < codec_at,
            "the filter is an output option before the encoder"
        );
        // AC-3 keeps its six channels but still gets the gain (a player's own downmix of it is
        // quieter than the source by up to 8 dB).
        let ac3 = run(
            &FfmpegConfig::software("ffmpeg"),
            &decision(
                VideoPlan::Copy,
                AudioPlan::Ac3 {
                    channels: 6,
                    bitrate_kbps: 640,
                },
            ),
            0,
        );
        assert!(val(&ac3, "-af").starts_with("volume=6.0dB,"), "{ac3:?}");
        assert!(has(&ac3, &["-c:a", "ac3", "-ac", "6", "-b:a", "640k"]));
        // copied audio is never filtered
        let copy = run(
            &FfmpegConfig::software("ffmpeg"),
            &decision(VideoPlan::Copy, AudioPlan::Copy),
            0,
        );
        assert!(!copy.contains(&"-af".to_string()));
    }

    #[test]
    fn ac3_audio_delays_the_moov_until_it_has_a_packet() {
        let ac3 = run(
            &FfmpegConfig::software("ffmpeg"),
            &decision(
                VideoPlan::Copy,
                AudioPlan::Ac3 {
                    channels: 6,
                    bitrate_kbps: 640,
                },
            ),
            0,
        );
        assert!(val(&ac3, "-segment_format_options").contains("+delay_moov"));
        assert!(
            !val(&ac3, "-segment_format_options").contains("use_editlist"),
            "edit lists are kept: they place each track"
        );
        // A copied AC-3 track needs it just the same (Focker In Law, South Park S28E02).
        let aac = run(
            &FfmpegConfig::software("ffmpeg"),
            &decision(
                VideoPlan::Copy,
                AudioPlan::Aac {
                    channels: 2,
                    bitrate_kbps: 192,
                },
            ),
            0,
        );
        assert!(
            val(&aac, "-segment_format_options").contains("delay_moov"),
            "on for every codec"
        );
    }

    #[test]
    fn a_resumed_reencode_drops_copied_audio_from_before_the_seek() {
        // South Park S28E02 (x265 re-encoded, AC-3 copied) resumed at 18 min: the audio began at
        // the keyframe before the seek and every cut of the run landed early.
        let enc = VideoPlan::Encode {
            codec: VideoCodecOut::H264,
            max_height: None,
            bitrate_kbps: 6000,
        };
        let resumed = run(
            &FfmpegConfig::software("ffmpeg"),
            &decision(enc.clone(), AudioPlan::Copy),
            5,
        );
        assert!(has(&resumed, &["-c:a", "copy", "-copypriorss:a", "0"]));
        let from_zero = run(
            &FfmpegConfig::software("ffmpeg"),
            &decision(enc.clone(), AudioPlan::Copy),
            0,
        );
        assert!(!from_zero.contains(&"-copypriorss:a".to_string()));
        // A remux starts on the keyframe at the boundary: nothing to drop.
        let remux = run(
            &FfmpegConfig::software("ffmpeg"),
            &decision(VideoPlan::Copy, AudioPlan::Copy),
            5,
        );
        assert!(!remux.contains(&"-copypriorss:a".to_string()));
        // Encoded audio is trimmed by its decoder already.
        let aac = run(
            &FfmpegConfig::software("ffmpeg"),
            &decision(
                enc,
                AudioPlan::Aac {
                    channels: 2,
                    bitrate_kbps: 192,
                },
            ),
            5,
        );
        assert!(!aac.contains(&"-copypriorss:a".to_string()));
    }

    #[test]
    fn copied_hevc_is_tagged_hvc1() {
        let d = decision(VideoPlan::Copy, AudioPlan::Copy);
        let plan = SegmentPlan::grid(40.0);
        let a = build_args(
            &FfmpegConfig::software("ffmpeg"),
            &Job {
                input_url: "u",
                first_segment: 0,
                plan: &plan,
                decision: &d,
                source: SourceFacts {
                    hevc: true,
                    ..Default::default()
                },
                out_dir: &PathBuf::from("/t"),
            },
        );
        assert!(has(&a, &["-c:v", "copy", "-tag:v", "hvc1"]));
        assert!(has(&a, &["-bsf:v", "filter_units=remove_types=62|63"]));
    }

    #[test]
    fn copied_h264_has_no_filter() {
        let d = decision(VideoPlan::Copy, AudioPlan::Copy);
        let plan = SegmentPlan::grid(40.0);
        let a = build_args(
            &FfmpegConfig::software("ffmpeg"),
            &Job {
                input_url: "u",
                first_segment: 0,
                plan: &plan,
                decision: &d,
                source: SourceFacts::default(),
                out_dir: &PathBuf::from("/t"),
            },
        );
        assert!(!a.iter().any(|x| x == "-bsf:v"));
    }

    #[test]
    fn seeking_restarts_at_the_segment_start() {
        let d = decision(VideoPlan::Copy, AudioPlan::Copy);
        let a = run(&FfmpegConfig::software("ffmpeg"), &d, 5);
        // aimed just past the keyframe at 20 s, so ffmpeg's B-frame seek heuristic doesn't land
        // on the keyframe before it
        assert_eq!(val(&a, "-ss"), "20.200");
        assert!(
            has(
                &a,
                &[
                    "-ss",
                    "20.200",
                    "-protocol_whitelist",
                    INPUT_PROTOCOLS,
                    "-i",
                    "http://127.0.0.1:8790/stream/s/a.mkv"
                ]
            ),
            "-ss goes before -i"
        );
        let enc = run(
            &FfmpegConfig::software("ffmpeg"),
            &decision(
                VideoPlan::Encode {
                    codec: VideoCodecOut::H264,
                    max_height: None,
                    bitrate_kbps: 6000,
                },
                AudioPlan::Copy,
            ),
            5,
        );
        assert_eq!(
            val(&enc, "-ss"),
            "20.000",
            "a re-encode seeks exactly: its decoder trims to the frame"
        );
        assert_eq!(val(&a, "-segment_start_number"), "5");
        // the next cut is segment 6 at 24 s, 4 s after the seek point
        assert!(val(&a, "-segment_times").starts_with("3.900,7.900"));
        assert!(
            !val(&a, "-segment_times").contains("19.9"),
            "no cuts before the seek point"
        );
        let last = val(&a, "-segment_times").split(',').count();
        assert_eq!(last, 4, "segments 6..9 end at 24, 28, 32, 36");
    }

    #[test]
    fn software_transcode_scales_and_forces_keyframes() {
        let d = decision(
            enc(Some(1080)),
            AudioPlan::Aac {
                channels: 2,
                bitrate_kbps: 192,
            },
        );
        let a = run(&FfmpegConfig::software("ffmpeg"), &d, 0);
        assert!(has(&a, &["-c:v", "libx264"]));
        assert_eq!(val(&a, "-vf"), "scale=-2:1080,format=yuv420p");
        assert_eq!(val(&a, "-maxrate"), "6000k");
        assert_eq!(val(&a, "-bufsize"), "12000k");
        assert!(val(&a, "-force_key_frames").contains("floor(t/4)"));
    }

    #[test]
    fn hevc_output_is_tagged_for_safari() {
        let d = decision(
            VideoPlan::Encode {
                codec: VideoCodecOut::Hevc,
                max_height: None,
                bitrate_kbps: 8000,
            },
            AudioPlan::Copy,
        );
        let a = run(&FfmpegConfig::software("ffmpeg"), &d, 0);
        assert!(has(&a, &["-c:v", "libx265"]));
        assert!(has(&a, &["-tag:v", "hvc1"]));
    }

    #[test]
    fn software_tone_mapping() {
        let mut d = decision(enc(None), AudioPlan::Copy);
        d.tonemap = true;
        let a = run(
            &FfmpegConfig {
                caps: FfmpegCaps::all(),
                ..FfmpegConfig::software("ffmpeg")
            },
            &d,
            0,
        );
        let vf = val(&a, "-vf");
        assert!(
            vf.starts_with(
                "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=hable"
            ),
            "{vf}"
        );
        assert!(vf.ends_with("format=yuv420p"));
        // without zscale the chain falls back to a plain conversion
        let bare = FfmpegConfig {
            caps: FfmpegCaps::new(&[], &["libx264"]),
            ..FfmpegConfig::software("ffmpeg")
        };
        let a = run(&bare, &d, 0);
        assert_eq!(val(&a, "-vf"), "format=yuv420p");
    }

    #[test]
    fn vaapi_keeps_frames_on_the_gpu() {
        let mut d = decision(enc(Some(1080)), AudioPlan::Copy);
        d.tonemap = true;
        let a = run(&cfg(Hwaccel::Vaapi), &d, 0);
        assert!(has(
            &a,
            &[
                "-init_hw_device",
                "vaapi=hw:/dev/dri/renderD129",
                "-filter_hw_device",
                "hw"
            ]
        ));
        assert!(has(
            &a,
            &[
                "-hwaccel",
                "vaapi",
                "-hwaccel_device",
                "hw",
                "-hwaccel_output_format",
                "vaapi"
            ]
        ));
        assert_eq!(
            val(&a, "-vf"),
            "tonemap_vaapi=format=nv12:p=bt709:t=bt709:m=bt709,scale_vaapi=w=-2:h=1080:format=nv12"
        );
        assert!(has(&a, &["-c:v", "h264_vaapi"]));
        // hwaccel options come before the input
        let i = a.iter().position(|x| x == "-hwaccel").unwrap();
        let j = a.iter().position(|x| x == "-i").unwrap();
        assert!(i < j);
    }

    #[test]
    fn vaapi_without_gpu_tonemap_decodes_in_software_and_uploads() {
        let mut d = decision(enc(None), AudioPlan::Copy);
        d.tonemap = true;
        let c = FfmpegConfig {
            caps: FfmpegCaps::new(&["zscale", "tonemap", "scale_vaapi"], &["h264_vaapi"]),
            ..cfg(Hwaccel::Vaapi)
        };
        let a = run(&c, &d, 0);
        assert!(!a.contains(&"-hwaccel".to_string()));
        let vf = val(&a, "-vf");
        assert!(
            vf.starts_with("zscale=") && vf.ends_with("format=nv12,hwupload"),
            "{vf}"
        );
        assert!(has(&a, &["-c:v", "h264_vaapi"]));
    }

    #[test]
    fn a_picture_the_chip_cannot_read_is_decoded_in_software_and_still_encoded_on_it() {
        let mut d = decision(enc(None), AudioPlan::Copy);
        let gpu = run(&cfg(Hwaccel::Nvenc), &d, 0);
        assert!(has(&gpu, &["-hwaccel", "cuda"]));
        d.software_decode = true;
        let a = run(&cfg(Hwaccel::Nvenc), &d, 0);
        assert!(!a.contains(&"-hwaccel".to_string()));
        assert_eq!(val(&a, "-vf"), "format=yuv420p");
        assert!(has(&a, &["-c:v", "h264_nvenc"]));
    }

    #[test]
    fn qsv_and_nvenc() {
        let d = decision(enc(Some(720)), AudioPlan::Copy);
        let a = run(&cfg(Hwaccel::Qsv), &d, 0);
        assert!(has(
            &a,
            &[
                "-init_hw_device",
                "vaapi=va:/dev/dri/renderD129",
                "-init_hw_device",
                "qsv=hw@va"
            ]
        ));
        assert!(has(&a, &["-hwaccel", "qsv"]));
        assert_eq!(val(&a, "-vf"), "vpp_qsv=w=-1:h=720:format=nv12");
        assert!(has(&a, &["-c:v", "h264_qsv"]));

        let mut d2 = decision(enc(None), AudioPlan::Copy);
        d2.tonemap = true;
        let a = run(&cfg(Hwaccel::Nvenc), &d2, 0);
        assert!(has(
            &a,
            &[
                "-hwaccel",
                "cuda",
                "-hwaccel_output_format",
                "cuda",
                "-hwaccel_device",
                "/dev/dri/renderD129"
            ]
        ));
        assert!(val(&a, "-vf").starts_with("tonemap_cuda=format=nv12"));
        assert!(has(&a, &["-c:v", "h264_nvenc", "-preset", "p4"]));
    }

    #[test]
    fn missing_hardware_encoder_falls_back_to_software() {
        let d = decision(enc(Some(1080)), AudioPlan::Copy);
        let c = FfmpegConfig {
            caps: FfmpegCaps::new(&["scale_vaapi"], &["libx264"]),
            ..cfg(Hwaccel::Vaapi)
        };
        let a = run(&c, &d, 0);
        assert!(has(&a, &["-c:v", "libx264"]));
        assert!(!a.contains(&"-init_hw_device".to_string()));
    }

    #[test]
    fn burn_in_overlays_before_scaling() {
        let mut d = decision(enc(Some(1080)), AudioPlan::Copy);
        d.burn_subtitle = Some(3);
        let a = run(&FfmpegConfig::software("ffmpeg"), &d, 0);
        assert_eq!(
            val(&a, "-filter_complex"),
            "[0:v:0]null[a];[a][0:3]overlay=eof_action=pass[b];[b]scale=-2:1080,format=yuv420p[v]"
        );
        assert!(has(&a, &["-map", "[v]"]));
        assert!(!a.contains(&"-vf".to_string()));
        // never hardware-decodes when burning in
        let a = run(&cfg(Hwaccel::Vaapi), &d, 0);
        assert!(!a.contains(&"-hwaccel".to_string()));
        assert!(val(&a, "-filter_complex").ends_with("format=nv12,hwupload[v]"));
    }

    #[test]
    fn one_segment_left_has_no_cut_list() {
        let d = decision(VideoPlan::Copy, AudioPlan::Copy);
        let a = run(&FfmpegConfig::software("ffmpeg"), &d, 9);
        assert!(!a.contains(&"-segment_times".to_string()));
        assert!(a.contains(&"-segment_time".to_string()));
    }

    #[test]
    fn hwaccel_parses() {
        assert_eq!("VAAPI".parse::<Hwaccel>(), Ok(Hwaccel::Vaapi));
        assert_eq!("none".parse::<Hwaccel>(), Ok(Hwaccel::None));
        assert_eq!("nvenc".parse::<Hwaccel>(), Ok(Hwaccel::Nvenc));
        assert!("amf".parse::<Hwaccel>().is_err());
    }

    #[test]
    fn subtitle_extraction_args() {
        let a = subtitle_args(
            "http://x/y.mkv",
            &[
                (3, PathBuf::from("/c/3.vtt")),
                (5, PathBuf::from("/c/5.vtt")),
            ],
            "webvtt",
        );
        assert!(has(
            &a,
            &["-map", "0:3", "-vn", "-an", "-f", "webvtt", "/c/3.vtt", "-map", "0:5"]
        ));
    }
}
