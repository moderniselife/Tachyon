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

/// The part of a film's end that is searched for credits.
pub const FILM_TAIL_WINDOW_MS: u64 = 600_000;

/// How far apart the sample frames are.
pub const SAMPLE_STEP_MS: i64 = 5_000;

/// Most frames one film may cost (a ten minute window at one in five seconds is 120).
pub const MAX_SAMPLES: usize = 140;

/// One decoded frame: when it is (a seek lands on the keyframe at or before the time asked
/// for) and whether it is black.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub at_ms: i64,
    pub black: bool,
}

/// What the ffmpeg log of a one-frame decode says: `showinfo` gives the frame's time (counted
/// from where the seek was asked to go: a keyframe just before it is a small negative time),
/// `blackframe` prints a line only for a frame that is (almost) all black.
pub fn parse_frame(log: &str) -> Option<Frame> {
    let secs = log
        .lines()
        .filter(|l| l.contains("showinfo") && l.contains("pts_time:"))
        .find_map(|l| {
            let rest = &l[l.find("pts_time:")? + "pts_time:".len()..];
            rest.split_whitespace().next()?.parse::<f64>().ok()
        })?;
    let black = log
        .lines()
        .any(|l| l.contains("blackframe") && l.contains("pblack:"));
    Some(Frame {
        at_ms: (secs * 1000.0) as i64,
        black,
    })
}

