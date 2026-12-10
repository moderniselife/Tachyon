//! Audio fingerprints and the search for the segment two episodes share (an intro, the credits
//! music).
//!
//! Two sources of fingerprints, matched by the same code:
//! - [`from_chromaprint`]: ffmpeg's `-f chromaprint -fp_format raw` output (one 32-bit value per
//!   ~124 ms).
//! - [`spectral`]: computed here from mono 8 kHz PCM, in the style of Haitsma and Kalker: the
//!   sign of the change over time of the energy difference between neighbouring bands, 32 bits
//!   per 64 ms frame. Used when ffmpeg has no chromaprint muxer.

use std::f32::consts::PI;
use std::time::Duration;

use anyhow::{anyhow, Result};

use crate::ffmpeg;

/// Sample rate the spectral fingerprint expects.
pub const SAMPLE_RATE: u32 = 8000;
const FRAME: usize = 1024;
/// Frames between the two energy snapshots a bit compares (a longer lag makes the bits depend
/// on larger changes, so they survive different noise and a different frame phase).
const LAG: usize = 4;
const HOP: usize = 512;

/// Chromaprint: 4096-sample frames, 1365-sample hop, at 11025 Hz.
const CHROMAPRINT_FRAME_MS: f64 = 1365.0 / 11025.0 * 1000.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Fingerprint {
    pub frames: Vec<u32>,
    /// Time between two frames.
    pub frame_ms: f64,
}

impl Fingerprint {
    pub fn duration_ms(&self) -> f64 {
        self.frames.len() as f64 * self.frame_ms
    }
}

/// How to read a fingerprint: ffmpeg's chromaprint or the spectral one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Chromaprint,
    Spectral,
}

// ---- spectral fingerprint -----------------------------------------------------------------

/// In-place radix-2 FFT (`re.len()` a power of two).
fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * PI / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let nr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = nr;
            }
        }
        len <<= 1;
    }
}

/// 33 band edges (FFT bins), log spaced between 300 Hz and 3.3 kHz.
fn band_edges() -> [usize; 34] {
    let mut e = [0usize; 34];
    let (lo, hi) = (300.0f32, 3300.0f32);
    for (i, v) in e.iter_mut().enumerate() {
        let f = lo * (hi / lo).powf(i as f32 / 33.0);
        *v = ((f / SAMPLE_RATE as f32) * FRAME as f32).round() as usize;
    }
    // every band at least one bin wide
    for i in 1..e.len() {
        if e[i] <= e[i - 1] {
            e[i] = e[i - 1] + 1;
        }
    }
    e
}

/// The spectral fingerprint of mono 8 kHz audio.
pub fn spectral(pcm: &[f32]) -> Fingerprint {
    let frame_ms = HOP as f64 / SAMPLE_RATE as f64 * 1000.0;
    if pcm.len() < FRAME + HOP {
        return Fingerprint {
            frames: vec![],
            frame_ms,
        };
    }
    let window: Vec<f32> = (0..FRAME)
        .map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / (FRAME - 1) as f32).cos())
        .collect();
    let edges = band_edges();
    let mut history: Vec<[f32; 33]> = Vec::new();
    let mut frames = Vec::with_capacity(pcm.len() / HOP);
    let (mut re, mut im) = (vec![0f32; FRAME], vec![0f32; FRAME]);
    let mut pos = 0;
    while pos + FRAME <= pcm.len() {
        for i in 0..FRAME {
            re[i] = pcm[pos + i] * window[i];
            im[i] = 0.0;
        }
        fft(&mut re, &mut im);
        let mut e = [0f32; 33];
        for b in 0..33 {
            let mut s = 0.0;
            for k in edges[b]..edges[b + 1] {
                s += re[k] * re[k] + im[k] * im[k];
            }
            // log energy: loudness changes (a different mix) move all bands alike and cancel out
            e[b] = (s / (edges[b + 1] - edges[b]) as f32 + 1e-9).ln();
        }
        if history.len() >= LAG {
            let p = history[history.len() - LAG];
            let mut bits = 0u32;
            for m in 0..32 {
                if (e[m] - e[m + 1]) - (p[m] - p[m + 1]) > 0.0 {
                    bits |= 1 << m;
                }
            }
            frames.push(bits);
        }
        history.push(e);
        if history.len() > LAG {
            history.remove(0);
        }
        pos += HOP;
    }
    Fingerprint { frames, frame_ms }
}

