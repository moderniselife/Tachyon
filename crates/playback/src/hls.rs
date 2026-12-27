//! HLS playlists. Segments are fMP4: `init.mp4` and `{n}.m4s`.

use crate::decision::{AudioPlan, Decision, VideoCodecOut, VideoPlan};
use crate::media::MediaInfo;
use crate::plan::SegmentPlan;

/// What the master playlist says about the single rendition.
#[derive(Debug, Clone, Default)]
pub struct Rendition {
    /// `BANDWIDTH`: the peak, what a player must be able to download to keep up.
    pub bandwidth_bps: u64,
    /// `AVERAGE-BANDWIDTH`, when measured.
    pub average_bandwidth_bps: Option<u64>,
    /// `VIDEO-RANGE`: `SDR`, `PQ` or `HLG`, when known.
    pub video_range: Option<&'static str>,
    pub resolution: Option<(i32, i32)>,
    /// RFC 6381 codecs string, when known.
    pub codecs: Option<String>,
}

/// The `EXT-X-STREAM-INF` attributes for a rendition.
fn stream_attrs(r: &Rendition) -> String {
    let peak = r.bandwidth_bps.max(100_000);
    let mut attrs = format!("BANDWIDTH={peak}");
    if let Some(avg) = r.average_bandwidth_bps.filter(|a| *a > 0) {
        attrs += &format!(",AVERAGE-BANDWIDTH={}", avg.min(peak));
    }
    if let Some((w, h)) = r.resolution {
        attrs += &format!(",RESOLUTION={w}x{h}");
    }
    if let Some(c) = &r.codecs {
        attrs += &format!(",CODECS=\"{c}\"");
    }
    if let Some(v) = r.video_range {
        attrs += &format!(",VIDEO-RANGE={v}");
    }
    attrs
}

pub fn master_playlist(r: &Rendition, index_uri: &str) -> String {
    let attrs = stream_attrs(r);
    format!("#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-STREAM-INF:{attrs}\n{index_uri}\n")
}

/// The master playlist when a session offers dubbed audio: an audio group with the original
/// sound (carried in the video stream, so no URI) and one rendition per mix of the dub.
pub fn master_playlist_with_audio(
    r: &Rendition,
    index_uri: &str,
    offer: &crate::dub::DubOffer,
) -> String {
    let mut out = String::from("#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n");
    let q = |s: &str| s.replace(['"', '\n', '\r'], "");
    if offer.separate_original {
        out += "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"dub\",NAME=\"Original\",DEFAULT=YES,AUTOSELECT=YES,CHANNELS=\"2\",URI=\"dub/original/index.m3u8\"\n";
    } else {
        out += "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"dub\",NAME=\"Original\",DEFAULT=YES,AUTOSELECT=YES\n";
    }
    for d in &offer.renditions {
        out += &format!(
            "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"dub\",NAME=\"{}\",LANGUAGE=\"{}\",DEFAULT=NO,AUTOSELECT=NO,CHANNELS=\"2\",URI=\"dub/{}/index.m3u8\"\n",
            q(&d.name),
            q(&offer.language),
            q(&d.mix)
        );
    }
    let attrs = stream_attrs(r);
    out += &format!("#EXT-X-STREAM-INF:{attrs},AUDIO=\"dub\"\n{index_uri}\n");
    out
}

/// The full VOD playlist: every segment is listed up front, so a client can seek anywhere
/// and the server starts producing from there. `start` is the segment playback resumes at: the
/// playlist says so (`EXT-X-START`), so a player begins there instead of loading the opening
/// segments first and seeking afterwards (which would start the encoder twice).
pub fn media_playlist(plan: &SegmentPlan, start: usize) -> String {
    let target = plan.max_duration().ceil().max(1.0) as u64;
    let mut s = format!(
        "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:{target}\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-INDEPENDENT-SEGMENTS\n"
    );
    if let Some(seg) = plan.segments.get(start).filter(|_| start > 0) {
        s += &format!("#EXT-X-START:TIME-OFFSET={:.3},PRECISE=YES\n", seg.start);
    }
    s += "#EXT-X-MAP:URI=\"init.mp4\"\n";
    for (i, seg) in plan.segments.iter().enumerate() {
        s += &format!("#EXTINF:{:.3},\n{i}.m4s\n", seg.dur);
    }
    s += "#EXT-X-ENDLIST\n";
    s
}

