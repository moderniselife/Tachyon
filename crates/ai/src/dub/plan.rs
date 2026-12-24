//! The planner: where chunks and segments fall, which lines of dialogue belong to a chunk, how
//! fast a spoken line must be played to fit, and which lines each segment contains. Pure
//! functions, so they are checked without ffmpeg or a model.

use crate::stt::Segment;

/// Audio sample rate of every dub rendition.
pub const RATE: u32 = 48_000;
/// Samples in one segment: 192 AAC frames, so the segments of a rendition join without a gap.
/// That makes a segment 4.096 s, the "4 s grid" of the dub renditions.
pub const SEG_SAMPLES: usize = 196_608;
pub const SEG_SECS: f64 = SEG_SAMPLES as f64 / RATE as f64;
/// A chunk (the unit of speech-to-text, translation and speech) is this many segments, 8.2 s.
pub const CHUNK_SEGS: usize = 2;
pub const CHUNK_SECS: f64 = SEG_SECS * CHUNK_SEGS as f64;
/// Speech-to-text hears this much of the audio after a chunk, so a sentence that starts in the
/// chunk and runs over its end is heard whole.
pub const STT_TAIL_SECS: f64 = 3.0;
/// Lead (seconds the dub is kept ready ahead of the playhead): the admin's value within these.
pub const LEAD_FLOOR: u64 = 12;
pub const LEAD_CEILING: u64 = 90;
/// Speeding a voice up beyond 1.25 is a last resort, and beyond 1.5 it is not understood: the
/// line is cut short instead.
pub const TEMPO_SOFT: f64 = 1.25;
pub const TEMPO_HARD: f64 = 1.5;

pub fn clamp_lead(secs: u64) -> f64 {
    secs.clamp(LEAD_FLOOR, LEAD_CEILING) as f64
}

pub fn seg_count(total_secs: f64) -> usize {
    (total_secs.max(0.0) / SEG_SECS).ceil() as usize
}

pub fn seg_start(n: usize) -> f64 {
    n as f64 * SEG_SECS
}

/// Seconds a segment is listed as: the last one is shorter.
pub fn seg_listed_secs(n: usize, total_secs: f64) -> f64 {
    (total_secs - seg_start(n)).clamp(0.001, SEG_SECS)
}

pub fn chunk_of_seg(n: usize) -> usize {
    n / CHUNK_SEGS
}

pub fn chunk_of_time(t: f64) -> usize {
    (t.max(0.0) / CHUNK_SECS).floor() as usize
}

pub fn chunk_count(total_secs: f64) -> usize {
    (total_secs.max(0.0) / CHUNK_SECS).ceil() as usize
}

/// `(start, length)` of the audio speech-to-text hears for chunk `i`.
pub fn stt_window(i: usize, total_secs: f64) -> (f64, f64) {
    let start = i as f64 * CHUNK_SECS;
    let len = (CHUNK_SECS + STT_TAIL_SECS).min((total_secs - start).max(0.0));
    (start, len)
}

/// One line of dialogue: absolute times in seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// Words to speak: not just music notes, brackets and punctuation.
pub fn speakable(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() {
        return false;
    }
    let bracketed = (t.starts_with('[') && t.ends_with(']'))
        || (t.starts_with('(') && t.ends_with(')'))
        || (t.starts_with('♪') && t.ends_with('♪'));
    !bracketed && t.chars().any(char::is_alphanumeric)
}

/// The lines of chunk `i` from the segments speech-to-text returned for its window (times in
/// seconds from the window start, which is the chunk start). A chunk owns the lines that
/// *start* inside it. `prev_end` is where the previous chunk's last line ended: a line that
/// starts before it is the tail of that line heard again, and is dropped.
pub fn assign(i: usize, segs: &[Segment], prev_end: Option<f64>) -> Vec<Line> {
    let c0 = i as f64 * CHUNK_SECS;
    let c1 = c0 + CHUNK_SECS;
    let mut out: Vec<Line> = vec![];
    for s in segs {
        if !speakable(&s.text) {
            continue;
        }
        let start = c0 + s.start.max(0.0);
        let end = (c0 + s.end).max(start + 0.3);
        if start >= c1 {
            continue;
        }
        if prev_end.is_some_and(|p| start < p - 0.05) && start - c0 < 0.8 {
            continue;
        }
        out.push(Line {
            start,
            end,
            text: s.text.trim().to_owned(),
        });
    }
    // later lines never start before earlier ones end
    for k in 1..out.len() {
        if out[k].start < out[k - 1].end {
            out[k - 1].end = out[k].start.max(out[k - 1].start + 0.2);
        }
    }
    out
}

