//! Intro and credits detection.
//!
//! - Intro: the audio segment most episodes of a season share within their first ten minutes
//!   ([`consensus`] over fingerprints).
//! - Credits: the audio segment shared in the last minutes if there is one, else the last fade to
//!   black (ffmpeg `blackdetect`) or stretch of silence (`silencedetect`) before the end
//!   ([`pick_credits`]).

use std::collections::HashMap;
use std::time::Duration;

use anyhow::Result;

use crate::ffmpeg;
use crate::fingerprint::{common_segment, Fingerprint, MatchParams};

/// Audio read from the start of each episode to look for the intro.
pub const INTRO_WINDOW_MS: u64 = 600_000;
/// Audio and video read from the end of each episode to look for the credits.
pub const TAIL_WINDOW_MS: u64 = 480_000;
/// An intro is between these lengths.
pub const INTRO_LEN_MS: (f64, f64) = (15_000.0, 180_000.0);
/// Credits (as shared music) are between these lengths.
pub const CREDITS_LEN_MS: (f64, f64) = (20_000.0, 420_000.0);

/// Compare each episode with up to this many neighbours on each side.
const NEIGHBOURS: usize = 4;

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// The segment each episode shares with the others in its season: `(start_ms, end_ms)` within
/// the fingerprinted window, keyed by episode id. Episodes are given in watch order. An episode
/// is reported when it matched enough neighbours (two when it has three or more to compare with,
/// else one) and the median segment has a plausible length.
pub fn consensus(
    fps: &[(i64, Fingerprint)],
    p: MatchParams,
    len_range: (f64, f64),
) -> HashMap<i64, (f64, f64)> {
    let mut found: HashMap<i64, Vec<(f64, f64)>> = HashMap::new();
    for i in 0..fps.len() {
        for j in (i + 1)..fps.len().min(i + 1 + NEIGHBOURS) {
            if let Some(s) = common_segment(&fps[i].1, &fps[j].1, p) {
                found
                    .entry(fps[i].0)
                    .or_default()
                    .push((s.a_start_ms, s.a_end_ms));
                found
                    .entry(fps[j].0)
                    .or_default()
                    .push((s.b_start_ms, s.b_end_ms));
            }
        }
    }
    let mut out = HashMap::new();
    for (idx, (id, _)) in fps.iter().enumerate() {
        let partners = idx.min(NEIGHBOURS) + (fps.len() - idx - 1).min(NEIGHBOURS);
        let need = if partners >= 3 { 2 } else { 1 };
        let Some(segs) = found.get(id).filter(|s| s.len() >= need) else {
            continue;
        };
        let start = median(&mut segs.iter().map(|s| s.0).collect::<Vec<_>>());
        let end = median(&mut segs.iter().map(|s| s.1).collect::<Vec<_>>());
        if end - start >= len_range.0 && end - start <= len_range.1 {
            out.insert(*id, (start, end));
        }
    }
    out
}

// ---- black frames and silence -------------------------------------------------------------

/// `(start, end)` in seconds of every `black_start:.. black_end:..` line.
pub fn parse_blackdetect(log: &str) -> Vec<(f64, f64)> {
    let num = |line: &str, key: &str| -> Option<f64> {
        let rest = &line[line.find(key)? + key.len()..];
        rest.split_whitespace().next()?.parse().ok()
    };
    log.lines()
        .filter(|l| l.contains("blackdetect"))
        .filter_map(|l| Some((num(l, "black_start:")?, num(l, "black_end:")?)))
        .collect()
}

