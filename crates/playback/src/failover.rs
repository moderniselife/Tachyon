//! Mid-session failover for HLS: when the file a session reads dies, pick another input.
//!
//! The choice is pure (see [`choose`]) so it can be tested without a server:
//!
//! 1. an **identical copy** (same title, same size) on a healthy source: only the input URL
//!    changes, the segment plan stays exactly valid;
//! 2. else the best **other version of the same title and the same edition** whose duration is
//!    within 1 % of the current file's. Its keyframes differ, so ffmpeg re-encodes from the
//!    current segment on and cuts at the session's existing segment boundaries (segments
//!    already served stay valid, see [`adapt_decision`]).
//!
//! Every `(source, path)` is tried once per session; when none is left the session gives up.

use std::collections::HashSet;

use crate::decision::{AudioPlan, Decision, Method, VideoCodecOut, VideoPlan};
use crate::ffmpeg::SourceFacts;
use crate::media::{AudioStream, MediaInfo, VideoStream};
use crate::probe::ProbeResult;
use crate::profile::norm_codec;

/// A file of the title being played, as far as failover cares.
#[derive(Debug, Clone, PartialEq)]
pub struct FileFacts {
    pub source: String,
    pub path: String,
    pub size: i64,
    pub duration_ms: Option<i64>,
    pub edition: Option<String>,
    /// The source is known to be down (circuit open): never chosen.
    pub down: bool,
}

impl FileFacts {
    pub fn key(&self) -> (String, String) {
        (
            self.source.clone(),
            self.path.trim_start_matches('/').to_string(),
        )
    }
}

/// The file a session reads and every other available file of the same title, best first.
#[derive(Debug, Clone)]
pub struct Siblings {
    pub current: FileFacts,
    pub others: Vec<FileFacts>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AltKind {
    /// Same bytes: only the input changes.
    Identical,
    /// Another encode of the same edition: the video is re-encoded to the session's segments.
    Version,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub file: FileFacts,
    pub kind: AltKind,
}

/// Duration tolerance between versions.
pub const DURATION_TOLERANCE: f64 = 0.01;

fn within_tolerance(a: Option<i64>, b: Option<i64>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) if a > 0 && b > 0 => {
            (a - b).unsigned_abs() as f64 <= a.max(b) as f64 * DURATION_TOLERANCE
        }
        _ => false,
    }
}

/// The next input to try, or None when everything has been tried (or nothing qualifies).
/// `others` is in preference order (best first); `tried` holds `(source, path)` pairs.
pub fn choose(
    current: &FileFacts,
    others: &[FileFacts],
    tried: &HashSet<(String, String)>,
) -> Option<Choice> {
    let fresh = |o: &&FileFacts| !o.down && !tried.contains(&o.key()) && o.key() != current.key();
    if let Some(o) = others.iter().filter(fresh).find(|o| o.size == current.size) {
        return Some(Choice {
            file: o.clone(),
            kind: AltKind::Identical,
        });
    }
    others
        .iter()
        .filter(fresh)
        .find(|o| {
            o.edition == current.edition && within_tolerance(current.duration_ms, o.duration_ms)
        })
        .map(|o| Choice {
            file: o.clone(),
            kind: AltKind::Version,
        })
}

/// What a session was started with, to keep a switched stream compatible with the init
/// segment the client already has.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OrigFacts {
    /// Normalised codec of the video (`h264`, `hevc`, ...).
    pub video_codec: String,
    pub height: Option<i32>,
    pub bitrate_kbps: Option<i64>,
    pub audio_codec: Option<String>,
    pub audio_channels: Option<i32>,
    pub audio_language: Option<String>,
}

impl OrigFacts {
    pub fn from_media(m: &MediaInfo, audio_index: Option<i32>) -> Self {
        let a = audio_index
            .and_then(|i| m.audio.iter().find(|a| a.index == i))
            .or_else(|| m.default_audio());
        Self {
            video_codec: m
                .video
                .as_ref()
                .map(|v| norm_codec(&v.codec))
                .unwrap_or_default(),
            height: m.video.as_ref().and_then(|v| v.height),
            bitrate_kbps: m.total_bitrate_kbps(),
            audio_codec: a.map(|a| norm_codec(&a.codec)),
            audio_channels: a.and_then(|a| a.channels),
            audio_language: a.and_then(|a| a.language.clone()),
        }
    }
}