/// How a spoken line of `dur` seconds is fitted into `avail` seconds: the playing speed (never
/// slower than natural) and the length after which it is cut short with a fade, if it still
/// does not fit at the hard limit.
pub fn fit(dur: f64, avail: f64) -> (f64, Option<f64>) {
    let avail = avail.max(0.2);
    if dur <= avail {
        return (1.0, None);
    }
    let want = dur / avail;
    // up to the soft cap is plain speeding up; between the caps only when the line really needs it
    if want <= TEMPO_HARD {
        return (want, None);
    }
    (TEMPO_HARD, Some(avail))
}

/// A spoken line, placed on the timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct Placed {
    pub start: f64,
    /// Playing speed (1.0 = as spoken).
    pub tempo: f64,
    /// Seconds the line lasts on the timeline.
    pub len: f64,
    /// Cut short after this many seconds (with a fade), when it does not fit.
    pub trim: Option<f64>,
    /// The speech file, relative to the dub cache folder.
    pub file: String,
}

/// Place spoken lines. `lines[k]` has natural duration `durs[k]`; a line may use the gap until
/// the next line starts (`next_start` for the last one, when known), and a little more than its
/// original length.
pub fn place(
    lines: &[Line],
    durs: &[f64],
    files: &[String],
    next_start: Option<f64>,
) -> Vec<Placed> {
    let mut out = vec![];
    for (k, l) in lines.iter().enumerate() {
        let Some(&dur) = durs.get(k) else { continue };
        if dur <= 0.05 {
            continue;
        }
        let orig = (l.end - l.start).max(0.6);
        let gap_to = lines.get(k + 1).map(|n| n.start).or(next_start);
        let room = gap_to.map(|g| (g - l.start - 0.05).max(0.3));
        // up to 0.8 s longer than the original, never into the next line
        let avail = match room {
            Some(r) => r.min(orig + 0.8),
            None => orig + 0.8,
        };
        let (tempo, trim) = fit(dur, avail);
        let len = trim.unwrap_or(dur / tempo);
        out.push(Placed {
            start: l.start,
            tempo,
            len,
            trim,
            file: files[k].clone(),
        });
    }
    out
}