/// Peak over average for a copied video: a remux of a film runs at the file's average with
/// scenes well above it (the segments of a 25 Mbit/s file measured 22 to 40).
const COPY_PEAK_FACTOR: f64 = 1.5;

/// What the master playlist says about the output of `decision`, from what is known of the file.
/// `bitrate_kbps` is the file's measured bitrate (size over duration when the probe has none).
pub fn rendition_for(
    decision: &Decision,
    media: &MediaInfo,
    resolution: Option<(i32, i32)>,
    bitrate_kbps: i64,
) -> Rendition {
    let avg_kbps = match &decision.video {
        VideoPlan::Encode { bitrate_kbps, .. } => *bitrate_kbps + 200,
        VideoPlan::Copy => bitrate_kbps.max(0),
    };
    let peak_kbps = match &decision.video {
        VideoPlan::Encode { .. } => avg_kbps,
        VideoPlan::Copy => (avg_kbps as f64 * COPY_PEAK_FACTOR) as i64,
    };
    let v = media.video.as_ref();
    let video_range = match (&decision.video, v.and_then(|v| v.hdr.as_deref())) {
        // a re-encode may tone-map: say nothing rather than something untrue
        (VideoPlan::Encode { .. }, _) => None,
        (VideoPlan::Copy, None) => Some("SDR"),
        (VideoPlan::Copy, Some(h)) => {
            let h = h.to_ascii_lowercase();
            if h.contains("hlg") {
                Some("HLG")
            } else if crate::media::is_hdr(&h) || h.contains("dv") || h.contains("dolby") {
                Some("PQ")
            } else {
                Some("SDR")
            }
        }
    };
    Rendition {
        bandwidth_bps: peak_kbps.max(0) as u64 * 1000,
        average_bandwidth_bps: Some(avg_kbps.max(0) as u64 * 1000).filter(|b| *b > 0),
        video_range,
        resolution,
        codecs: codecs_string(decision, media, resolution),
    }
}

/// RFC 6381 codecs of the output (video, then audio), or None when any part is not certain:
/// a half-filled list is worse than none. The HEVC and H.264 levels are upper bounds for the size.
fn codecs_string(
    decision: &Decision,
    media: &MediaInfo,
    resolution: Option<(i32, i32)>,
) -> Option<String> {
    let v = media.video.as_ref()?;
    let tall = resolution.map_or(0, |(_, h)| h) > 1440;
    let ten_bit = v.pix_fmt.as_deref().is_some_and(|p| p.contains("10"));
    let (src, hevc_out) = match &decision.video {
        VideoPlan::Copy => (crate::profile::norm_codec(&v.codec), None),
        VideoPlan::Encode { codec, .. } => (String::new(), Some(*codec)),
    };
    let video = match (src.as_str(), hevc_out) {
        ("hevc", None) if v.pix_fmt.is_some() => {
            let (prof, compat) = if ten_bit { (2, "4") } else { (1, "6") };
            let level = if tall { 153 } else { 123 };
            format!("hvc1.{prof}.{compat}.L{level}.B0")
        }
        ("h264", None) if !v.software_only_h264() => {
            if tall { "avc1.640033" } else { "avc1.64002a" }.to_string()
        }
        (_, Some(VideoCodecOut::H264)) => "avc1.640028".to_string(),
        _ => return None,
    };
    let audio = match &decision.audio {
        AudioPlan::None => None,
        AudioPlan::Aac { .. } => Some("mp4a.40.2"),
        AudioPlan::Ac3 { .. } => Some("ac-3"),
        AudioPlan::Copy => {
            let a = decision
                .audio_index
                .and_then(|i| media.audio.iter().find(|a| a.index == i))
                .or_else(|| media.default_audio())?;
            Some(audio_codec_string(&crate::profile::norm_codec(&a.codec))?)
        }
    };
    Some(match audio {
        Some(a) => format!("{video},{a}"),
        None => video,
    })
}