/// ffprobe output as the decision engine's file facts.
pub fn media_from_probe(p: &ProbeResult) -> MediaInfo {
    let mut m = MediaInfo {
        container: p.container.clone(),
        duration_ms: p.duration_ms,
        bitrate_kbps: p.bitrate_kbps,
        ..Default::default()
    };
    for s in &p.streams {
        match s.kind.as_str() {
            "video" if m.video.is_none() => {
                m.video = Some(VideoStream {
                    index: s.index,
                    codec: s.codec.clone(),
                    width: s.width,
                    height: s.height,
                    bitrate_kbps: s.bitrate.map(|b| b / 1000),
                    hdr: s.hdr.clone(),
                    pix_fmt: s.pix_fmt.clone(),
                })
            }
            "audio" => m.audio.push(AudioStream {
                index: s.index,
                codec: s.codec.clone(),
                language: s.language.clone(),
                title: s.title.clone(),
                channels: s.channels,
                bitrate_kbps: s.bitrate.map(|b| b / 1000),
                default: s.default,
            }),
            _ => {}
        }
    }
    m
}

fn aac_kbps(ch: u8) -> u32 {
    (64 * ch as u32).clamp(96, 512)
}
fn ac3_kbps(ch: u8) -> u32 {
    (96 * ch as u32).clamp(192, 640)
}

/// The decision for the same session reading `alt` (a different encode): the output must stay
/// compatible with the init segment already served, so the video is re-encoded to the codec
/// and height the session started with, and audio is copied only when it is the same codec.
/// Err says why this file can't carry the session.
pub fn adapt_decision(
    old: &Decision,
    orig: &OrigFacts,
    alt: &MediaInfo,
) -> Result<(Decision, SourceFacts), String> {
    let v = alt
        .video
        .as_ref()
        .ok_or_else(|| "it has no video".to_string())?;
    let mut d = old.clone();
    d.burn_subtitle = None;
    d.software_decode = v.software_only_h264();
    // Audio: the track in the same language, else the default one
    if old.audio != AudioPlan::None {
        let lang = orig.audio_language.as_deref();
        let pick = alt
            .audio
            .iter()
            .find(|a| {
                lang.is_some()
                    && a.language.as_deref() == lang
                    && orig.audio_codec.as_deref() == Some(norm_codec(&a.codec).as_str())
            })
            .or_else(|| {
                alt.audio
                    .iter()
                    .find(|a| lang.is_some() && a.language.as_deref() == lang)
            })
            .or_else(|| alt.default_audio())
            .ok_or_else(|| "it has no audio".to_string())?;
        d.audio_index = Some(pick.index);
        if old.audio == AudioPlan::Copy {
            let same = orig.audio_codec.as_deref() == Some(norm_codec(&pick.codec).as_str())
                && (orig.audio_channels.is_none()
                    || pick.channels.is_none()
                    || orig.audio_channels == pick.channels);
            if !same {
                let ch = orig.audio_channels.unwrap_or(2).clamp(1, 8) as u8;
                d.audio = match orig.audio_codec.as_deref() {
                    Some("aac") => AudioPlan::Aac {
                        channels: ch,
                        bitrate_kbps: aac_kbps(ch),
                    },
                    Some("ac3") => AudioPlan::Ac3 {
                        channels: ch,
                        bitrate_kbps: ac3_kbps(ch),
                    },
                    other => {
                        return Err(format!(
                            "its audio can't be matched to the {} the client already received",
                            other.unwrap_or("audio")
                        ))
                    }
                };
            }
        }
    }
    // Video: its keyframes are elsewhere, so it can't be copied into the existing segments
    if d.video == VideoPlan::Copy {
        let codec = match orig.video_codec.as_str() {
            "h264" => VideoCodecOut::H264,
            "hevc" => VideoCodecOut::Hevc,
            c => {
                return Err(format!(
                    "{c} video can't be re-encoded to match what the client already received"
                ))
            }
        };
        let h = orig.height.or(v.height);
        let bitrate_kbps = orig
            .bitrate_kbps
            .filter(|b| *b > 0)
            .map(|b| b.min(20_000))
            .unwrap_or(match h.unwrap_or(1080) {
                ..=480 => 1_800,
                481..=720 => 4_000,
                721..=1080 => 8_000,
                _ => 14_000,
            });
        d.video = VideoPlan::Encode {
            codec,
            max_height: h,
            bitrate_kbps,
        };
        d.method = Method::Transcode;
        d.reasons
            .push("the source failed mid-session: playing another version, re-encoded".into());
    }
    let (audio_channels, audio_gain_db) =
        crate::audio_level::for_track(alt, d.audio_index, &d.audio, None);
    let facts = SourceFacts {
        width: v.width,
        height: v.height,
        hevc: norm_codec(&v.codec) == "hevc",
        audio_channels,
        audio_gain_db,
    };
    Ok((d, facts))
}