/// The placed lines that sound during segment `n`.
pub fn in_segment<'a>(all: impl IntoIterator<Item = &'a Placed>, n: usize) -> Vec<&'a Placed> {
    let (a, b) = (seg_start(n), seg_start(n + 1));
    let mut v: Vec<&Placed> = all
        .into_iter()
        .filter(|p| p.start < b && p.start + p.len > a)
        .collect();
    v.sort_by(|x, y| x.start.total_cmp(&y.start));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(s: f64, e: f64, t: &str) -> Segment {
        Segment {
            start: s,
            end: e,
            text: t.into(),
        }
    }

    #[test]
    fn grid_is_whole_aac_frames() {
        assert_eq!(SEG_SAMPLES % 1024, 0);
        assert!((SEG_SECS - 4.096).abs() < 1e-9);
        assert_eq!(seg_count(10.0), 3);
        assert_eq!(seg_count(8.192), 2);
        assert_eq!(chunk_of_seg(3), 1);
        assert_eq!(chunk_of_time(8.2), 1);
        assert_eq!(chunk_count(20.0), 3);
        let (s, l) = stt_window(1, 100.0);
        assert!((s - 8.192).abs() < 1e-9 && (l - (8.192 + 3.0)).abs() < 1e-9);
        // the last window is cut at the end of the file
        assert!((stt_window(1, 10.0).1 - (10.0 - 8.192)).abs() < 1e-9);
        assert!((seg_listed_secs(2, 10.0) - (10.0 - 8.192)).abs() < 1e-9);
        assert_eq!(clamp_lead(5), 12.0);
        assert_eq!(clamp_lead(30), 30.0);
        assert_eq!(clamp_lead(900), 90.0);
    }

    #[test]
    fn chunk_owns_the_lines_that_start_in_it() {
        let segs = vec![
            seg(0.5, 3.0, "Hello there."),
            seg(7.0, 10.5, "A long sentence that runs over the end."),
            seg(9.0, 10.0, "Starts in the next chunk."),
            seg(1.0, 2.0, "[MUSIC]"),
            seg(3.0, 3.5, "♪ ♪"),
        ];
        let lines = assign(0, &segs, None);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].text, "A long sentence that runs over the end.");
        assert!((lines[1].end - 10.5).abs() < 1e-9);
        // chunk 1: times are from its own start (8.192)
        let l1 = assign(
            1,
            &[seg(0.0, 2.3, "The rest of it."), seg(2.0, 4.0, "Next.")],
            Some(10.5),
        );
        assert_eq!(l1.len(), 1, "the heard-again tail is dropped: {l1:?}");
        assert_eq!(l1[0].text, "Next.");
    }

    #[test]
    fn lines_never_overlap() {
        let l = assign(0, &[seg(0.0, 3.0, "One"), seg(2.0, 4.0, "Two")], None);
        assert!((l[0].end - 2.0).abs() < 1e-9);
    }

    #[test]
    fn speed_fits_the_line_to_the_room() {
        assert_eq!(fit(2.0, 3.0), (1.0, None));
        let (t, trim) = fit(3.0, 2.5);
        assert!((t - 1.2).abs() < 1e-9 && trim.is_none());
        let (t, trim) = fit(3.5, 2.5); // 1.4: above the soft cap, within the hard one
        assert!((t - 1.4).abs() < 1e-9 && trim.is_none());
        let (t, trim) = fit(6.0, 2.0); // 3x: capped and cut
        assert_eq!((t, trim), (1.5, Some(2.0)));
    }

    #[test]
    fn placing_uses_the_gap_but_not_the_next_line() {
        let lines = vec![
            Line {
                start: 1.0,
                end: 2.5,
                text: "a".into(),
            },
            Line {
                start: 3.0,
                end: 4.0,
                text: "b".into(),
            },
        ];
        let p = place(&lines, &[1.8, 0.9], &["a.wav".into(), "b.wav".into()], None);
        // line one may use until 2.95 (the room), its natural 1.8 s fits 1.95 s: no speed-up
        assert_eq!(p[0].tempo, 1.0);
        assert!((p[0].len - 1.8).abs() < 1e-9);
        // line two: 0.9 s in 1.0 + 0.8 room
        assert_eq!(p[1].tempo, 1.0);
        // a line too long for the gap is sped up
        let p = place(&lines, &[2.6, 0.9], &["a.wav".into(), "b.wav".into()], None);
        assert!(p[0].tempo > 1.25 && p[0].tempo <= 1.5, "{p:?}");
        assert!(p[0].start + p[0].len <= 3.0 + 1e-9);
    }

    #[test]
    fn segments_pick_the_lines_that_sound_in_them() {
        let p = |s: f64, len: f64| Placed {
            start: s,
            tempo: 1.0,
            len,
            trim: None,
            file: "x".into(),
        };
        let all = [p(1.0, 2.0), p(3.5, 2.0), p(9.0, 1.0)];
        let ids = |n| {
            in_segment(all.iter(), n)
                .iter()
                .map(|p| p.start)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(0), vec![1.0, 3.5]);
        // the second line runs from 3.5 to 5.5: into segment 1 (4.096..8.192)
        assert_eq!(ids(1), vec![3.5]);
        assert_eq!(ids(2), vec![9.0]);
    }
}
