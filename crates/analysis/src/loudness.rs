//! Loudness of a file's main audio track (EBU R128), measured from a few short windows spread
//! through the file so a remote source only serves a few minutes of it.

use std::time::Duration;

use anyhow::{anyhow, Result};

use crate::ffmpeg;

/// Where the windows start (fractions of the duration) and how long each is.
pub const WINDOWS: [f64; 5] = [0.12, 0.3, 0.5, 0.68, 0.86];
pub const WINDOW_MS: u64 = 30_000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loudness {
    /// Integrated loudness, LUFS.
    pub integrated_lufs: f64,
    /// True peak, dBTP.
    pub true_peak_db: f64,
}

/// The `Summary:` block of ffmpeg's `ebur128` filter: `I: -23.4 LUFS` and `Peak: -1.2 dBFS`.
pub fn parse_summary(stderr: &str) -> Option<Loudness> {
    let summary = &stderr[stderr.rfind("Summary:")?..];
    let value = |label: &str| -> Option<f64> {
        summary
            .lines()
            .map(str::trim)
            .find_map(|l| l.strip_prefix(label))
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|v| v.parse().ok())
    };
    let i = value("I:")?;
    // -70 LUFS is the gate floor: a silent window.
    if !i.is_finite() || i <= -70.0 {
        return None;
    }
    Some(Loudness {
        integrated_lufs: i,
        true_peak_db: value("Peak:").filter(|p| p.is_finite()).unwrap_or(0.0),
    })
}

/// Windows combined by energy (silent ones were already dropped), peak the loudest.
pub fn combine(parts: &[Loudness]) -> Option<Loudness> {
    if parts.is_empty() {
        return None;
    }
    let energy = parts
        .iter()
        .map(|l| 10f64.powf(l.integrated_lufs / 10.0))
        .sum::<f64>()
        / parts.len() as f64;
    Some(Loudness {
        integrated_lufs: (10.0 * energy.log10() * 10.0).round() / 10.0,
        true_peak_db: parts
            .iter()
            .map(|l| l.true_peak_db)
            .fold(f64::MIN, f64::max),
    })
}

/// Measures `url` (any input ffmpeg reads, e.g. the loopback stream) of `duration_ms`.
pub async fn measure(ffmpeg_path: &str, url: &str, duration_ms: u64) -> Result<Loudness> {
    let mut parts = Vec::new();
    let mut last_err = None;
    for f in WINDOWS {
        let start = ((duration_ms as f64 * f) as u64).min(duration_ms.saturating_sub(WINDOW_MS));
        let args: Vec<String> = [
            "-ss",
            &format!("{:.3}", start as f64 / 1000.0),
            "-t",
            &format!("{}", WINDOW_MS / 1000),
            "-i",
            url,
            "-map",
            "0:a:0",
            "-vn",
            "-sn",
            "-dn",
            "-af",
            "ebur128=peak=true",
            "-f",
            "null",
            "-",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        match ffmpeg::run(ffmpeg_path, &args, Duration::from_secs(180), 0).await {
            Ok(out) => parts.extend(parse_summary(&out.stderr)),
            Err(e) => last_err = Some(e),
        }
    }
    combine(&parts).ok_or_else(|| {
        last_err.unwrap_or_else(|| anyhow!("no audible audio in the sampled windows"))
    })
}

/// The gain (dB) that brings `l` to `target_lufs` without pushing the true peak over -1 dBTP.
pub fn gain_db(l: Loudness, target_lufs: f64) -> f64 {
    let want = target_lufs - l.integrated_lufs;
    // Turning down is always safe; turning up stops where the peak would pass -1 dBTP.
    let g = if want <= 0.0 {
        want
    } else {
        want.min((-1.0 - l.true_peak_db).max(0.0))
    };
    (g * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUT: &str = "[Parsed_ebur128_0 @ 0x55] t: 29.9  TARGET:-23 LUFS    M: -20.1 S: -19.8     I: -21.0 LUFS       LRA:   6.1 LU  FTPK: -3.2 dBFS  TPK: -2.9 dBFS
[Parsed_ebur128_0 @ 0x55] Summary:

  Integrated loudness:
    I:         -21.4 LUFS
    Threshold: -31.6 LUFS

  Loudness range:
    LRA:         7.2 LU

  True peak:
    Peak:       -2.3 dBFS";

    #[test]
    fn parses_the_summary() {
        assert_eq!(
            parse_summary(OUT),
            Some(Loudness {
                integrated_lufs: -21.4,
                true_peak_db: -2.3
            })
        );
        assert_eq!(parse_summary("no summary"), None);
        assert_eq!(
            parse_summary("Summary:\n I: -70.0 LUFS\n Peak: -inf dBFS"),
            None,
            "silence"
        );
    }

    #[test]
    fn combines_by_energy() {
        let l = combine(&[
            Loudness {
                integrated_lufs: -20.0,
                true_peak_db: -3.0,
            },
            Loudness {
                integrated_lufs: -30.0,
                true_peak_db: -1.5,
            },
        ])
        .unwrap();
        assert_eq!(l.integrated_lufs, -22.6);
        assert_eq!(l.true_peak_db, -1.5);
        assert!(combine(&[]).is_none());
    }

    #[tokio::test]
    async fn measures_a_real_file() {
        if !crate::ffmpeg::available("ffmpeg").await {
            eprintln!("SKIP: no ffmpeg");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("tone.mka");
        let args: Vec<String> = [
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=1000:duration=200:sample_rate=48000",
            "-af",
            "volume=-20dB",
            "-c:a",
            "flac",
            "-y",
            f.to_str().unwrap(),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        crate::ffmpeg::run("ffmpeg", &args, std::time::Duration::from_secs(60), 0)
            .await
            .unwrap();
        let l = measure("ffmpeg", f.to_str().unwrap(), 200_000)
            .await
            .unwrap();
        // lavfi's sine is 1/8 of full scale (-18 dBFS peak, about -21 LUFS); 20 dB down from that
        assert!((l.integrated_lufs + 41.0).abs() < 1.5, "{l:?}");
        assert!((l.true_peak_db + 38.0).abs() < 1.0, "{l:?}");
    }

    #[test]
    fn gain_respects_peaks() {
        // loud film: turn down
        assert_eq!(
            gain_db(
                Loudness {
                    integrated_lufs: -14.0,
                    true_peak_db: -0.5
                },
                -20.0
            ),
            -6.0
        );
        // quiet film with headroom: turn up, but only up to the peak limit
        assert_eq!(
            gain_db(
                Loudness {
                    integrated_lufs: -30.0,
                    true_peak_db: -6.0
                },
                -20.0
            ),
            5.0
        );
        assert_eq!(
            gain_db(
                Loudness {
                    integrated_lufs: -24.0,
                    true_peak_db: -10.0
                },
                -20.0
            ),
            4.0
        );
    }
}
