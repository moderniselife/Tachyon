//! A simple "who is speaking" for voice cloning: no models, just the pitch of each stretch of
//! speech. The voice is placed in one of two bands, low (below about 165 Hz: most men) or high
//! (most women and children), and each band becomes one speaker cluster with one cloned voice.
//!
//! This is deliberately crude. Two men are one cluster; a deep-voiced woman may land in the
//! low band. The band is decided per line from fixed thresholds, so it stays the same however
//! the film is walked (from the start, from a seek, or ahead of time) and nothing has to be
//! learned across chunks. A real embedding-based diarisation could replace [`label`] later
//! without touching anything else.

use super::mixer::wav;

/// Rate of the speech-to-text audio (see `transcribe::ffmpeg_args`).
pub const STT_RATE: u32 = 16_000;
/// The pitch (Hz) that splits the low band from the high band.
pub const SPLIT_HZ: f64 = 165.0;
/// A cluster: `0` low, `1` high.
pub const CLUSTERS: u8 = 2;

/// 16-bit samples of a mono PCM WAV file, and its sample rate. None when it is not one.
pub fn read_wav(b: &[u8]) -> Option<(Vec<i16>, u32)> {
    if b.len() < 44 || &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12;
    let mut rate = None;
    while pos + 8 <= b.len() {
        let id = &b[pos..pos + 4];
        let len = u32::from_le_bytes(b[pos + 4..pos + 8].try_into().ok()?) as usize;
        let body = pos + 8;
        if id == b"fmt " && body + 16 <= b.len() {
            let ch = u16::from_le_bytes(b[body + 2..body + 4].try_into().ok()?);
            let bits = u16::from_le_bytes(b[body + 14..body + 16].try_into().ok()?);
            if ch != 1 || bits != 16 {
                return None;
            }
            rate = Some(u32::from_le_bytes(b[body + 4..body + 8].try_into().ok()?));
        } else if id == b"data" {
            let end = (body + len).min(b.len());
            let s = b[body..end]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| i16::from_le_bytes(*c))
                .collect();
            return Some((s, rate?));
        }
        pos = body + len + (len & 1);
    }
    None
}

/// The pitch of `s` in Hz: the median over the voiced frames, or None when there is no voice
/// (silence, noise, music without a clear pitch). Autocorrelation over 40 ms frames.
pub fn median_pitch(s: &[i16], rate: u32) -> Option<f64> {
    let frame = (rate as usize * 40) / 1000;
    let hop = frame / 2;
    let (min_lag, max_lag) = (rate as usize / 400, rate as usize / 70);
    if s.len() < frame + max_lag {
        return None;
    }
    let mut pitches = vec![];
    let mut at = 0;
    while at + frame + max_lag <= s.len() {
        let f: Vec<f64> = s[at..at + frame + max_lag]
            .iter()
            .map(|x| *x as f64)
            .collect();
        at += hop;
        let e0: f64 = f[..frame].iter().map(|x| x * x).sum();
        // quiet frames carry no voice
        if (e0 / frame as f64).sqrt() < 300.0 {
            continue;
        }
        let mut best = (0.0f64, 0usize);
        for lag in min_lag..=max_lag {
            let mut c = 0.0;
            let mut e1 = 0.0;
            for i in 0..frame {
                c += f[i] * f[i + lag];
                e1 += f[i + lag] * f[i + lag];
            }
            let norm = c / (e0 * e1).sqrt().max(1.0);
            // prefer the shortest lag that is nearly as good: avoids octave errors
            if norm > best.0 + 0.02 {
                best = (norm, lag);
            }
        }
        if best.0 >= 0.5 && best.1 > 0 {
            pitches.push(rate as f64 / best.1 as f64);
        }
    }
    if pitches.len() < 3 {
        return None;
    }
    pitches.sort_by(f64::total_cmp);
    Some(pitches[pitches.len() / 2])
}

/// The cluster of a stretch of speech: 0 (low) or 1 (high); None when no pitch was found.
pub fn label(s: &[i16], rate: u32) -> Option<u8> {
    median_pitch(s, rate).map(|hz| u8::from(hz >= SPLIT_HZ))
}

/// The samples of `s` between `start` and `end` seconds.
pub fn slice(s: &[i16], rate: u32, start: f64, end: f64) -> &[i16] {
    let a = ((start.max(0.0) * rate as f64) as usize).min(s.len());
    let b = ((end.max(0.0) * rate as f64) as usize).clamp(a, s.len());
    &s[a..b]
}

/// A 16 kHz mono WAV file around `s`.
pub fn wav16k(s: &[i16]) -> Vec<u8> {
    // `mixer::wav` writes the dub cache's rate; patch the header to this one
    let pcm: Vec<u8> = s.iter().flat_map(|x| x.to_le_bytes()).collect();
    let mut w = wav(&pcm);
    w[24..28].copy_from_slice(&STT_RATE.to_le_bytes());
    w[28..32].copy_from_slice(&(STT_RATE * 2).to_le_bytes());
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A voice-like tone: a fundamental with harmonics.
    fn voice(hz: f64, secs: f64) -> Vec<i16> {
        (0..(secs * STT_RATE as f64) as usize)
            .map(|i| {
                let t = i as f64 / STT_RATE as f64;
                let v: f64 = (1..=5)
                    .map(|h| (2.0 * std::f64::consts::PI * hz * h as f64 * t).sin() / h as f64)
                    .sum();
                (v * 6000.0) as i16
            })
            .collect()
    }

    #[test]
    fn low_and_high_voices_land_in_different_clusters() {
        let low = median_pitch(&voice(110.0, 1.5), STT_RATE).unwrap();
        let high = median_pitch(&voice(230.0, 1.5), STT_RATE).unwrap();
        assert!((low - 110.0).abs() < 8.0, "{low}");
        assert!((high - 230.0).abs() < 12.0, "{high}");
        assert_eq!(label(&voice(110.0, 1.5), STT_RATE), Some(0));
        assert_eq!(label(&voice(230.0, 1.5), STT_RATE), Some(1));
    }

    #[test]
    fn silence_and_noise_have_no_speaker() {
        assert_eq!(label(&vec![0i16; 32_000], STT_RATE), None);
        // too short to measure
        assert_eq!(label(&voice(120.0, 0.05), STT_RATE), None);
        let mut x = 0x2545_f491u32;
        let noise: Vec<i16> = (0..32_000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                ((x >> 16) as i16) / 3
            })
            .collect();
        assert_eq!(label(&noise, STT_RATE), None);
    }

    #[test]
    fn wav_files_round_trip_and_slice() {
        let s = voice(120.0, 1.0);
        let w = wav16k(&s);
        let (back, rate) = read_wav(&w).unwrap();
        assert_eq!((back.len(), rate), (s.len(), STT_RATE));
        assert_eq!(back, s);
        assert_eq!(slice(&back, rate, 0.25, 0.5).len(), 4000);
        assert!(slice(&back, rate, 5.0, 6.0).is_empty());
        assert!(read_wav(b"not a wav file at all, but long enough to try reading it..").is_none());
    }
}