/// Whether ffmpeg's log looks like the input died (as opposed to an encoder or filter error).
pub fn looks_like_input_error(log: &str) -> bool {
    let l = log.to_ascii_lowercase();
    [
        "http error",
        "server returned",
        "input/output error",
        "i/o error",
        "connection reset",
        "connection refused",
        "connection timed out",
        "error in the pull function",
        "error opening input",
        "end of file",
        "error reading",
        "invalid data found when processing input",
        "operation timed out",
        "broken pipe",
        "bad gateway",
        "service unavailable",
        // a file cut short on the source (a partial upload): the container says there is more
        "ended prematurely",
        "truncated",
    ]
    .iter()
    .any(|p| l.contains(p))
}

/// One switch of input in a session.
#[derive(Debug, Clone, PartialEq)]
pub struct Switch {
    pub from_source: String,
    pub from_path: String,
    pub to_source: String,
    pub to_path: String,
    pub kind: AltKind,
    pub reason: String,
    /// The segment ffmpeg restarted at.
    pub segment: usize,
    pub at_ms: i64,
}

impl Switch {
    /// "switched from local-a:movies/F.mkv to local-b:movies/F.mkv because ..."
    pub fn summary(&self) -> String {
        format!(
            "switched from {}:{} to {}:{} because {}",
            self.from_source, self.from_path, self.to_source, self.to_path, self.reason
        )
    }
}