/// `(start, end)` in seconds of every stretch of silence. A silence still running at the end of
/// the log ends at `total`.
pub fn parse_silencedetect(log: &str, total: f64) -> Vec<(f64, f64)> {
    let num = |line: &str, key: &str| -> Option<f64> {
        let rest = &line[line.find(key)? + key.len()..];
        rest.split(|c: char| c.is_whitespace() || c == '|')
            .find(|s| !s.is_empty())?
            .parse()
            .ok()
    };
    let mut out = Vec::new();
    let mut open: Option<f64> = None;
    for l in log.lines().filter(|l| l.contains("silencedetect")) {
        if let Some(s) = num(l, "silence_start:") {
            open = Some(s);
        } else if let (Some(e), Some(s)) = (num(l, "silence_end:"), open.take()) {
            out.push((s, e));
        }
    }
    if let Some(s) = open {
        out.push((s, total));
    }
    out
}

/// Black and silent stretches of the last window of a file, in milliseconds from the file start.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct TailScan {
    pub black: Vec<(i64, i64)>,
    pub silence: Vec<(i64, i64)>,
}

/// Decode the last `window_ms` of `input` and note where it goes black or silent.
pub async fn scan_tail(
    ffmpeg_bin: &str,
    input: &str,
    duration_ms: u64,
    window_ms: u64,
) -> Result<TailScan> {
    let start = duration_ms.saturating_sub(window_ms);
    let len = duration_ms - start;
    let args: Vec<String> = [
        "-loglevel".to_string(),
        "info".into(),
        "-threads".into(),
        "1".into(),
        "-ss".into(),
        format!("{:.3}", start as f64 / 1000.0),
        "-i".into(),
        input.into(),
        "-vf".into(),
        "fps=2,scale=160:-2,blackdetect=d=0.4:pic_th=0.97:pix_th=0.10".into(),
        "-af".into(),
        "silencedetect=n=-50dB:d=1.2".into(),
        "-sn".into(),
        "-dn".into(),
        "-f".into(),
        "null".into(),
        "-".into(),
    ]
    .to_vec();
    let out = ffmpeg::run(ffmpeg_bin, &args, Duration::from_secs(900), 0).await?;
    let shift = |v: Vec<(f64, f64)>| -> Vec<(i64, i64)> {
        v.into_iter()
            .map(|(a, b)| {
                (
                    start as i64 + (a * 1000.0) as i64,
                    start as i64 + (b * 1000.0) as i64,
                )
            })
            .collect()
    };
    Ok(TailScan {
        black: shift(parse_blackdetect(&out.stderr)),
        silence: shift(parse_silencedetect(&out.stderr, len as f64 / 1000.0)),
    })
}

/// Video read from the end of a film to look for the credits (they run longer than an episode's).
pub const FILM_TAIL_WINDOW_MS: u64 = 600_000;

