//! Audio extraction in chunks and stitching the transcribed segments back together with the
//! right offsets.

use crate::stt::Segment;
use crate::vtt::Cue;

/// Length of the chunk that starts at `start` seconds: short at first so subtitles appear
/// quickly, longer later (fewer requests). Depends only on `start`, so a restart resumes cleanly.
pub fn chunk_len(start: f64) -> f64 {
    if start < 60.0 {
        60.0
    } else if start < 180.0 {
        120.0
    } else {
        300.0
    }
}

/// The `(start, len)` of every chunk of a file of `total` seconds.
pub fn plan_chunks(total: f64) -> Vec<(f64, f64)> {
    let mut out = vec![];
    let mut at = 0.0;
    while at < total - 0.05 {
        let len = chunk_len(at).min(total - at);
        out.push((at, len));
        at += chunk_len(at);
    }
    out
}

/// `ffmpeg` arguments for one chunk: mono 16 kHz 16-bit WAV of audio stream `stream`.
pub fn ffmpeg_args(url: &str, stream: Option<i32>, start: f64, len: f64, out: &str) -> Vec<String> {
    let mut a: Vec<String> = ["-nostdin", "-v", "error", "-y", "-ss"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    a.push(format!("{start:.3}"));
    a.extend([
        "-t".to_string(),
        format!("{len:.3}"),
        "-i".into(),
        url.into(),
        "-vn".into(),
        "-sn".into(),
        "-dn".into(),
    ]);
    a.extend([
        "-map".to_string(),
        stream
            .map(|s| format!("0:{s}"))
            .unwrap_or_else(|| "0:a:0".into()),
    ]);
    a.extend(
        [
            "-ac",
            "1",
            "-ar",
            "16000",
            "-c:a",
            "pcm_s16le",
            "-f",
            "wav",
            out,
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    a
}

/// Whether a 16-bit PCM WAV has no audible signal (whisper invents text for silence).
pub fn is_silent(wav: &[u8]) -> bool {
    let pcm = wav.get(44..).unwrap_or(&[]);
    let loudest = pcm
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs())
        .max()
        .unwrap_or(0);
    loudest < 120
}

/// Seconds of audio in a WAV written by [`ffmpeg_args`] (16 kHz mono s16).
pub fn wav_seconds(wav: &[u8]) -> f64 {
    wav.len().saturating_sub(44) as f64 / 32_000.0
}

/// Placeholders whisper.cpp prints for nothing-to-transcribe.
fn is_noise(t: &str) -> bool {
    let l = t.trim().to_ascii_lowercase();
    l.is_empty()
        || matches!(
            l.as_str(),
            "[blank_audio]" | "[silence]" | "(silence)" | "[ silence ]" | "[no speech]"
        )
}

/// Cues for the segments of the chunk that starts at `offset` seconds, clamped to the chunk
/// (`chunk_end` seconds) and with empty/noise segments dropped.
pub fn stitch(offset: f64, chunk_end: f64, segs: &[Segment]) -> Vec<Cue> {
    let mut out: Vec<Cue> = vec![];
    for s in segs {
        if is_noise(&s.text) {
            continue;
        }
        let start = ((offset + s.start.max(0.0)) * 1000.0).round() as i64;
        let mut end = ((offset + s.end.max(s.start)) * 1000.0).round() as i64;
        end = end
            .min((chunk_end * 1000.0).round() as i64)
            .max(start + 400);
        out.push(Cue {
            start_ms: start,
            end_ms: end,
            text: s.text.trim().to_owned(),
        });
    }
    out
}

/// Append `new` to `all`: later cues never start before earlier ones end, and a segment
/// repeated many times in a row (a looping model) is dropped.
pub fn append(all: &mut Vec<Cue>, new: Vec<Cue>) {
    for mut c in new {
        if let Some(prev) = all.last_mut() {
            if c.start_ms < prev.end_ms {
                prev.end_ms = c.start_ms.max(prev.start_ms + 200);
                if c.start_ms < prev.end_ms {
                    c.start_ms = prev.end_ms;
                }
            }
            let run = all
                .iter()
                .rev()
                .take(3)
                .filter(|p| p.text == c.text)
                .count();
            if run >= 3 {
                continue;
            }
        }
        if c.end_ms <= c.start_ms {
            c.end_ms = c.start_ms + 400;
        }
        all.push(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(a: f64, b: f64, t: &str) -> Segment {
        Segment {
            start: a,
            end: b,
            text: t.into(),
        }
    }

    #[test]
    fn chunks_start_short_and_cover_the_file() {
        let p = plan_chunks(1000.0);
        assert_eq!(p[0], (0.0, 60.0));
        assert_eq!(p[1], (60.0, 120.0));
        assert_eq!(p[2], (180.0, 300.0));
        let covered: f64 = p.iter().map(|c| c.1).sum();
        assert!((covered - 1000.0).abs() < 1e-6);
        assert_eq!(p.last().unwrap().0 + p.last().unwrap().1, 1000.0);
        assert!(plan_chunks(0.0).is_empty());
        assert_eq!(plan_chunks(10.0), vec![(0.0, 10.0)]);
    }

    #[test]
    fn stitch_applies_offsets_and_clamps() {
        let cues = stitch(
            60.0,
            180.0,
            &[
                seg(0.5, 2.0, " Hi "),
                seg(3.0, 3.0, "[BLANK_AUDIO]"),
                seg(118.0, 125.0, "late"),
            ],
        );
        assert_eq!(cues.len(), 2);
        assert_eq!(
            (cues[0].start_ms, cues[0].end_ms, cues[0].text.as_str()),
            (60_500, 62_000, "Hi")
        );
        assert_eq!(
            (cues[1].start_ms, cues[1].end_ms),
            (178_000, 180_000),
            "clamped to the chunk end"
        );
    }

    #[test]
    fn append_keeps_order_and_drops_loops() {
        let mut all = vec![];
        append(
            &mut all,
            vec![Cue {
                start_ms: 0,
                end_ms: 5000,
                text: "a".into(),
            }],
        );
        append(
            &mut all,
            vec![Cue {
                start_ms: 4000,
                end_ms: 6000,
                text: "b".into(),
            }],
        );
        assert_eq!((all[0].end_ms, all[1].start_ms), (4000, 4000));
        let mut looped = vec![];
        for i in 0..8 {
            append(
                &mut looped,
                vec![Cue {
                    start_ms: i * 1000,
                    end_ms: i * 1000 + 900,
                    text: "Thank you.".into(),
                }],
            );
        }
        assert!(looped.len() <= 4, "{}", looped.len());
    }

    #[test]
    fn ffmpeg_arguments() {
        let a = ffmpeg_args(
            "http://127.0.0.1:1/stream/s/p.mkv",
            Some(2),
            60.0,
            120.0,
            "/t/c.wav",
        );
        let j = a.join(" ");
        assert!(j.contains("-ss 60.000 -t 120.000 -i http://127.0.0.1:1/stream/s/p.mkv"));
        assert!(j.contains("-map 0:2 -ac 1 -ar 16000 -c:a pcm_s16le -f wav /t/c.wav"));
    }

    #[test]
    fn silence_detection() {
        let mut wav = vec![0u8; 44];
        wav.extend(std::iter::repeat_n(0u8, 32_000));
        assert!(is_silent(&wav));
        wav[100] = 0xFF;
        wav[101] = 0x3F;
        assert!(!is_silent(&wav));
        assert!((wav_seconds(&wav) - 1.0).abs() < 1e-6);
    }
}
