//! How loud re-encoded audio comes out.
//!
//! When the server has to convert a track (DTS, DTS-HD and TrueHD cannot go in HLS, so most Blu-ray
//! remuxes are re-encoded) the result must be as loud as the original, and as loud as the same
//! file on other servers. Two things made it quiet:
//!
//! - ffmpeg's own `-ac 2` downmix scales every channel by 1/(1 + 0.707 + 0.707 ...) so that the sum
//!   can never clip. Dialogue lives in the centre channel alone, so it comes out about 7.7 dB
//!   quieter than the 5.1 it was made from (measured: -27.3 LUFS in, -35.0 LUFS out).
//! - Cinema mixes (DTS and TrueHD on Blu-ray) are mastered about 6 dB quieter than television.
//!
//! The fix is a fixed downmix matrix without that attenuation, a fixed gain (from the file's own
//! measurement when it has one, a safe default by codec when it has not), and a gentle compressor
//! and limiter so louder scenes stay clean. All of it is stateless, so a run that starts at a seek
//! sounds the same as one that has been going for an hour, and segments cut from different runs
//! join without a step. (`dynaudnorm` and `loudnorm` adapt over seconds; after a seek they start
//! about 8 dB lower and climb, which was audible at every seek.)

use crate::decision::AudioPlan;
use crate::media::MediaInfo;
use crate::profile::norm_codec;

/// The most the server ever turns audio up.
pub const MAX_BOOST_DB: f64 = 9.0;
/// Where measured titles are levelled to (the same target the apps use, `LoudnessDto::gain_db`).
pub const TARGET_LUFS: f64 = -20.0;
/// A stereo downmix with the centre kept at full level is about 1 LU louder than the same mix
/// measured as 5.1 (the measurement counts the centre once, a stereo pair counts it twice).
const DOWNMIX_LU: f64 = 1.0;

/// The gain (dB, never negative) to apply while re-encoding a track of `codec`.
/// `measured_lufs`: the file's integrated loudness when it has been measured.
/// `downmix`: the track is being mixed down to stereo.
pub fn gain_db(codec: &str, measured_lufs: Option<f64>, downmix: bool) -> f32 {
    let g = match measured_lufs.filter(|l| l.is_finite()) {
        Some(l) => TARGET_LUFS - l - if downmix { DOWNMIX_LU } else { 0.0 },
        None => match norm_codec(codec).as_str() {
            // Cinema mixes: measured 5.1 DTS-HD MA remux at -27 LUFS, television at about -23.
            "dts" | "dts-hd" | "dtshd" | "truehd" => 6.0,
            // Television and most film audio 5.1 sits around -24 LUFS; mixed down to stereo it
            // needs a lift to the usual level, so a title nobody has measured yet is not quieter
            // than its neighbours. Stereo and surround passed on as they are need none.
            _ if downmix => 3.0,
            _ => 0.0,
        },
    };
    ((g.clamp(0.0, MAX_BOOST_DB) * 10.0).round() / 10.0) as f32
}

/// What the audio converter needs for the track a decision picked: its channel count and the gain.
/// (0, 0.0) when the audio is not converted.
pub fn for_track(
    media: &MediaInfo,
    audio_index: Option<i32>,
    plan: &AudioPlan,
    measured_lufs: Option<f64>,
) -> (u8, f32) {
    let out = match plan {
        AudioPlan::Aac { channels, .. } | AudioPlan::Ac3 { channels, .. } => *channels,
        AudioPlan::None | AudioPlan::Copy => return (0, 0.0),
    };
    let track = audio_index
        .and_then(|i| media.audio.iter().find(|a| a.index == i))
        .or_else(|| media.default_audio());
    let src = track.and_then(|a| a.channels).unwrap_or(0).clamp(0, 8) as u8;
    let codec = track.map(|a| a.codec.as_str()).unwrap_or("");
    (src, gain_db(codec, measured_lufs, out == 2 && src > 2))
}