/// Little-endian `f32` samples as ffmpeg writes with `-f f32le`.
pub fn pcm_from_f32le(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

/// Raw chromaprint output: 32-bit values.
pub fn from_chromaprint(bytes: &[u8]) -> Fingerprint {
    Fingerprint {
        frames: bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect(),
        frame_ms: CHROMAPRINT_FRAME_MS,
    }
}

// ---- reading audio with ffmpeg ------------------------------------------------------------

fn seek_args(input: &str, start_ms: u64, len_ms: u64) -> Vec<String> {
    let mut a: Vec<String> = vec![
        "-loglevel".into(),
        "error".into(),
        "-threads".into(),
        "1".into(),
    ];
    if start_ms > 0 {
        a.extend(["-ss".into(), format!("{:.3}", start_ms as f64 / 1000.0)]);
    }
    a.extend([
        "-t".into(),
        format!("{:.3}", len_ms as f64 / 1000.0),
        "-i".into(),
        input.into(),
        "-vn".into(),
        "-sn".into(),
        "-dn".into(),
        "-ac".into(),
        "1".into(),
    ]);
    a
}

/// Fingerprint `len_ms` of the audio of `input` from `start_ms`.
pub async fn fingerprint(
    ffmpeg_bin: &str,
    input: &str,
    start_ms: u64,
    len_ms: u64,
    method: Method,
) -> Result<Fingerprint> {
    let mut args = seek_args(input, start_ms, len_ms);
    let timeout = Duration::from_secs(900);
    match method {
        Method::Spectral => {
            args.extend([
                "-ar".into(),
                SAMPLE_RATE.to_string(),
                "-f".into(),
                "f32le".into(),
                "-".into(),
            ]);
            let out = ffmpeg::run(
                ffmpeg_bin,
                &args,
                timeout,
                (SAMPLE_RATE as usize * 4) * (len_ms as usize / 1000 + 5),
            )
            .await?;
            let fp = spectral(&pcm_from_f32le(&out.stdout));
            if fp.frames.is_empty() {
                return Err(anyhow!("no audio"));
            }
            Ok(fp)
        }
        Method::Chromaprint => {
            args.extend([
                "-f".into(),
                "chromaprint".into(),
                "-fp_format".into(),
                "raw".into(),
                "-".into(),
            ]);
            let out = ffmpeg::run(ffmpeg_bin, &args, timeout, 4 << 20).await?;
            let fp = from_chromaprint(&out.stdout);
            if fp.frames.is_empty() {
                return Err(anyhow!("no audio"));
            }
            Ok(fp)
        }
    }
}

// ---- matching -----------------------------------------------------------------------------

/// How strict the search is.
#[derive(Debug, Clone, Copy)]
pub struct MatchParams {
    /// A frame pair matches when at most this many of its 32 bits differ.
    pub max_bit_errors: u32,
    /// Shortest shared segment worth reporting.
    pub min_len_ms: f64,
    /// A run survives gaps of unmatched frames up to this long.
    pub max_gap_ms: f64,
    /// Furthest the shared segment may sit at a different time in the two recordings.
    pub max_shift_ms: f64,
}

impl MatchParams {
    pub fn for_method(m: Method) -> Self {
        match m {
            Method::Spectral => Self {
                max_bit_errors: 8,
                min_len_ms: 12_000.0,
                max_gap_ms: 2_500.0,
                max_shift_ms: 240_000.0,
            },
            // chromaprint values change less from frame to frame, so identical audio differs in few bits
            Method::Chromaprint => Self {
                max_bit_errors: 9,
                min_len_ms: 12_000.0,
                max_gap_ms: 2_500.0,
                max_shift_ms: 240_000.0,
            },
        }
    }
}

/// The same audio at `a_*` in the first recording and `b_*` in the second (milliseconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub a_start_ms: f64,
    pub a_end_ms: f64,
    pub b_start_ms: f64,
    pub b_end_ms: f64,
}

impl Segment {
    pub fn len_ms(&self) -> f64 {
        self.a_end_ms - self.a_start_ms
    }
}