/// Decode the video of the last `window_ms` of `input` (no audio) and note where it goes black.
/// Looser than the episode scan: credits roll as small white text on black, which `pic_th` 0.95
/// still counts as black.
pub async fn scan_black(
    ffmpeg_bin: &str,
    input: &str,
    duration_ms: u64,
    window_ms: u64,
) -> Result<Vec<(i64, i64)>> {
    let start = duration_ms.saturating_sub(window_ms);
    let args: Vec<String> = [
        "-loglevel",
        "info",
        "-threads",
        "1",
        "-ss",
        &format!("{:.3}", start as f64 / 1000.0),
        "-i",
        input,
        "-vf",
        "fps=2,scale=160:-2,blackdetect=d=0.4:pic_th=0.95:pix_th=0.10",
        "-an",
        "-sn",
        "-dn",
        "-f",
        "null",
        "-",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let out = ffmpeg::run(ffmpeg_bin, &args, Duration::from_secs(900), 0).await?;
    Ok(parse_blackdetect(&out.stderr)
        .into_iter()
        .map(|(a, b)| {
            (
                start as i64 + (a * 1000.0) as i64,
                start as i64 + (b * 1000.0) as i64,
            )
        })
        .collect())
}

/// Black stretches closer together than this are one (a line of credits text can break one up).
const FILM_BLACK_GAP_MS: i64 = 4_000;
/// A film's credits, rolling over black, last at least this long.
const FILM_CREDITS_MIN_MS: i64 = 60_000;
/// ... and the black runs to within this of the end (a logo or a last frame may follow).
const FILM_CREDITS_END_SLACK_MS: i64 = 90_000;

/// Where a film's credits start, from the black stretches of its last `window_ms`. Deliberately
/// strict, since a wrong "Skip credits" is worse than none: the (merged) black has to run for at
/// least a minute, to within 90 s of the end, and start inside the window (a block that starts
/// at the window's edge began earlier, so its start is unknown). Credits over a picture, or
/// scrolling text dense enough not to count as black, give nothing.
pub fn film_credits(duration_ms: i64, window_ms: i64, black: &[(i64, i64)]) -> Option<i64> {
    let window_start = duration_ms - window_ms;
    let mut sorted: Vec<(i64, i64)> = black.to_vec();
    sorted.sort();
    let mut merged: Vec<(i64, i64)> = Vec::new();
    for (s, e) in sorted {
        match merged.last_mut() {
            Some(last) if s - last.1 <= FILM_BLACK_GAP_MS => last.1 = last.1.max(e),
            _ => merged.push((s, e)),
        }
    }
    let (s, e) = *merged.last()?;
    // ffmpeg reports a black run still going at the end as ending there
    let runs_to_end = duration_ms - e <= FILM_CREDITS_END_SLACK_MS;
    (runs_to_end
        && e - s >= FILM_CREDITS_MIN_MS
        && s > window_start + 2_000
        && s < duration_ms - 30_000)
        .then_some(s)
}

/// What had to be at least this far from the end to count as the start of the credits.
const MIN_CREDITS_MS: i64 = 25_000;

/// Where the credits start (and how it was found), if they can be told.
///
/// 1. `audio`: the shared audio segment of the tail (credits music), when it runs to near the end.
/// 2. `black`: the end of the last fade to black that leaves at least 25 s of programme after it
///    (a very long black stretch counts from its start).
/// 3. `silence`: the end of the last silence that does.
pub fn pick_credits(
    duration_ms: i64,
    shared_audio: Option<(i64, i64)>,
    scan: &TailScan,
) -> Option<(i64, &'static str)> {
    if let Some((s, e)) = shared_audio {
        if duration_ms - s >= MIN_CREDITS_MS && duration_ms - e <= 60_000 {
            return Some((s, "audio"));
        }
    }
    let window_start = duration_ms - TAIL_WINDOW_MS as i64;
    let usable = |end: i64| end <= duration_ms - MIN_CREDITS_MS && end >= window_start;
    if let Some((s, e)) = scan.black.iter().rev().find(|(_, e)| usable(*e)) {
        return Some((if e - s > 20_000 { *s } else { *e }, "black"));
    }
    scan.silence
        .iter()
        .rev()
        .find(|(_, e)| usable(*e))
        .map(|(_, e)| (*e, "silence"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fingerprint::{spectral, Method};

    // The synthetic episodes of the fingerprint tests, rebuilt here (they are private there).
    fn noise(seed: u64, n: usize, amp: f32) -> Vec<f32> {
        let mut s = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
        (0..n)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                amp * (((s >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0) as f32)
            })
            .collect()
    }

    fn jingle() -> Vec<f32> {
        let mut s = 0x1234_5678_9abc_def0u64;
        let mut bed = noise(999, 24 * 8000, 0.15).into_iter();
        let mut out = Vec::new();
        for _ in 0..24 * 4 {
            let mut freqs = [0f32; 6];
            for f in freqs.iter_mut() {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                *f = 250.0 + (s % 2900) as f32;
            }
            for i in 0..2000 {
                let t = i as f32 / 8000.0;
                let env = (-t * 6.0).exp();
                out.push(
                    env * (freqs
                        .iter()
                        .map(|f| 0.12 * (2.0 * std::f32::consts::PI * f * t).sin())
                        .sum::<f32>()
                        + bed.next().unwrap_or(0.0)),
                );
            }
        }
        out
    }

    fn episode(seed: u64, pre_s: usize, with_jingle: bool) -> Vec<f32> {
        let mut e = noise(seed, pre_s * 8000, 0.25);
        if with_jingle {
            e.extend(
                jingle()
                    .into_iter()
                    .zip(noise(seed + 100, 24 * 8000, 0.03))
                    .map(|(a, b)| a + b),
            );
        } else {
            e.extend(noise(seed + 200, 24 * 8000, 0.25));
        }
        e.extend(noise(seed + 300, 40 * 8000, 0.25));
        e
    }

    #[test]
    fn season_consensus_finds_the_intro_and_skips_a_cold_open_without_one() {
        let eps = [
            (1, episode(1, 12, true)),
            (2, episode(2, 30, true)),
            (3, episode(3, 5, true)),
            (4, episode(4, 18, true)),
            (5, episode(5, 20, false)),
        ];
        let fps: Vec<(i64, Fingerprint)> =
            eps.iter().map(|(id, pcm)| (*id, spectral(pcm))).collect();
        let found = consensus(
            &fps,
            MatchParams::for_method(Method::Spectral),
            INTRO_LEN_MS,
        );
        for (id, start) in [(1, 12.0), (2, 30.0), (3, 5.0), (4, 18.0)] {
            let (s, e) = found
                .get(&id)
                .copied()
                .unwrap_or_else(|| panic!("episode {id}: {found:?}"));
            assert!(
                (s / 1000.0 - start).abs() < 1.5,
                "episode {id} starts at {s}"
            );
            assert!(
                ((e - s) / 1000.0 - 24.0).abs() < 3.0,
                "episode {id} lasts {}",
                e - s
            );
        }
        assert!(
            !found.contains_key(&5),
            "no intro in the episode without the jingle: {found:?}"
        );
    }

    #[test]
    fn two_episodes_are_enough() {
        let fps = vec![
            (1, spectral(&episode(1, 10, true))),
            (2, spectral(&episode(2, 15, true))),
        ];
        let found = consensus(
            &fps,
            MatchParams::for_method(Method::Spectral),
            INTRO_LEN_MS,
        );
        assert_eq!(found.len(), 2);
    }

    #[test]
    fn parses_blackdetect_and_silencedetect() {
        let log = "[blackdetect @ 0x55d] black_start:1018.9 black_end:1020.2 black_duration:1.3\nframe=  1 fps=0\n[blackdetect @ 0x55d] black_start:1300 black_end:1301.5 black_duration:1.5\n";
        assert_eq!(parse_blackdetect(log), [(1018.9, 1020.2), (1300.0, 1301.5)]);
        let log = "[silencedetect @ 0x1] silence_start: 12.5\n[silencedetect @ 0x1] silence_end: 15.25 | silence_duration: 2.75\n[silencedetect @ 0x1] silence_start: 470.1\n";
        assert_eq!(
            parse_silencedetect(log, 480.0),
            [(12.5, 15.25), (470.1, 480.0)]
        );
        assert!(parse_blackdetect("nothing here").is_empty());
    }

    #[test]
    fn credits_prefer_shared_audio_then_black_then_silence() {
        let dur = 2_700_000;
        let scan = TailScan {
            black: vec![
                (2_300_000, 2_301_000),
                (2_580_000, 2_581_500),
                (2_699_000, 2_700_000),
            ],
            silence: vec![(2_500_000, 2_502_000)],
        };
        assert_eq!(
            pick_credits(dur, Some((2_590_000, 2_698_000)), &scan),
            Some((2_590_000, "audio"))
        );
        // shared audio that stops long before the end is not the credits
        assert_eq!(
            pick_credits(dur, Some((2_300_000, 2_330_000)), &scan),
            Some((2_581_500, "black"))
        );
        // the black at the very end leaves no programme after it; the earlier one wins
        assert_eq!(pick_credits(dur, None, &scan), Some((2_581_500, "black")));
        let only_silence = TailScan {
            black: vec![],
            silence: vec![(2_500_000, 2_502_000), (2_699_000, 2_700_000)],
        };
        assert_eq!(
            pick_credits(dur, None, &only_silence),
            Some((2_502_000, "silence"))
        );
        assert_eq!(pick_credits(dur, None, &TailScan::default()), None);
        // before the tail window: ignored
        let early = TailScan {
            black: vec![(1_000_000, 1_001_000)],
            silence: vec![],
        };
        assert_eq!(pick_credits(dur, None, &early), None);
    }

    #[test]
    fn a_long_black_stretch_counts_from_its_start() {
        let scan = TailScan {
            black: vec![(2_500_000, 2_540_000)],
            silence: vec![],
        };
        assert_eq!(
            pick_credits(2_700_000, None, &scan),
            Some((2_500_000, "black"))
        );
    }

    #[test]
    fn a_film_credits_block_must_be_long_and_run_to_the_end() {
        let dur = 6_000_000;
        let w = FILM_TAIL_WINDOW_MS as i64;
        // fade out, then credits on black broken by a few lines of text: one block from 5450 s
        let ok = [
            (5_450_000, 5_490_000),
            (5_493_000, 5_800_000),
            (5_802_000, 5_990_000),
        ];
        assert_eq!(film_credits(dur, w, &ok), Some(5_450_000));
        // a single dark scene in the middle of the window
        assert_eq!(film_credits(dur, w, &[(5_500_000, 5_503_000)]), None);
        // a minute of black that stops long before the end (credits over a picture follow)
        assert_eq!(film_credits(dur, w, &[(5_400_000, 5_470_000)]), None);
        // black that began before the window: its start is unknown
        assert_eq!(film_credits(dur, w, &[(5_400_000, 5_990_000)]), None);
        assert_eq!(
            film_credits(dur, w, &[(5_410_000, 5_990_000)]),
            Some(5_410_000)
        );
        assert_eq!(film_credits(dur, w, &[]), None);
        // a short black right at the end is not credits
        assert_eq!(film_credits(dur, w, &[(5_970_000, 6_000_000)]), None);
    }

    #[tokio::test]
    async fn scans_a_clip_with_black_and_silence() {
        if !ffmpeg::available("ffmpeg").await {
            eprintln!("SKIP: no ffmpeg");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("clip.mkv");
        // 30 s: colour for 20 s then black; a tone for 22 s then silence
        let args: Vec<String> = [
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x90:rate=10:duration=30",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=22,apad=whole_dur=30",
            "-vf",
            "geq=lum='if(lt(T,20),lum(X,Y),0)':cb=128:cr=128",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-t",
            "30",
            "-y",
        ]
        .iter()
        .map(|s| s.to_string())
        .chain([clip.to_string_lossy().into_owned()])
        .collect();
        ffmpeg::run("ffmpeg", &args, Duration::from_secs(60), 0)
            .await
            .unwrap();
        let scan = scan_tail("ffmpeg", clip.to_str().unwrap(), 30_000, 30_000)
            .await
            .unwrap();
        assert!(
            scan.black.iter().any(|(s, _)| (*s - 20_000).abs() < 1_500),
            "{scan:?}"
        );
        assert!(
            scan.silence
                .iter()
                .any(|(s, _)| (*s - 22_000).abs() < 1_500),
            "{scan:?}"
        );
        // the film scan sees the same black, from the last 20 s only, with the clip as a "film"
        let black = scan_black("ffmpeg", clip.to_str().unwrap(), 30_000, 20_000)
            .await
            .unwrap();
        assert!(
            black
                .iter()
                .any(|(s, e)| (*s - 20_000).abs() < 1_500 && *e >= 29_000),
            "{black:?}"
        );
    }
}