/// The `-af` chain for a converted track, or `None` when the audio needs nothing (stereo or mono
/// at its own level).
/// `src_channels`: channels in the source track (0 when unknown).
pub fn filter(plan: &AudioPlan, src_channels: u8, gain_db: f32) -> Option<String> {
    let out = match plan {
        AudioPlan::Aac { channels, .. } | AudioPlan::Ac3 { channels, .. } => *channels,
        AudioPlan::None | AudioPlan::Copy => return None,
    };
    let mut f: Vec<String> = Vec::new();
    if let Some(m) = downmix(src_channels, out) {
        f.push(m);
    }
    if gain_db >= 0.05 {
        f.push(format!("volume={gain_db:.1}dB"));
        // Turning up makes loud scenes reach the top: ease them down first, so the limiter only
        // catches the odd peak instead of flattening every explosion.
        f.push("acompressor=threshold=0.25:ratio=2.5:attack=20:release=300:makeup=1".into());
    }
    if f.is_empty() {
        return None;
    }
    // Never clip: the matrix can add up past full scale, and so can the gain.
    f.push("alimiter=limit=0.89:level=disabled".into());
    Some(f.join(","))
}

/// A downmix without ffmpeg's normalising attenuation, by channel position (FL FR FC LFE BL BR
/// [SL SR], the order of every 5.1 and 7.1 layout, "back" or "side"): the centre at -2 dB, the
/// front pair at -4.4 dB, the surrounds at -7 dB and the LFE at -9 dB.
fn downmix(src: u8, out: u8) -> Option<String> {
    match (src, out) {
        (6, 2) => Some(
            "pan=stereo|FL=0.6*c0+0.8*c2+0.35*c3+0.45*c4|FR=0.6*c1+0.8*c2+0.35*c3+0.45*c5".into(),
        ),
        (8, 2) => Some(
            "pan=stereo|FL=0.6*c0+0.8*c2+0.35*c3+0.3*c4+0.3*c6|FR=0.6*c1+0.8*c2+0.35*c3+0.3*c5+0.3*c7"
                .into(),
        ),
        // 7.1 into the 5.1 an AC-3 stream can hold: the back and side pairs share one pair.
        (8, 6) => Some(
            "pan=5.1|FL=c0|FR=c1|FC=c2|LFE=c3|BL=0.7*c4+0.7*c6|BR=0.7*c5+0.7*c7".into(),
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aac() -> AudioPlan {
        AudioPlan::Aac {
            channels: 2,
            bitrate_kbps: 192,
        }
    }
    fn ac3() -> AudioPlan {
        AudioPlan::Ac3 {
            channels: 6,
            bitrate_kbps: 640,
        }
    }

    #[test]
    fn measured_titles_are_levelled_up_to_the_target_but_never_down_or_past_the_cap() {
        // -27 LUFS 5.1 to stereo: 20 - 27 - 1
        assert_eq!(gain_db("dts", Some(-27.0), true), 6.0);
        assert_eq!(gain_db("dts", Some(-27.0), false), 7.0);
        assert_eq!(
            gain_db("ac3", Some(-14.0), false),
            0.0,
            "loud: left to the app"
        );
        assert_eq!(gain_db("ac3", Some(-60.0), false), 9.0, "capped");
        assert_eq!(
            gain_db("ac3", Some(f64::NAN), false),
            0.0,
            "nonsense is no measurement"
        );
    }

    #[test]
    fn unmeasured_cinema_audio_gets_more_than_television_audio() {
        assert_eq!(gain_db("dts", None, true), 6.0);
        assert_eq!(gain_db("DTS-HD", None, false), 6.0);
        assert_eq!(gain_db("truehd", None, false), 6.0);
        assert_eq!(
            gain_db("eac3", None, false),
            0.0,
            "already at the usual level"
        );
    }

    #[test]
    fn unmeasured_television_audio_is_lifted_only_when_it_is_mixed_down() {
        assert_eq!(gain_db("ac3", None, true), 3.0);
        assert_eq!(gain_db("aac", None, true), 3.0);
        assert_eq!(gain_db("ac3", None, false), 0.0);
        // a measurement always wins over the default
        assert_eq!(gain_db("ac3", Some(-24.0), true), 3.0);
        assert_eq!(gain_db("ac3", Some(-20.0), true), 0.0);
    }

    #[test]
    fn a_5_1_to_stereo_downmix_keeps_the_centre_instead_of_scaling_it_down() {
        let f = filter(&aac(), 6, 6.0).unwrap();
        assert!(f.starts_with("pan=stereo|FL=0.6*c0+0.8*c2"), "{f}");
        assert!(f.contains("FR=0.6*c1+0.8*c2+0.35*c3+0.45*c5"), "{f}");
        assert!(f.contains("volume=6.0dB,acompressor="), "{f}");
        assert!(f.ends_with("alimiter=limit=0.89:level=disabled"), "{f}");
        // order: mix, gain, compress, limit
        let (pan, vol, comp, lim) = (
            f.find("pan=").unwrap(),
            f.find("volume=").unwrap(),
            f.find("acompressor").unwrap(),
            f.find("alimiter").unwrap(),
        );
        assert!(pan < vol && vol < comp && comp < lim);
    }

    #[test]
    fn seven_one_is_folded_to_5_1_for_ac3_and_to_stereo_for_aac() {
        let big = AudioPlan::Ac3 {
            channels: 6,
            bitrate_kbps: 640,
        };
        assert!(filter(&big, 8, 0.0).unwrap().starts_with("pan=5.1|"));
        assert!(filter(&aac(), 8, 0.0).unwrap().contains("0.3*c6"));
    }

    #[test]
    fn untouched_audio_has_no_filter() {
        assert_eq!(filter(&aac(), 2, 0.0), None, "stereo at its own level");
        assert_eq!(filter(&ac3(), 6, 0.0), None, "5.1 at its own level");
        assert_eq!(filter(&AudioPlan::Copy, 6, 6.0), None);
        assert_eq!(filter(&AudioPlan::None, 6, 6.0), None);
    }

    #[test]
    fn gain_alone_still_limits() {
        let f = filter(&ac3(), 6, 6.0).unwrap();
        assert!(!f.contains("pan="), "{f}");
        assert!(f.starts_with("volume=6.0dB,"), "{f}");
        assert!(f.ends_with("alimiter=limit=0.89:level=disabled"), "{f}");
    }

    #[test]
    fn odd_layouts_are_left_to_ffmpeg_but_still_levelled() {
        let f = filter(&aac(), 5, 3.0).unwrap();
        assert!(!f.contains("pan="), "{f}");
        assert!(f.contains("volume=3.0dB"), "{f}");
    }

    /// Runs the real chain on a generated 5.1 signal with the dialogue in the centre only (as in a
    /// film's speech scenes) and measures what comes out. Skipped where there is no ffmpeg.
    #[test]
    fn the_real_filter_chain_is_louder_than_ffmpegs_plain_downmix_and_never_clips() {
        use std::process::Command;
        let has_ffmpeg = Command::new("ffmpeg")
            .arg("-version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !has_ffmpeg {
            eprintln!("skipped: no ffmpeg here, the chain was not run");
            return;
        }
        // Speech-like: a 300 Hz tone, 2 s on, 1 s off, centre channel only, peaking at -9 dBFS.
        let src =
            "aevalsrc=exprs=0|0|0.35*sin(2*PI*300*t)*lt(mod(t\\,3)\\,2)|0|0|0:s=48000:d=12:c=5.1";
        let mean_and_peak = |af: Option<String>| -> (f64, f64) {
            let mut c = Command::new("ffmpeg");
            c.args(["-v", "info", "-nostats", "-f", "lavfi", "-i", src]);
            let chain = match af {
                Some(f) => format!("{f},volumedetect"),
                None => "volumedetect".into(),
            };
            c.args(["-af", &chain]);
            let out = c.args(["-f", "null", "-"]).output().unwrap();
            let log = String::from_utf8_lossy(&out.stderr).to_string();
            let num = |key: &str| -> f64 {
                let at = log
                    .rfind(key)
                    .unwrap_or_else(|| panic!("no {key} in {log}"));
                log[at + key.len()..]
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .parse()
                    .unwrap()
            };
            (num("mean_volume:"), num("max_volume:"))
        };
        let old = {
            // volumedetect runs before the -ac 2 at the output, so measure the plain downmix by
            // naming it in the chain: aformat after pan is what -ac 2 does.
            let mut c = Command::new("ffmpeg");
            c.args(["-v", "info", "-nostats", "-f", "lavfi", "-i", src])
                .args(["-ac", "2", "-f", "wav", "-"]);
            let wav = c.output().unwrap().stdout;
            let mut m = Command::new("ffmpeg")
                .args([
                    "-v",
                    "info",
                    "-nostats",
                    "-i",
                    "-",
                    "-af",
                    "volumedetect",
                    "-f",
                    "null",
                    "-",
                ])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            {
                use std::io::Write;
                m.stdin.take().unwrap().write_all(&wav).unwrap();
            }
            let log = String::from_utf8_lossy(&m.wait_with_output().unwrap().stderr).to_string();
            let at = log.rfind("mean_volume:").unwrap() + "mean_volume:".len();
            log[at..]
                .split_whitespace()
                .next()
                .unwrap()
                .parse::<f64>()
                .unwrap()
        };
        let chain = filter(&aac(), 6, gain_db("dts", None, true)).unwrap();
        let (new_mean, new_peak) = mean_and_peak(Some(chain));
        eprintln!("plain -ac 2: {old} dB mean; this chain: {new_mean} dB mean, {new_peak} dB peak");
        assert!(
            new_mean > old + 8.0,
            "new {new_mean} dB vs old plain downmix {old} dB: expected at least 8 dB louder"
        );
        assert!(
            new_peak <= -0.9,
            "peak {new_peak} dBFS must stay under the limiter"
        );
    }

    /// What a TV, console or phone does with the 5.1 the server used to leave it (Media Foundation,
    /// ExoPlayer, AVPlayer: the ITU downmix, scaled so nothing can clip) against what the server's
    /// own stereo now is, on speech in the centre channel. Skipped where there is no ffmpeg.
    #[test]
    fn server_stereo_is_much_louder_than_the_players_own_downmix_of_surround() {
        use std::process::Command;
        if !Command::new("ffmpeg")
            .arg("-version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
        {
            eprintln!("skipped: no ffmpeg here, the chain was not run");
            return;
        }
        let src =
            "aevalsrc=exprs=0|0|0.35*sin(2*PI*300*t)*lt(mod(t\\,3)\\,2)|0|0|0:s=48000:d=12:c=5.1";
        let mean = |af: &str| -> f64 {
            let out = Command::new("ffmpeg")
                .args(["-v", "info", "-nostats", "-f", "lavfi", "-i", src])
                .args(["-af", &format!("{af},volumedetect"), "-f", "null", "-"])
                .output()
                .unwrap();
            let log = String::from_utf8_lossy(&out.stderr).to_string();
            let at = log.rfind("mean_volume:").expect(&log) + "mean_volume:".len();
            log[at..]
                .split_whitespace()
                .next()
                .unwrap()
                .parse()
                .unwrap()
        };
        let players = mean("pan=stereo|FL=0.414*c0+0.293*c2+0.293*c4+0.293*c3|FR=0.414*c1+0.293*c2+0.293*c5+0.293*c3");
        // A title nobody has measured, AC-3 5.1 from television: the 3 dB default.
        let ours = mean(&filter(&aac(), 6, gain_db("ac3", None, true)).unwrap());
        eprintln!("player downmix {players} dB, server stereo {ours} dB");
        assert!(
            ours > players + 6.0,
            "server stereo {ours} dB vs the player's own downmix {players} dB"
        );
    }
}
