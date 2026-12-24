//! HLS playlists. Segments are fMP4: `init.mp4` and `{n}.m4s`.

use crate::plan::SegmentPlan;

/// What the master playlist says about the single rendition.
#[derive(Debug, Clone, Default)]
pub struct Rendition {
    pub bandwidth_bps: u64,
    pub resolution: Option<(i32, i32)>,
    /// RFC 6381 codecs string, when known.
    pub codecs: Option<String>,
}

pub fn master_playlist(r: &Rendition, index_uri: &str) -> String {
    let mut attrs = format!("BANDWIDTH={}", r.bandwidth_bps.max(100_000));
    if let Some((w, h)) = r.resolution {
        attrs += &format!(",RESOLUTION={w}x{h}");
    }
    if let Some(c) = &r.codecs {
        attrs += &format!(",CODECS=\"{c}\"");
    }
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
    let mut attrs = format!("BANDWIDTH={}", r.bandwidth_bps.max(100_000));
    if let Some((w, h)) = r.resolution {
        attrs += &format!(",RESOLUTION={w}x{h}");
    }
    if let Some(c) = &r.codecs {
        attrs += &format!(",CODECS=\"{c}\"");
    }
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
            resolution: Some((1280, 720)),
            codecs: Some("avc1.64001f,mp4a.40.2".into()),
        };
        let m = super::master_playlist_with_audio(&r, "index.m3u8", &offer);
        assert!(m.contains("#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"dub\",NAME=\"Original\",DEFAULT=YES,AUTOSELECT=YES\n"));
        assert!(m.contains("NAME=\"Arabic (Egyptian) (dub, voice only)\",LANGUAGE=\"ar-EG\",DEFAULT=NO,AUTOSELECT=NO,CHANNELS=\"2\",URI=\"dub/voice/index.m3u8\"\n"));
        assert!(m.contains("URI=\"dub/duck/index.m3u8\""));
        assert!(m.ends_with(",AUDIO=\"dub\"\nindex.m3u8\n"));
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
                resolution: Some((1920, 1080)),
                codecs: Some("avc1.640028,mp4a.40.2".into()),
            },
            "index.m3u8",
        );
        assert!(m.contains("#EXT-X-STREAM-INF:BANDWIDTH=8000000,RESOLUTION=1920x1080,CODECS=\"avc1.640028,mp4a.40.2\"\nindex.m3u8\n"));
        let m = super::master_playlist(&Rendition::default(), "index.m3u8");
        assert!(m.contains("BANDWIDTH=100000\n"));
    }
}
