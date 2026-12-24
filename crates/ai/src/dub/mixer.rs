//! ffmpeg: audio out of the film for speech-to-text, speech decoded for mixing, and the mix of
//! speech and original sound encoded as AAC fMP4 segments on the dub's own grid.

use std::path::Path;
use std::time::Duration;

use bytes::Bytes;
use tachyon_playback::fmp4;

use super::plan::{Placed, RATE, SEG_SAMPLES, SEG_SECS};
use super::Mix;
use crate::error::{AiError, Result};

/// Sample rate speech is kept at in the cache (mono 16-bit WAV).
pub const TTS_RATE: u32 = 24_000;

fn ffmpeg_err(what: &str, stderr: &[u8]) -> AiError {
    let e = String::from_utf8_lossy(stderr);
    AiError::Other(format!(
        "ffmpeg could not {what}: {}",
        e.trim().lines().last().unwrap_or("")
    ))
}

/// Run ffmpeg with `args`, optionally feeding `stdin`; returns stdout.
pub async fn run(
    ffmpeg: &str,
    args: &[String],
    stdin: Option<Vec<u8>>,
    what: &str,
) -> Result<Vec<u8>> {
    use tokio::io::AsyncWriteExt;
    let mut cmd = tokio::process::Command::new(ffmpeg);
    cmd.args(args)
        .stdin(if stdin.is_some() {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|e| AiError::Other(format!("could not run ffmpeg: {e}")))?;
    if let (Some(data), Some(mut si)) = (stdin, child.stdin.take()) {
        tokio::spawn(async move {
            let _ = si.write_all(&data).await;
            let _ = si.shutdown().await;
        });
    }
    let out = tokio::time::timeout(Duration::from_secs(300), child.wait_with_output())
        .await
        .map_err(|_| AiError::Other(format!("ffmpeg timed out ({what})")))?
        .map_err(|e| AiError::Other(format!("could not run ffmpeg: {e}")))?;
    if !out.status.success() {
        return Err(ffmpeg_err(what, &out.stderr));
    }
    Ok(out.stdout)
}

/// Decode speech of any format to raw 16-bit mono samples at [`TTS_RATE`], with the silence at
/// both ends cut off (voices start late, which would put the line behind the picture).
pub fn decode_args() -> Vec<String> {
    let trim = "silenceremove=start_periods=1:start_threshold=-50dB";
    let af = format!("{trim},areverse,{trim},areverse");
    [
        "-nostdin",
        "-v",
        "error",
        "-i",
        "pipe:0",
        "-af",
        &af,
        "-ac",
        "1",
        "-ar",
        &TTS_RATE.to_string(),
        "-f",
        "s16le",
        "pipe:1",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// A mono 16-bit WAV file around `pcm` samples at [`TTS_RATE`].
pub fn wav(pcm: &[u8]) -> Vec<u8> {
    let mut h = Vec::with_capacity(44 + pcm.len());
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes());
    h.extend_from_slice(&TTS_RATE.to_le_bytes());
    h.extend_from_slice(&(TTS_RATE * 2).to_le_bytes());
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    h.extend_from_slice(pcm);
    h
}

/// Seconds of speech in a file written by [`wav`].
pub fn wav_secs(len_bytes: u64) -> f64 {
    len_bytes.saturating_sub(44) as f64 / (TTS_RATE as f64 * 2.0)
}

/// A speech line to mix: where the file is, where it goes on the timeline, how it is fitted.
#[derive(Debug, Clone, PartialEq)]
pub struct MixLine {
    pub file: String,
    pub start: f64,
    pub tempo: f64,
    pub len: f64,
    pub trim: Option<f64>,
}

impl MixLine {
    pub fn of(p: &Placed, dir: &Path) -> Self {
        Self {
            file: dir.join(&p.file).to_string_lossy().into_owned(),
            start: p.start,
            tempo: p.tempo,
            len: p.len,
            trim: p.trim,
        }
    }
}

/// What a run of segments is made from.
pub struct Run<'a> {
    pub ffmpeg: &'a str,
    /// The film (or any URL/path ffmpeg reads).
    pub url: &'a str,
    pub audio_stream: Option<i32>,
    pub mix: Mix,
    pub first_seg: usize,
    pub count: usize,
    pub lines: &'a [MixLine],
    /// A folder for the run's files; they are numbered from 0.
    pub out_dir: &'a Path,
}

fn secs(x: f64) -> String {
    format!("{x:.4}")
}

/// The ffmpeg arguments for a run: `count` consecutive segments starting at `first_seg`, mixed
/// as `mix`, written as `s_<k>.mp4` in `out_dir`. Speech lines are fitted (speed, cut), delayed
/// to their place in the window and mixed; the ducked mix puts the original sound under them
/// with a sidechain compressor; the original-only mix is the fallback for late segments.
pub fn run_args(r: &Run<'_>) -> Vec<String> {
    let t0 = r.first_seg as f64 * SEG_SECS;
    let win = r.count as f64 * SEG_SECS;
    let total = r.count * SEG_SAMPLES;
    let mut a: Vec<String> = ["-nostdin", "-v", "error", "-y"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let want_orig = matches!(r.mix, Mix::Duck | Mix::Original);
    if want_orig {
        a.extend([
            "-ss".into(),
            secs(t0),
            "-t".into(),
            secs(win),
            "-i".into(),
            r.url.into(),
        ]);
    }
    // speech lines that sound in the window, as inputs
    let mut chains = vec![];
    let mut labels = vec![];
    let mut n_in = usize::from(want_orig);
    if r.mix != Mix::Original {
        for l in r.lines {
            let rel = l.start - t0;
            if rel >= win || rel + l.len <= 0.0 {
                continue;
            }
            a.extend(["-i".into(), l.file.clone()]);
            let mut f = format!("[{n_in}:a]");
            if (l.tempo - 1.0).abs() > 0.005 {
                f += &format!("atempo={:.5},", l.tempo);
            }
            if let Some(t) = l.trim {
                f += &format!(
                    "atrim=end={},asetpts=PTS-STARTPTS,afade=t=out:st={}:d=0.06,",
                    secs(t),
                    secs((t - 0.06).max(0.0))
                );
            }
            let delay_ms = if rel > 0.0 {
                // the line starts inside the window
                (rel * 1000.0).round() as i64
            } else {
                // it started before the window: its first -rel seconds were in the last one
                f += &format!("atrim=start={},asetpts=PTS-STARTPTS,", secs(-rel));
                0
            };
            f += &format!("aresample={RATE},adelay={delay_ms}:all=1[c{n_in}]");
            labels.push(format!("[c{n_in}]"));
            chains.push(f);
            n_in += 1;
        }
    }
    let mut g = chains;
    let stereo = format!("aresample={RATE},aformat=sample_fmts=fltp:channel_layouts=stereo");
    let pad = format!("apad=whole_len={total},atrim=end_sample={total}");
    match (r.mix, labels.len()) {
        (Mix::Original, _) => {
            let src = r
                .audio_stream
                .map(|s| format!("[0:{s}]"))
                .unwrap_or_else(|| "[0:a:0]".into());
            g.push(format!("{src}{stereo},{pad}[out]"));
        }
        (mix, n) => {
            if n == 0 {
                g.push(format!("anullsrc=r={RATE}:cl=stereo,{pad}[v]"));
            } else if n == 1 {
                g.push(format!("{}{stereo},{pad}[v]", labels[0]));
            } else {
                g.push(format!(
                    "{}amix=inputs={n}:duration=longest:normalize=0,{stereo},{pad}[v]",
                    labels.concat()
                ));
            }
            if mix == Mix::Voice {
                g.push("[v]alimiter=limit=0.97[out]".into());
            } else {
                let src = r
                    .audio_stream
                    .map(|s| format!("[0:{s}]"))
                    .unwrap_or_else(|| "[0:a:0]".into());
                g.push(format!("{src}{stereo},{pad}[o]"));
                g.push("[v]asplit=2[v1][v2]".into());
                g.push("[o][v1]sidechaincompress=threshold=0.02:ratio=9:attack=10:release=300:makeup=1[d]".into());
                g.push(
                    "[d][v2]amix=inputs=2:duration=first:normalize=0,alimiter=limit=0.97[out]"
                        .into(),
                );
            }
        }
    }
    a.extend([
        "-filter_complex".into(),
        g.join(";"),
        "-map".into(),
        "[out]".into(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        "128k".into(),
        "-ar".into(),
        RATE.to_string(),
        "-ac".into(),
        "2".into(),
        "-t".into(),
        secs(win),
        "-f".into(),
        "segment".into(),
        "-segment_time".into(),
        format!("{SEG_SECS:.3}"),
        "-segment_format".into(),
        "mp4".into(),
        "-segment_format_options".into(),
        "movflags=+frag_keyframe+empty_moov+default_base_moof".into(),
        "-reset_timestamps".into(),
        "1".into(),
        r.out_dir.join("s_%d.mp4").to_string_lossy().into_owned(),
    ]);
    a
}

/// Split the files of a run into the shared init segment and the media segments, with the
/// fragments' times put on the dub's timeline (segment `first_seg + k` starts at
/// `(first_seg + k) * SEG_SAMPLES` samples).
pub fn finish_run(raws: &[Vec<u8>], first_seg: usize) -> Result<(Bytes, Vec<Bytes>)> {
    let first = raws
        .first()
        .ok_or_else(|| AiError::Other("ffmpeg made no audio".into()))?;
    let init_len =
        fmp4::init_len(first).ok_or_else(|| AiError::Other("the audio has no header".into()))?;
    let init = fmp4::strip_edits(&first[..init_len]);
    let tracks = fmp4::parse_tracks(&init);
    let mut media = vec![];
    for (k, raw) in raws.iter().enumerate() {
        let at = fmp4::media_start(raw)
            .ok_or_else(|| AiError::Other("an audio segment has no data".into()))?;
        let mut m = raw[at..].to_vec();
        let base: std::collections::HashMap<u32, i64> = tracks
            .iter()
            .map(|t| {
                let samples = (first_seg + k) as i64 * SEG_SAMPLES as i64;
                (t.id, samples * t.timescale as i64 / RATE as i64)
            })
            .collect();
        fmp4::apply_base(&mut m, &base);
        media.push(Bytes::from(m));
    }
    Ok((Bytes::from(init), media))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start: f64, len: f64, tempo: f64, trim: Option<f64>) -> MixLine {
        MixLine {
            file: "/c/a.wav".into(),
            start,
            tempo,
            len,
            trim,
        }
    }

    fn run<'a>(mix: Mix, lines: &'a [MixLine], dir: &'a Path) -> Run<'a> {
        Run {
            ffmpeg: "ffmpeg",
            url: "http://x/film",
            audio_stream: Some(2),
            mix,
            first_seg: 3,
            count: 2,
            lines,
            out_dir: dir,
        }
    }

    fn filter(args: &[String]) -> String {
        let i = args.iter().position(|a| a == "-filter_complex").unwrap();
        args[i + 1].clone()
    }

    #[test]
    fn duck_mix_puts_the_original_under_the_voices() {
        let d = Path::new("/w");
        let lines = [line(13.0, 2.0, 1.2, None), line(16.0, 1.0, 1.0, None)];
        let a = run_args(&run(Mix::Duck, &lines, d));
        let t0 = 3.0 * SEG_SECS;
        // the original: its window, then the two speech files
        let i = a.iter().position(|x| x == "-ss").unwrap();
        assert_eq!(a[i + 1], format!("{t0:.4}"));
        assert_eq!(a.iter().filter(|x| *x == "-i").count(), 3);
        let f = filter(&a);
        assert!(
            f.contains("[1:a]atempo=1.20000,aresample=48000,adelay=712:all=1[c1]"),
            "{f}"
        );
        assert!(
            f.contains("[c1][c2]amix=inputs=2:duration=longest:normalize=0"),
            "{f}"
        );
        assert!(f.contains("[0:2]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo"));
        assert!(f.contains("sidechaincompress"));
        assert!(f.contains("[d][v2]amix=inputs=2:duration=first:normalize=0"));
        assert!(f.ends_with("[out]"));
        // two segments of 192 AAC frames each, cut on the dub's grid
        assert!(a.windows(2).any(|w| w == ["-segment_time", "4.096"]));
        assert!(a
            .iter()
            .any(|x| x.contains(&format!("whole_len={}", 2 * SEG_SAMPLES))));
        assert_eq!(a.last().unwrap(), "/w/s_%d.mp4");
    }

    #[test]
    fn voice_mix_reads_no_original() {
        let a = run_args(&run(
            Mix::Voice,
            &[line(13.0, 2.0, 1.0, None)],
            Path::new("/w"),
        ));
        assert!(!a.contains(&"-ss".to_string()));
        let f = filter(&a);
        assert!(
            f.contains("[0:a]") && !f.contains("sidechaincompress"),
            "{f}"
        );
        assert!(f.ends_with("[v]alimiter=limit=0.97[out]"));
        // nothing to say: silence
        let a = run_args(&run(Mix::Voice, &[], Path::new("/w")));
        assert!(filter(&a).starts_with("anullsrc=r=48000:cl=stereo"));
    }

    #[test]
    fn original_mix_is_the_late_segment_fallback() {
        let a = run_args(&run(
            Mix::Original,
            &[line(13.0, 2.0, 1.0, None)],
            Path::new("/w"),
        ));
        let f = filter(&a);
        assert!(f.starts_with("[0:2]aresample=48000"), "{f}");
        assert!(!f.contains("adelay"));
        assert_eq!(a.iter().filter(|x| *x == "-i").count(), 1);
    }

    #[test]
    fn lines_outside_the_window_are_left_out_and_early_ones_cut() {
        let d = Path::new("/w");
        let t0 = 3.0 * SEG_SECS; // 12.288
        let lines = [
            line(t0 - 5.0, 1.0, 1.0, None),                  // ended before
            line(t0 - 0.5, 2.0, 1.0, None),                  // started 0.5 s before
            line(t0 + 2.0 * SEG_SECS + 1.0, 1.0, 1.0, None), // after
            line(t0 + 1.0, 3.0, 1.5, Some(2.0)),             // cut short with a fade
        ];
        let f = filter(&run_args(&run(Mix::Voice, &lines, d)));
        assert!(
            f.contains("atrim=start=0.5000,asetpts=PTS-STARTPTS,aresample=48000,adelay=0:all=1"),
            "{f}"
        );
        assert!(f.contains("atempo=1.50000,atrim=end=2.0000,asetpts=PTS-STARTPTS,afade=t=out:st=1.9400:d=0.06,aresample=48000,adelay=1000:all=1"), "{f}");
        assert_eq!(f.matches("adelay").count(), 2);
    }

    #[test]
    fn wav_header_and_length() {
        let w = wav(&[0u8; 48_000]);
        assert_eq!(&w[0..4], b"RIFF");
        assert!((wav_secs(w.len() as u64) - 1.0).abs() < 1e-9);
    }
}