/// The longest run of matching frames at the best time offset between `a` and `b`.
pub fn common_segment(a: &Fingerprint, b: &Fingerprint, p: MatchParams) -> Option<Segment> {
    if a.frames.is_empty() || b.frames.is_empty() || (a.frame_ms - b.frame_ms).abs() > 1e-6 {
        return None;
    }
    let fm = a.frame_ms;
    let max_shift = (p.max_shift_ms / fm) as isize;
    let min_frames = (p.min_len_ms / fm) as usize;
    let good = |x: u32, y: u32| (x ^ y).count_ones() <= p.max_bit_errors;
    // Offset d: a[i] lines up with b[i + d]. Score = matching frames.
    let (mut best_d, mut best) = (0isize, 0usize);
    for d in
        -max_shift.min(a.frames.len() as isize - 1)..=max_shift.min(b.frames.len() as isize - 1)
    {
        let i0 = (-d).max(0) as usize;
        let i1 = (a.frames.len() as isize).min(b.frames.len() as isize - d) as usize;
        if i1 <= i0 + min_frames {
            continue;
        }
        let score = (i0..i1)
            .filter(|&i| good(a.frames[i], b.frames[(i as isize + d) as usize]))
            .count();
        if score > best {
            best = score;
            best_d = d;
        }
    }
    if best < min_frames / 2 {
        return None;
    }
    // Longest run at the best offset, bridging short gaps.
    let i0 = (-best_d).max(0) as usize;
    let i1 = (a.frames.len() as isize).min(b.frames.len() as isize - best_d) as usize;
    let max_gap = (p.max_gap_ms / fm).ceil() as usize;
    let (mut run_start, mut last_good): (Option<usize>, usize) = (None, 0);
    let mut best_run: Option<(usize, usize)> = None;
    let close = |s: usize, e: usize, best_run: &mut Option<(usize, usize)>| {
        if best_run.is_none_or(|(bs, be)| e - s > be - bs) {
            *best_run = Some((s, e));
        }
    };
    for i in i0..i1 {
        if good(a.frames[i], b.frames[(i as isize + best_d) as usize]) {
            if run_start.is_none() {
                run_start = Some(i);
            }
            last_good = i;
        } else if let Some(s) = run_start {
            if i - last_good > max_gap {
                close(s, last_good + 1, &mut best_run);
                run_start = None;
            }
        }
    }
    if let Some(s) = run_start {
        close(s, last_good + 1, &mut best_run);
    }
    let (s, e) = best_run?;
    // Bridging gaps can pick up a stray matching frame in the noise next to the segment: pull
    // each end in to where matching frames are dense.
    let flags: Vec<bool> = (s..e)
        .map(|i| good(a.frames[i], b.frames[(i as isize + best_d) as usize]))
        .collect();
    let dense = |from: usize, w: usize| {
        flags[from..(from + w).min(flags.len())]
            .iter()
            .filter(|g| **g)
            .count()
            * 10
            >= w * 6
    };
    let w = 16.min(flags.len());
    let lo = (0..flags.len()).find(|&i| dense(i, w))?;
    let hi = (lo..flags.len())
        .rev()
        .find(|&i| i + 1 >= w && dense(i + 1 - w, w))?
        + 1;
    let (s, e) = (s + lo, s + hi);
    if e <= s || ((e - s) as f64) * fm < p.min_len_ms {
        return None;
    }
    let off = best_d as f64 * fm;
    Some(Segment {
        a_start_ms: s as f64 * fm,
        a_end_ms: e as f64 * fm,
        b_start_ms: s as f64 * fm + off,
        b_end_ms: e as f64 * fm + off,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deterministic noise (xorshift), uniform in -1..1.
    pub(crate) struct Noise(u64);
    impl Noise {
        pub fn new(seed: u64) -> Self {
            Self(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1)
        }
        pub fn next(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            ((self.0 >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0) as f32
        }
    }

    /// A busy jingle: four chords a second of six pseudo-random tones with a decaying
    /// envelope (steady or sparse tones carry almost no fingerprint information).
    pub(crate) fn jingle(seconds: usize) -> Vec<f32> {
        let mut s = 0x1234_5678_9abc_def0u64;
        // the part of the jingle that is not pitched: shared percussion-like noise
        let mut bed = Noise::new(999);
        let mut out = Vec::new();
        for _ in 0..seconds * 4 {
            let mut freqs = [0f32; 6];
            for f in freqs.iter_mut() {
                s ^= s << 13;
                s ^= s >> 7;
                s ^= s << 17;
                *f = 250.0 + (s % 2900) as f32;
            }
            for i in 0..SAMPLE_RATE as usize / 4 {
                let t = i as f32 / SAMPLE_RATE as f32;
                let env = (-t * 6.0).exp();
                out.push(
                    env * (freqs
                        .iter()
                        .map(|f| 0.12 * (2.0 * PI * f * t).sin())
                        .sum::<f32>()
                        + 0.15 * bed.next()),
                );
            }
        }
        out
    }

    /// Noise, then the jingle (over noise), then noise: `pre` and `post` seconds of noise.
    pub(crate) fn episode(seed: u64, pre: usize, jingle_secs: usize, post: usize) -> Vec<f32> {
        let mut n = Noise::new(seed);
        let mut out: Vec<f32> = (0..pre * SAMPLE_RATE as usize)
            .map(|_| 0.25 * n.next())
            .collect();
        out.extend(jingle(jingle_secs).into_iter().map(|s| s + 0.03 * n.next()));
        out.extend((0..post * SAMPLE_RATE as usize).map(|_| 0.25 * n.next()));
        out
    }

    /// Other music (random chords differing per episode) instead of white noise, which has a
    /// constant spectrum and so fingerprints alike in every episode.
    pub(crate) fn episode_music(
        seed: u64,
        pre: usize,
        jingle_secs: usize,
        post: usize,
    ) -> Vec<f32> {
        let mut s = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
        let mut chords = |secs: usize| {
            let mut out = Vec::new();
            for _ in 0..secs * 2 {
                let mut freqs = [0f32; 4];
                for f in freqs.iter_mut() {
                    s ^= s << 13;
                    s ^= s >> 7;
                    s ^= s << 17;
                    *f = 200.0 + (s % 1800) as f32;
                }
                for i in 0..SAMPLE_RATE as usize / 2 {
                    let t = i as f32 / SAMPLE_RATE as f32;
                    out.push(
                        freqs
                            .iter()
                            .map(|f| 0.08 * (2.0 * PI * f * t).sin())
                            .sum::<f32>(),
                    );
                }
            }
            out
        };
        let mut out = chords(pre);
        let mut n = Noise::new(seed + 50);
        out.extend(jingle(jingle_secs).into_iter().map(|x| x + 0.02 * n.next()));
        out.extend(chords(post));
        out
    }

    #[test]
    fn fft_finds_a_tone() {
        let n = 1024;
        let mut re: Vec<f32> = (0..n)
            .map(|i| (2.0 * PI * 1000.0 * i as f32 / SAMPLE_RATE as f32).sin())
            .collect();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        let peak = (1..n / 2)
            .max_by(|&a, &b| {
                (re[a] * re[a] + im[a] * im[a]).total_cmp(&(re[b] * re[b] + im[b] * im[b]))
            })
            .unwrap();
        assert_eq!(peak, 128, "1000 Hz at 8 kHz in 1024 bins");
    }

    #[test]
    fn fingerprints_have_the_expected_rate() {
        let fp = spectral(&vec![0.0; SAMPLE_RATE as usize * 10]);
        assert!(
            (fp.duration_ms() - 10_000.0).abs() < 500.0,
            "{}",
            fp.duration_ms()
        );
        assert!(spectral(&[0.0; 100]).frames.is_empty());
    }

    #[test]
    fn finds_the_shared_jingle_in_noise() {
        // jingle at 7 s, 22 s and 2 s into three 90 s recordings
        let eps = [
            episode(1, 7, 20, 63),
            episode(2, 22, 20, 48),
            episode(3, 2, 20, 68),
        ];
        let fps: Vec<Fingerprint> = eps.iter().map(|e| spectral(e)).collect();
        let p = MatchParams::for_method(Method::Spectral);
        let seg = common_segment(&fps[0], &fps[1], p).expect("segment");
        assert!((seg.a_start_ms - 7_000.0).abs() < 1_500.0, "{seg:?}");
        assert!((seg.b_start_ms - 22_000.0).abs() < 1_500.0, "{seg:?}");
        assert!((seg.len_ms() - 20_000.0).abs() < 3_000.0, "{seg:?}");
        let seg = common_segment(&fps[1], &fps[2], p).expect("segment");
        assert!(
            (seg.a_start_ms - 22_000.0).abs() < 1_500.0
                && (seg.b_start_ms - 2_000.0).abs() < 1_500.0,
            "{seg:?}"
        );
    }

    #[test]
    fn unrelated_audio_has_no_common_segment() {
        let a = spectral(&episode(10, 90, 0, 0));
        let b = spectral(&episode(11, 90, 0, 0));
        assert_eq!(
            common_segment(&a, &b, MatchParams::for_method(Method::Spectral)),
            None
        );
        // different jingles
        let mut other = jingle(20);
        other.reverse();
        let mut n = Noise::new(5);
        let c: Vec<f32> = other.into_iter().map(|s| s + 0.08 * n.next()).collect();
        let d = episode(12, 5, 0, 5);
        let mut e = d.clone();
        e.extend(&c);
        assert_eq!(
            common_segment(
                &spectral(&e),
                &spectral(&episode(3, 5, 20, 20)),
                MatchParams::for_method(Method::Spectral)
            ),
            None
        );
    }

    #[test]
    fn survives_loudness_changes() {
        let a = episode(1, 10, 20, 30);
        let b: Vec<f32> = episode(2, 10, 20, 30)
            .into_iter()
            .map(|s| s * 0.4)
            .collect();
        let seg = common_segment(
            &spectral(&a),
            &spectral(&b),
            MatchParams::for_method(Method::Spectral),
        )
        .expect("segment");
        assert!((seg.a_start_ms - 10_000.0).abs() < 1_500.0, "{seg:?}");
    }

    #[test]
    fn chromaprint_bytes_parse() {
        let fp = from_chromaprint(&[1, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 9]);
        assert_eq!(fp.frames, [1, u32::MAX]);
        assert!((fp.frame_ms - 123.8).abs() < 0.1);
    }

    #[tokio::test]
    async fn ffmpeg_decoded_audio_matches_too() {
        // The same shared-jingle episodes, written as WAV and decoded by the production path.
        for method in [Method::Spectral, Method::Chromaprint] {
            if !ffmpeg::available("ffmpeg").await
                || (method == Method::Chromaprint && !ffmpeg::has_chromaprint("ffmpeg").await)
            {
                eprintln!("SKIP: ffmpeg (or its chromaprint muxer) missing for {method:?}");
                continue;
            }
            let dir = tempfile::tempdir().unwrap();
            let mut fps = Vec::new();
            for (seed, pre) in [(1u64, 8usize), (2, 25)] {
                let pcm = episode_music(seed, pre, 20, 60);
                let path = dir.path().join(format!("ep{seed}.raw"));
                let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
                std::fs::write(&path, bytes).unwrap();
                let wav = dir.path().join(format!("ep{seed}.wav"));
                let args: Vec<String> = [
                    "-loglevel",
                    "error",
                    "-f",
                    "f32le",
                    "-ar",
                    "8000",
                    "-ac",
                    "1",
                    "-i",
                    path.to_str().unwrap(),
                    "-y",
                    wav.to_str().unwrap(),
                ]
                .iter()
                .map(|s| s.to_string())
                .collect();
                ffmpeg::run("ffmpeg", &args, Duration::from_secs(30), 0)
                    .await
                    .unwrap();
                fps.push(
                    fingerprint("ffmpeg", wav.to_str().unwrap(), 0, 120_000, method)
                        .await
                        .unwrap(),
                );
            }
            let seg = common_segment(&fps[0], &fps[1], MatchParams::for_method(method))
                .unwrap_or_else(|| panic!("no segment with {method:?}"));
            assert!(
                (seg.a_start_ms - 8_000.0).abs() < 2_000.0,
                "{method:?} {seg:?}"
            );
            assert!(
                (seg.b_start_ms - 25_000.0).abs() < 2_000.0,
                "{method:?} {seg:?}"
            );
            assert!(seg.len_ms() > 14_000.0, "{method:?} {seg:?}");
        }
    }
}