/// How a session's failover stands, for the admin "now playing" view.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FailoverReport {
    pub switches: Vec<Switch>,
    /// Every alternative has been tried and the session has none left.
    pub exhausted: bool,
    /// The `(source, path)` ffmpeg reads now.
    pub current: (String, String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(source: &str, size: i64, dur: Option<i64>, edition: Option<&str>) -> FileFacts {
        FileFacts {
            source: source.into(),
            path: "m/Film.mkv".into(),
            size,
            duration_ms: dur,
            edition: edition.map(Into::into),
            down: false,
        }
    }
    fn tried(of: &[&FileFacts]) -> HashSet<(String, String)> {
        of.iter().map(|f| f.key()).collect()
    }

    #[test]
    fn identical_copy_beats_a_better_version() {
        let cur = f("a", 1000, Some(600_000), None);
        let other_version = f("b", 5000, Some(600_000), None);
        let identical = f("c", 1000, Some(600_000), None);
        let c = choose(&cur, &[other_version, identical.clone()], &tried(&[&cur])).unwrap();
        assert_eq!((c.kind, c.file), (AltKind::Identical, identical));
    }

    #[test]
    fn version_needs_same_edition_and_duration_within_one_percent() {
        let cur = f("a", 1000, Some(600_000), Some("Director's Cut"));
        let wrong_edition = f("b", 2000, Some(600_000), None);
        let too_long = f("c", 2000, Some(607_000), Some("Director's Cut"));
        let unknown_dur = f("d", 2000, None, Some("Director's Cut"));
        let ok = f("e", 2000, Some(605_900), Some("Director's Cut"));
        let t = tried(&[&cur]);
        assert!(choose(
            &cur,
            &[wrong_edition.clone(), too_long.clone(), unknown_dur.clone()],
            &t
        )
        .is_none());
        let c = choose(
            &cur,
            &[wrong_edition, too_long, unknown_dur, ok.clone()],
            &t,
        )
        .unwrap();
        assert_eq!((c.kind, c.file), (AltKind::Version, ok));
    }

    #[test]
    fn down_sources_and_tried_inputs_are_skipped() {
        let cur = f("a", 1000, Some(600_000), None);
        let mut down = f("b", 1000, Some(600_000), None);
        down.down = true;
        let tried_one = f("c", 1000, Some(600_000), None);
        let good = f("d", 900, Some(600_000), None);
        let mut t = tried(&[&cur, &tried_one]);
        let c = choose(&cur, &[down, tried_one, good.clone()], &t).unwrap();
        assert_eq!(c.file, good);
        // after trying that one too, nothing is left: give up
        t.insert(good.key());
        assert!(choose(&cur, &[], &t).is_none());
    }

    #[test]
    fn never_the_same_input_and_gives_up_when_empty() {
        let cur = f("a", 1000, Some(600_000), None);
        assert!(
            choose(&cur, std::slice::from_ref(&cur), &HashSet::new()).is_none(),
            "the current file is not an alternative"
        );
        assert!(choose(&cur, &[], &HashSet::new()).is_none());
        // a path with a leading slash is the same input
        let mut same = cur.clone();
        same.path = "/m/Film.mkv".into();
        assert!(choose(&cur, &[same], &HashSet::new()).is_none());
    }

    #[test]
    fn walks_through_the_alternatives_once_each() {
        let cur = f("a", 1000, Some(600_000), None);
        let others = vec![
            f("b", 1000, Some(600_000), None),
            f("c", 900, Some(600_000), None),
        ];
        let mut t = tried(&[&cur]);
        let mut seen = vec![];
        while let Some(c) = choose(&cur, &others, &t) {
            t.insert(c.file.key());
            seen.push(c.file.source);
        }
        assert_eq!(seen, vec!["b", "c"]);
    }

    fn remux() -> Decision {
        Decision {
            method: Method::Remux,
            reasons: vec![],
            video: VideoPlan::Copy,
            audio: AudioPlan::Copy,
            audio_index: Some(1),
            burn_subtitle: Some(4),
            tonemap: false,
            software_decode: false,
        }
    }
    fn media(vcodec: &str, acodec: &str, ch: i32) -> MediaInfo {
        MediaInfo {
            container: "mkv".into(),
            duration_ms: Some(600_000),
            bitrate_kbps: Some(5000),
            video: Some(VideoStream {
                index: 0,
                codec: vcodec.into(),
                width: Some(1920),
                height: Some(1080),
                bitrate_kbps: None,
                hdr: None,
                pix_fmt: None,
            }),
            audio: vec![
                AudioStream {
                    index: 1,
                    codec: "dts".into(),
                    language: Some("fra".into()),
                    title: None,
                    channels: Some(6),
                    bitrate_kbps: None,
                    default: true,
                },
                AudioStream {
                    index: 2,
                    codec: acodec.into(),
                    language: Some("eng".into()),
                    title: None,
                    channels: Some(ch),
                    bitrate_kbps: None,
                    default: false,
                },
            ],
            subs: vec![],
        }
    }

    #[test]
    fn a_remux_switches_to_a_reencode_with_the_same_audio_language() {
        let orig = OrigFacts {
            video_codec: "h264".into(),
            height: Some(1080),
            bitrate_kbps: Some(6000),
            audio_codec: Some("aac".into()),
            audio_channels: Some(2),
            audio_language: Some("eng".into()),
        };
        let (d, facts) = adapt_decision(&remux(), &orig, &media("hevc", "aac", 2)).unwrap();
        assert_eq!(d.method, Method::Transcode);
        assert_eq!(
            d.video,
            VideoPlan::Encode {
                codec: VideoCodecOut::H264,
                max_height: Some(1080),
                bitrate_kbps: 6000
            }
        );
        assert_eq!(
            d.audio_index,
            Some(2),
            "the English track, not the default French one"
        );
        assert_eq!(d.audio, AudioPlan::Copy, "same codec: copied");
        assert_eq!(d.burn_subtitle, None);
        assert!(facts.hevc);
        // a different audio codec is re-encoded to the one the init segment declares
        let (d, _) = adapt_decision(&remux(), &orig, &media("h264", "ac3", 6)).unwrap();
        assert_eq!(
            d.audio,
            AudioPlan::Aac {
                channels: 2,
                bitrate_kbps: 128
            }
        );
        // ...but not to a codec we can't encode
        let orig_dts = OrigFacts {
            audio_codec: Some("dts".into()),
            audio_language: None,
            ..orig.clone()
        };
        assert!(adapt_decision(&remux(), &orig_dts, &media("h264", "aac", 2)).is_err());
        // AV1 can't be re-encoded to match
        let av1 = OrigFacts {
            video_codec: "av1".into(),
            ..orig
        };
        assert!(adapt_decision(&remux(), &av1, &media("h264", "aac", 2)).is_err());
    }

    #[test]
    fn input_errors_are_told_from_encoder_errors() {
        assert!(looks_like_input_error(
            "[http @ 0x1] HTTP error 502 Bad Gateway\nError opening input"
        ));
        assert!(looks_like_input_error(
            "[tcp @ 0x2] Connection reset by peer"
        ));
        assert!(!looks_like_input_error(
            "Error initializing output stream 0:0 -- Error while opening encoder"
        ));
        // a partial upload: the file stops 110 MB in, the episode runs on to 22 minutes
        assert!(looks_like_input_error(
            "[in#0/matroska,webm @ 0x5] File ended prematurely\n[out#0/segment @ 0x6] Output file is empty, nothing was encoded"
        ));
    }
}