/// RFC 6381 codec string for the audio we output.
pub fn audio_codec_string(codec: &str) -> Option<&'static str> {
    match codec {
        "aac" => Some("mp4a.40.2"),
        "ac3" => Some("ac-3"),
        "eac3" => Some("ec-3"),
        "mp3" => Some("mp4a.40.34"),
        "opus" => Some("opus"),
        "flac" => Some("fLaC"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resumed_playlist_says_where_to_start() {
        let plan = SegmentPlan::grid(40.0);
        assert!(!media_playlist(&plan, 0).contains("EXT-X-START"));
        let p = media_playlist(&plan, 3);
        let at = plan.segments[3].start;
        assert!(
            p.contains(&format!("#EXT-X-START:TIME-OFFSET={at:.3},PRECISE=YES\n")),
            "{p}"
        );
        assert!(p.find("EXT-X-START").unwrap() < p.find("EXT-X-MAP").unwrap());
    }

    #[test]
    fn media_playlist_lists_every_segment() {
        let p = media_playlist(&SegmentPlan::grid(9.5), 0);
        let lines: Vec<&str> = p.lines().collect();
        assert_eq!(lines[0], "#EXTM3U");
        assert!(p.contains("#EXT-X-TARGETDURATION:4\n"));
        assert!(p.contains("#EXT-X-PLAYLIST-TYPE:VOD"));
        assert!(p.contains("#EXT-X-MAP:URI=\"init.mp4\""));
        assert!(p.contains("#EXTINF:4.000,\n0.m4s\n#EXTINF:4.000,\n1.m4s\n#EXTINF:1.500,\n2.m4s\n"));
        assert!(p.trim_end().ends_with("#EXT-X-ENDLIST"));
        assert_eq!(p.matches("#EXTINF").count(), 3);
    }

    #[test]
    fn keyframe_plans_use_their_own_durations() {
        let plan = SegmentPlan::from_keyframes(&[0.0, 5.5, 11.0], 14.0, 4.0).unwrap();
        let p = media_playlist(&plan, 0);
        assert!(p.contains("#EXTINF:5.500,\n0.m4s"));
        assert!(p.contains("#EXTINF:3.000,\n2.m4s"));
        assert!(p.contains("#EXT-X-TARGETDURATION:6\n"));
    }

    #[test]
    fn master_playlist_lists_the_dub_as_an_audio_group() {
        use crate::dub::{DubOffer, DubRendition};
        let offer = DubOffer {
            language: "ar-EG".into(),
            renditions: vec![
                DubRendition {
                    mix: "duck".into(),
                    name: "Arabic (Egyptian) (dub)".into(),
                },
                DubRendition {
                    mix: "voice".into(),
                    name: "Arabic (Egyptian) (dub, voice only)".into(),
                },
            ],
            separate_original: false,
        };
        let r = Rendition {
            bandwidth_bps: 5_000_000,
            average_bandwidth_bps: Some(4_000_000),
            video_range: Some("PQ"),
            resolution: Some((1280, 720)),
            codecs: Some("avc1.64001f,mp4a.40.2".into()),
            average_bandwidth_bps: None,
            video_range: None,
        };
        let m = super::master_playlist_with_audio(&r, "index.m3u8", &offer);
        assert!(m.contains("#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"dub\",NAME=\"Original\",DEFAULT=YES,AUTOSELECT=YES\n"));
        assert!(m.contains("NAME=\"Arabic (Egyptian) (dub, voice only)\",LANGUAGE=\"ar-EG\",DEFAULT=NO,AUTOSELECT=NO,CHANNELS=\"2\",URI=\"dub/voice/index.m3u8\"\n"));
        assert!(m.contains("URI=\"dub/duck/index.m3u8\""));
        assert!(m.ends_with(",AUDIO=\"dub\"\nindex.m3u8\n"));
        // the dub path says the same about the video as the plain one
        assert!(m.contains("BANDWIDTH=5000000,AVERAGE-BANDWIDTH=4000000,RESOLUTION=1280x720,CODECS=\"avc1.64001f,mp4a.40.2\",VIDEO-RANGE=PQ,AUDIO=\"dub\"\n"));
        // the fallback lists the original as a rendition of its own
        let m = super::master_playlist_with_audio(
            &r,
            "index.m3u8",
            &DubOffer {
                separate_original: true,
                ..offer
            },
        );
        assert!(m.contains("NAME=\"Original\",DEFAULT=YES,AUTOSELECT=YES,CHANNELS=\"2\",URI=\"dub/original/index.m3u8\""));
    }

    #[test]
    fn master_playlist() {
        let m = super::master_playlist(
            &Rendition {
                bandwidth_bps: 8_000_000,
                average_bandwidth_bps: None,
                video_range: None,
                resolution: Some((1920, 1080)),
                codecs: Some("avc1.640028,mp4a.40.2".into()),
            },
            "index.m3u8",
        );
        assert!(m.contains("#EXT-X-STREAM-INF:BANDWIDTH=8000000,RESOLUTION=1920x1080,CODECS=\"avc1.640028,mp4a.40.2\"\nindex.m3u8\n"));
        let m = super::master_playlist(&Rendition::default(), "index.m3u8");
        assert!(m.contains("BANDWIDTH=100000\n"));
    }

    fn hdr_remux_media() -> MediaInfo {
        use crate::media::{AudioStream, VideoStream};
        MediaInfo {
            container: "mkv".into(),
            video: Some(VideoStream {
                codec: "hevc".into(),
                width: Some(3840),
                height: Some(2160),
                hdr: Some("dolby-vision".into()),
                pix_fmt: Some("yuv420p10le".into()),
                ..Default::default()
            }),
            audio: vec![AudioStream {
                index: 1,
                codec: "eac3".into(),
                default: true,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn copy_decision() -> Decision {
        Decision {
            method: crate::decision::Method::Remux,
            reasons: vec![],
            video: VideoPlan::Copy,
            audio: AudioPlan::Copy,
            audio_index: Some(1),
            burn_subtitle: None,
            tonemap: false,
            software_decode: false,
        }
    }

    #[test]
    fn a_remuxed_hdr_film_states_its_real_rate_codecs_and_range() {
        let r = rendition_for(
            &copy_decision(),
            &hdr_remux_media(),
            Some((3840, 2160)),
            25_000,
        );
        let m = super::master_playlist(&r, "index.m3u8");
        assert_eq!(
            m,
            "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n#EXT-X-STREAM-INF:BANDWIDTH=37500000,AVERAGE-BANDWIDTH=25000000,RESOLUTION=3840x2160,CODECS=\"hvc1.2.4.L153.B0,ec-3\",VIDEO-RANGE=PQ\nindex.m3u8\n"
        );
    }

    #[test]
    fn sdr_and_hlg_ranges() {
        let mut m = hdr_remux_media();
        m.video.as_mut().unwrap().hdr = None;
        assert_eq!(
            rendition_for(&copy_decision(), &m, None, 5000).video_range,
            Some("SDR")
        );
        m.video.as_mut().unwrap().hdr = Some("hlg".into());
        assert_eq!(
            rendition_for(&copy_decision(), &m, None, 5000).video_range,
            Some("HLG")
        );
    }

    #[test]
    fn a_re_encode_keeps_its_target_rate_and_claims_no_range() {
        let d = Decision {
            method: crate::decision::Method::Transcode,
            video: VideoPlan::Encode {
                codec: VideoCodecOut::H264,
                max_height: Some(1080),
                bitrate_kbps: 8000,
            },
            audio: AudioPlan::Aac {
                channels: 2,
                bitrate_kbps: 192,
            },
            ..copy_decision()
        };
        let r = rendition_for(&d, &hdr_remux_media(), Some((1920, 1080)), 60_000);
        assert_eq!(
            (r.bandwidth_bps, r.average_bandwidth_bps),
            (8_200_000, Some(8_200_000))
        );
        assert_eq!(r.video_range, None);
        assert_eq!(r.codecs.as_deref(), Some("avc1.640028,mp4a.40.2"));
    }

    #[test]
    fn no_codecs_rather_than_a_guess() {
        let mut m = hdr_remux_media();
        m.audio[0].codec = "truehd".into();
        // the audio is copied but is not one HLS can carry: unknown, so no list at all
        assert_eq!(rendition_for(&copy_decision(), &m, None, 5000).codecs, None);
        m.audio[0].codec = "eac3".into();
        m.video.as_mut().unwrap().pix_fmt = None;
        assert_eq!(rendition_for(&copy_decision(), &m, None, 5000).codecs, None);
    }
}
