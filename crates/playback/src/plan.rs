//! Where a session's HLS segments begin and end.

/// Target segment length in seconds.
pub const SEGMENT_SECS: f64 = 4.0;
/// Most segments a playlist may hold (keeps ffmpeg's `-segment_times` short).
pub const MAX_SEGMENTS: usize = 6000;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub start: f64,
    pub dur: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SegmentPlan {
    pub segments: Vec<Segment>,
    /// True when the boundaries are the file's own keyframes (video copy); false for a fixed grid.
    pub keyframe_aligned: bool,
}

impl SegmentPlan {
    /// A fixed grid: transcodes force a keyframe at each boundary.
    pub fn grid(duration_s: f64) -> Self {
        let duration_s = duration_s.max(0.001);
        let mut len = SEGMENT_SECS;
        while (duration_s / len).ceil() as usize > MAX_SEGMENTS {
            len *= 2.0;
        }
        let n = (duration_s / len).ceil() as usize;
        let segments = (0..n)
            .map(|i| Segment {
                start: i as f64 * len,
                dur: (duration_s - i as f64 * len).min(len),
            })
            .collect();
        Self {
            segments,
            keyframe_aligned: false,
        }
    }

    /// Boundaries at keyframes (sorted, seconds), at least `min_len` apart. None when the
    /// keyframes are too few or too dense to make a sensible playlist.
    pub fn from_keyframes(keyframes: &[f64], duration_s: f64, min_len: f64) -> Option<Self> {
        if keyframes.len() < 2 || duration_s <= 0.0 {
            return None;
        }
        let first = keyframes[0].max(0.0);
        let mut starts = vec![first];
        for &k in &keyframes[1..] {
            if k >= duration_s - 0.5 {
                break;
            }
            if k - starts[starts.len() - 1] >= min_len {
                starts.push(k);
            }
        }
        if starts.len() > MAX_SEGMENTS || starts.len() < 2 && duration_s > 4.0 * min_len {
            return None;
        }
        let segments = starts
            .iter()
            .enumerate()
            .map(|(i, &s)| Segment {
                start: s,
                dur: starts.get(i + 1).copied().unwrap_or(duration_s) - s,
            })
            .filter(|s| s.dur > 0.0)
            .collect();
        Some(Self {
            segments,
            keyframe_aligned: true,
        })
    }

    pub fn len(&self) -> usize {
        self.segments.len()
    }

    pub fn is_empty(&self) -> bool {
        self.segments.is_empty()
    }

    /// The segment containing time `t` (clamped to the ends).
    pub fn index_at(&self, t: f64) -> usize {
        let i = self.segments.partition_point(|s| s.start <= t);
        i.saturating_sub(1)
            .min(self.segments.len().saturating_sub(1))
    }

    pub fn max_duration(&self) -> f64 {
        self.segments.iter().map(|s| s.dur).fold(0.0, f64::max)
    }

    /// Start of segment `i`, or the end of the file for `len()`.
    pub fn boundary(&self, i: usize) -> f64 {
        match self.segments.get(i) {
            Some(s) => s.start,
            None => self.segments.last().map(|s| s.start + s.dur).unwrap_or(0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_covers_the_duration() {
        let p = SegmentPlan::grid(10.0);
        assert_eq!(p.len(), 3);
        assert_eq!(
            p.segments[2],
            Segment {
                start: 8.0,
                dur: 2.0
            }
        );
        assert_eq!(p.index_at(0.0), 0);
        assert_eq!(p.index_at(4.0), 1);
        assert_eq!(p.index_at(99.0), 2);
        let total: f64 = p.segments.iter().map(|s| s.dur).sum();
        assert!((total - 10.0).abs() < 1e-9);
    }

    #[test]
    fn long_files_get_longer_segments() {
        let p = SegmentPlan::grid(100.0 * 3600.0);
        assert!(p.len() <= MAX_SEGMENTS);
        assert!(p.segments[0].dur > 4.0);
    }

    #[test]
    fn keyframes_are_grouped_to_the_minimum_length() {
        // a keyframe every 2 s: segments of 4 s
        let kf: Vec<f64> = (0..10).map(|i| i as f64 * 2.0).collect();
        let p = SegmentPlan::from_keyframes(&kf, 20.0, 4.0).unwrap();
        assert!(p.keyframe_aligned);
        let starts: Vec<f64> = p.segments.iter().map(|s| s.start).collect();
        assert_eq!(starts, vec![0.0, 4.0, 8.0, 12.0, 16.0]);
        assert_eq!(p.segments.last().unwrap().dur, 4.0);
        // 10 s GOPs stay as they are
        let kf = [0.0, 10.0, 20.0, 30.0];
        let p = SegmentPlan::from_keyframes(&kf, 35.0, 4.0).unwrap();
        assert_eq!(p.len(), 4);
        assert_eq!(p.segments[3].dur, 5.0);
        // not enough keyframes
        assert!(SegmentPlan::from_keyframes(&[0.0], 100.0, 4.0).is_none());
    }
}