/// Decodes the single frame at (the keyframe at or before) `at_ms`, without reading anything
/// else: the seek goes straight to it, the decoder stops after one frame, the picture is
/// shrunk to a thumbnail and checked for black. `None` when the file has no frame there.
pub async fn sample_frame(ffmpeg_bin: &str, input: &str, at_ms: i64) -> Result<Option<Frame>> {
    let args: Vec<String> = [
        "-loglevel",
        "info",
        "-threads",
        "1",
        "-probesize",
        "2000000",
        "-analyzeduration",
        "2000000",
        "-noaccurate_seek",
        "-ss",
        &format!("{:.3}", at_ms.max(0) as f64 / 1000.0),
        "-i",
        input,
        "-map",
        "0:v:0",
        "-frames:v",
        "1",
        "-vf",
        "scale=96:-2,showinfo,blackframe=amount=95:threshold=32",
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
    let out = ffmpeg::run(ffmpeg_bin, &args, Duration::from_secs(90), 0).await?;
    Ok(parse_frame(&out.stderr).map(|f| Frame {
        at_ms: at_ms.max(0) + f.at_ms,
        black: f.black,
    }))
}

/// What looking for a film's credits found, and what it cost.
#[derive(Debug, Clone, PartialEq)]
pub struct FilmScan {
    pub credits_ms: Option<i64>,
    /// Frames decoded (each is a few small reads from the source).
    pub samples: usize,
}

/// Looks for the credits of a film by sampling single frames, one every five seconds, instead of
/// decoding the last ten minutes: a seek and one frame each, so a film costs kilobytes where
/// reading the whole window cost gigabytes.
///
/// Same strict rule as before (see [`film_credits`]): black for a minute or more, running to
/// within 90 s of the end, starting inside the window. To keep the reads few:
/// 1. Three probe frames at 35, 65 and 95 s before the end. Any black stretch that qualifies
///    contains one of them, so when none is black the film is done after three frames.
/// 2. From the black probe nearest the end, frames at five second steps back to where the black
///    stops (two non-black frames in a row, so one line of text does not break it), then a few
///    halvings to find the start to about a second, and forward to the end the same way.
///    Black that reaches the start of the window began earlier: its start is unknown, no marker.
///
/// `sample(at_ms)` decodes the frame there. Any error from it ends the scan with that error;
/// at most [`MAX_SAMPLES`] frames are taken.
pub async fn scan_film_credits<F, Fut>(
    duration_ms: i64,
    window_ms: i64,
    mut sample: F,
) -> Result<FilmScan>
where
    F: FnMut(i64) -> Fut,
    Fut: std::future::Future<Output = Result<Option<Frame>>>,
{
    // too short to have credits worth skipping
    if duration_ms < 180_000 {
        return Ok(FilmScan {
            credits_ms: None,
            samples: 0,
        });
    }
    let window_ms = window_ms.min(duration_ms / 2);
    let window_start = duration_ms - window_ms;
    let last = duration_ms - 3_000;
    let mut taken = 0usize;
    let mut seen: HashMap<i64, Option<Frame>> = HashMap::new();
    macro_rules! look {
        ($t:expr) => {{
            let t: i64 = $t;
            if let Some(f) = seen.get(&t) {
                *f
            } else if taken >= MAX_SAMPLES {
                None
            } else {
                taken += 1;
                let f = sample(t).await?;
                seen.insert(t, f);
                f
            }
        }};
    }
    let none = |taken| FilmScan {
        credits_ms: None,
        samples: taken,
    };
    // 1. the probes, nearest the end first
    let mut seed = None;
    for back in [35_000, 65_000, 95_000] {
        let t = duration_ms - back;
        if t <= window_start + SAMPLE_STEP_MS {
            continue;
        }
        if look!(t).is_some_and(|f| f.black) {
            seed = Some(t);
            break;
        }
    }
    let Some(seed) = seed else {
        return Ok(none(taken));
    };
    // 2. back from the seed to where the black stops
    let mut lo_t = seed;
    let mut lo_at = seen[&seed].map_or(seed, |f| f.at_ms);
    let mut non_black_t = None;
    let mut misses = 0;
    let mut t = seed - SAMPLE_STEP_MS;
    while t > window_start {
        match look!(t) {
            Some(f) if f.black => {
                lo_t = t;
                lo_at = lo_at.min(f.at_ms);
                misses = 0;
            }
            _ => {
                misses += 1;
                non_black_t.get_or_insert(t);
                if misses >= 2 {
                    break;
                }
            }
        }
        t -= SAMPLE_STEP_MS;
    }
    if misses < 2 {
        // black all the way to the edge of the window: it began earlier
        return Ok(none(taken));
    }
    // the black starts between the first non-black frame and the earliest black one
    let mut nb = non_black_t.unwrap_or(lo_t - SAMPLE_STEP_MS);
    for _ in 0..4 {
        if lo_t - nb <= 1_500 {
            break;
        }
        let mid = (nb + lo_t) / 2;
        match look!(mid) {
            Some(f) if f.black => {
                lo_t = mid;
                lo_at = lo_at.min(f.at_ms);
            }
            _ => nb = mid,
        }
    }
    // 3. forward from the seed to where the black stops (the end, or a logo)
    let mut last_black = seen[&seed].map_or(seed, |f| f.at_ms);
    let mut misses = 0;
    let mut t = seed + SAMPLE_STEP_MS;
    while t <= last && misses < 2 {
        match look!(t) {
            Some(f) if f.black => {
                last_black = last_black.max(f.at_ms);
                misses = 0;
            }
            _ => misses += 1,
        }
        t += SAMPLE_STEP_MS;
    }
    // the black is known to run at least to the last black frame, and probably a little more
    let end = (last_black + SAMPLE_STEP_MS).min(duration_ms);
    Ok(FilmScan {
        credits_ms: film_credits(duration_ms, window_ms, &[(lo_at, end)]),
        samples: taken,
    })
}

/// A film's credits start: from a chapter named like credits when there is one (nothing is
/// read), else by sampling frames. Returns where they start (if anywhere), how it was found
/// ("chapters" or "black") and how many frames it took.
pub async fn film_credits_start<F, Fut>(
    duration_ms: i64,
    chapter_credits: Option<i64>,
    sample: F,
) -> Result<(Option<i64>, &'static str, usize)>
where
    F: FnMut(i64) -> Fut,
    Fut: std::future::Future<Output = Result<Option<Frame>>>,
{
    if let Some(c) = chapter_credits {
        return Ok((Some(c), "chapters", 0));
    }
    let r = scan_film_credits(duration_ms, FILM_TAIL_WINDOW_MS as i64, sample).await?;
    Ok((r.credits_ms, "black", r.samples))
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

/// The earliest a credits roll can plausibly start, for something `duration_ms` long.
///
/// Longer than 40 minutes (films, hour-long drama): the last quarter, and never more than 20
/// minutes from the end (a film's credits, post-credits scenes included, can run a quarter of an hour).
/// Shorter (sitcoms, cartoons, anime): the last fifth and never more than 5 minutes from the end
/// (their credits run one to three). Clients apply the same rule (see docs/api.md, Markers).
pub fn earliest_credits_ms(duration_ms: i64) -> i64 {
    const MIN: i64 = 60_000;
    if duration_ms >= 40 * MIN {
        (duration_ms * 3 / 4).max(duration_ms - 20 * MIN)
    } else {
        (duration_ms * 4 / 5).max(duration_ms - 5 * MIN)
    }
}

/// Whether `start_ms` can be where the credits of something `duration_ms` long start. An unknown
/// length (zero or less) can't be checked and passes.
pub fn credits_start_plausible(duration_ms: i64, start_ms: i64) -> bool {
    duration_ms <= 0 || (start_ms >= earliest_credits_ms(duration_ms) && start_ms < duration_ms)
}

/// Where the credits start (and how it was found), if they can be told.
///
/// 1. `audio`: the shared audio segment of the tail (credits music), when it runs to near the end.
/// 2. `black`: the end of the last fade to black that leaves at least 25 s of programme after it
///    (a very long black stretch counts from its start).
/// 3. `silence`: the end of the last silence that does.
///
/// Black and silence also have to land where credits can start ([`earliest_credits_ms`]): an
/// act break 6 minutes before the end of a 22-minute episode is not the credits, and would
/// otherwise win just by being the last dark or quiet moment of the 8-minute window.
pub fn pick_credits(
    duration_ms: i64,
    shared_audio: Option<(i64, i64)>,
    scan: &TailScan,
) -> Option<(i64, &'static str)> {
    if let Some((s, e)) = shared_audio {
        if duration_ms - s >= MIN_CREDITS_MS
            && duration_ms - e <= 60_000
            && credits_start_plausible(duration_ms, s)
        {
            return Some((s, "audio"));
        }
    }
    let window_start = duration_ms - TAIL_WINDOW_MS as i64;
    let usable = |end: i64| end <= duration_ms - MIN_CREDITS_MS && end >= window_start;
    if let Some((at, _)) = scan
        .black
        .iter()
        .rev()
        .map(|(s, e)| (if e - s > 20_000 { *s } else { *e }, *e))
        .find(|(at, e)| usable(*e) && credits_start_plausible(duration_ms, *at))
    {
        return Some((at, "black"));
    }
    scan.silence
        .iter()
        .rev()
        .find(|(_, e)| usable(*e) && credits_start_plausible(duration_ms, *e))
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
    fn credits_cannot_start_long_before_the_end() {
        // South Park S28E04: 22:18 long, a quiet moment ended at 15:41
        let dur = 1_338_048;
        assert!(!credits_start_plausible(dur, 941_232));
        assert!(credits_start_plausible(dur, 1_290_000));
        // a real roll in an episode of 45 minutes, 8 minutes long
        assert!(credits_start_plausible(2_700_000, 2_220_000));
        assert!(!credits_start_plausible(2_700_000, 1_900_000));
        // a film with a 12 minute roll is fine, one that "starts" an hour in is not
        assert!(credits_start_plausible(7_200_000, 6_480_000));
        assert!(!credits_start_plausible(7_200_000, 3_600_000));
        // a 100 minute film whose "End Credits" chapter is 16 minutes long keeps it; 21 is too many
        assert!(credits_start_plausible(6_000_000, 5_000_000));
        assert!(credits_start_plausible(6_000_000, 4_800_000));
        assert!(!credits_start_plausible(6_000_000, 4_700_000));
        // the same start in a 49 minute episode is not credits
        assert!(!credits_start_plausible(2_955_000, 900_000));
        // a 10 minute cartoon
        assert!(credits_start_plausible(600_000, 540_000));
        assert!(!credits_start_plausible(600_000, 300_000));
        // unknown length, or a start past the end
        assert!(credits_start_plausible(0, 5));
        assert!(!credits_start_plausible(dur, dur));
    }

    #[test]
    fn an_act_break_is_not_taken_for_the_credits() {
        let dur = 1_338_048;
        let scan = TailScan {
            black: vec![],
            silence: vec![(939_000, 941_232)],
        };
        assert_eq!(pick_credits(dur, None, &scan), None);
        // the later credits silence still wins over it
        let scan = TailScan {
            black: vec![(1_000_000, 1_000_900)],
            silence: vec![(939_000, 941_232), (1_300_000, 1_302_000)],
        };
        assert_eq!(pick_credits(dur, None, &scan), Some((1_302_000, "silence")));
        // shared audio that starts mid-episode is not the credits either
        assert_eq!(
            pick_credits(dur, Some((941_232, 1_330_000)), &TailScan::default()),
            None
        );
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
    }

    // ---- sampling a film's last minutes ---------------------------------------------------

    /// A film whose picture is black during `black` (ms), seen through a seek that lands on the
    /// keyframe two seconds at or before the time asked for.
    fn timeline(
        black: Vec<(i64, i64)>,
        calls: std::sync::Arc<std::sync::Mutex<Vec<i64>>>,
    ) -> impl FnMut(i64) -> std::future::Ready<Result<Option<Frame>>> {
        move |t| {
            calls.lock().unwrap().push(t);
            let at = t - t % 2_000;
            std::future::ready(Ok(Some(Frame {
                at_ms: at,
                black: black.iter().any(|(s, e)| at >= *s && at < *e),
            })))
        }
    }

    async fn scan(dur: i64, black: Vec<(i64, i64)>) -> FilmScan {
        let calls = Default::default();
        scan_film_credits(dur, FILM_TAIL_WINDOW_MS as i64, timeline(black, calls))
            .await
            .unwrap()
    }

    const FILM: i64 = 6_000_000;

    #[tokio::test]
    async fn sampling_finds_credits_on_black_with_a_few_dozen_frames() {
        let r = scan(FILM, vec![(5_450_000, 6_000_000)]).await;
        let at = r.credits_ms.unwrap();
        assert!((5_448_000..=5_452_000).contains(&at), "{at}");
        // 110 s of frames at one in five seconds, not a ten minute decode
        assert!(r.samples <= 125, "{}", r.samples);
        assert!(r.samples >= 100, "{}", r.samples);
    }

    #[tokio::test]
    async fn a_film_without_black_credits_costs_three_frames() {
        let r = scan(FILM, vec![]).await;
        assert_eq!(
            r,
            FilmScan {
                credits_ms: None,
                samples: 3
            }
        );
        // black that stopped over 90 s before the end (a logo follows): still three
        let r = scan(FILM, vec![(5_700_000, 5_895_000)]).await;
        assert_eq!(
            r,
            FilmScan {
                credits_ms: None,
                samples: 3
            }
        );
    }

    #[tokio::test]
    async fn only_when_sure() {
        // a minute is needed: 40 s of black near the end is not credits
        assert_eq!(
            scan(FILM, vec![(5_950_000, 5_990_000)]).await.credits_ms,
            None
        );
        // black that began before the window: the start is not known
        assert_eq!(
            scan(FILM, vec![(5_300_000, 6_000_000)]).await.credits_ms,
            None
        );
        // black all through (a broken file) is bounded, and gives nothing
        let r = scan(FILM, vec![(0, 6_000_000)]).await;
        assert_eq!(r.credits_ms, None);
        assert!(r.samples <= MAX_SAMPLES);
    }

    #[tokio::test]
    async fn the_last_black_block_counts_and_one_odd_frame_does_not_break_it() {
        // credits black, a stinger on screen for 30 s, then black again to the end
        let r = scan(FILM, vec![(5_450_000, 5_700_000), (5_730_000, 6_000_000)]).await;
        let at = r.credits_ms.unwrap();
        assert!((5_728_000..=5_732_000).contains(&at), "{at}");
        // black with a text-heavy frame in the middle (one sample not black)
        let r = scan(FILM, vec![(5_450_000, 5_801_000), (5_807_000, 6_000_000)]).await;
        let at = r.credits_ms.unwrap();
        assert!((5_448_000..=5_452_000).contains(&at), "{at}");
    }

    #[tokio::test]
    async fn short_files_chapters_and_errors() {
        // a short file is not looked at
        assert_eq!(
            scan(100_000, vec![(0, 100_000)]).await,
            FilmScan {
                credits_ms: None,
                samples: 0
            }
        );
        // a chapter named credits is taken without decoding anything
        let r = film_credits_start(FILM, Some(5_400_000), |_| async {
            panic!("a frame was read although a chapter had the answer");
            #[allow(unreachable_code)]
            Ok(None)
        })
        .await
        .unwrap();
        assert_eq!(r, (Some(5_400_000), "chapters", 0));
        // otherwise the frames decide
        let calls = Default::default();
        let r = film_credits_start(FILM, None, timeline(vec![(5_450_000, 6_000_000)], calls))
            .await
            .unwrap();
        assert_eq!(r.1, "black");
        assert!(r.0.is_some());
        // an error on any frame is the scan's error
        let e = scan_film_credits(FILM, FILM_TAIL_WINDOW_MS as i64, |_| async {
            Err::<Option<Frame>, _>(anyhow::anyhow!("source timed out"))
        })
        .await
        .unwrap_err();
        assert!(e.to_string().contains("timed out"));
        // a seek past the end of the file gives no frame: not black
        let r = scan_film_credits(FILM, FILM_TAIL_WINDOW_MS as i64, |_| async { Ok(None) })
            .await
            .unwrap();
        assert_eq!(r.credits_ms, None);
    }

    #[test]
    fn reads_a_frame_from_the_log() {
        let black = "[Parsed_showinfo_1 @ 0x1] n:   0 pts:  120000 pts_time:120   duration:1 fmt:yuv420p\n[Parsed_blackframe_2 @ 0x2] frame:0 pblack:100 pts:120000 t:120.000000 type:I last_keyframe:0\n";
        assert_eq!(
            parse_frame(black),
            Some(Frame {
                at_ms: 120_000,
                black: true
            })
        );
        let before = "[Parsed_showinfo_1 @ 0x1] n:   0 pts: -2000 pts_time:-2 duration:1\n";
        assert_eq!(
            parse_frame(before),
            Some(Frame {
                at_ms: -2_000,
                black: false
            })
        );
        let colour = "[Parsed_showinfo_1 @ 0x1] n:   0 pts: 5 pts_time:0.5 duration:1\n";
        assert_eq!(
            parse_frame(colour),
            Some(Frame {
                at_ms: 500,
                black: false
            })
        );
        assert_eq!(
            parse_frame("Output file is empty, nothing was encoded"),
            None
        );
    }

    /// A clip that is a picture for `picture` seconds, then black for `black` seconds.
    async fn film_clip(dir: &std::path::Path, picture: u32, black: u32, name: &str) -> String {
        let path = dir.join(name);
        let mut args: Vec<String> = ["-loglevel", "error", "-f", "lavfi", "-i"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        args.push(format!("testsrc2=size=160x90:rate=10:duration={picture}"));
        if black > 0 {
            args.extend(["-f".into(), "lavfi".into(), "-i".into()]);
            args.push(format!("color=black:size=160x90:rate=10:duration={black}"));
            args.extend(["-filter_complex".into(), "concat=n=2:v=1:a=0".into()]);
        }
        args.extend(
            ["-c:v", "libx264", "-g", "20", "-pix_fmt", "yuv420p", "-y"]
                .iter()
                .map(|s| s.to_string()),
        );
        args.push(path.to_string_lossy().into_owned());
        ffmpeg::run("ffmpeg", &args, Duration::from_secs(120), 0)
            .await
            .unwrap();
        path.to_string_lossy().into_owned()
    }

    #[tokio::test]
    async fn samples_real_frames_of_generated_clips() {
        if !ffmpeg::available("ffmpeg").await {
            eprintln!("SKIP: no ffmpeg");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        // a picture for 120 s, then 90 s of black: credits start at 120 s
        let black = film_clip(dir.path(), 120, 90, "black.mkv").await;
        let f = sample_frame("ffmpeg", &black, 60_000)
            .await
            .unwrap()
            .unwrap();
        assert!(!f.black && (58_000..=60_000).contains(&f.at_ms), "{f:?}");
        let f = sample_frame("ffmpeg", &black, 150_000)
            .await
            .unwrap()
            .unwrap();
        assert!(f.black && f.at_ms >= 120_000, "{f:?}");
        let r = scan_film_credits(210_000, 150_000, |t| {
            let black = black.clone();
            async move { sample_frame("ffmpeg", &black, t).await }
        })
        .await
        .unwrap();
        let at = r.credits_ms.expect("credits on black");
        assert!((118_000..=122_000).contains(&at), "{at}");
        assert!(r.samples < 40, "{}", r.samples);
        // a clip that stays a picture to the end: three frames, nothing found
        let colour = film_clip(dir.path(), 210, 0, "colour.mkv").await;
        let r = scan_film_credits(210_000, 150_000, |t| {
            let colour = colour.clone();
            async move { sample_frame("ffmpeg", &colour, t).await }
        })
        .await
        .unwrap();
        assert_eq!(
            r,
            FilmScan {
                credits_ms: None,
                samples: 3
            }
        );
        // a file that is not there is an error, not "no credits"
        let e = sample_frame("ffmpeg", "/nonexistent/film.mkv", 1_000).await;
        assert!(e.is_err());
        // a short clip: not looked at
        let short = film_clip(dir.path(), 20, 10, "short.mkv").await;
        let r = scan_film_credits(30_000, 150_000, |t| {
            let short = short.clone();
            async move { sample_frame("ffmpeg", &short, t).await }
        })
        .await
        .unwrap();
        assert_eq!(r.samples, 0);
    }
}
