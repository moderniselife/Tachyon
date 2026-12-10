//! The playlist writer of a playout run: many ffmpeg runs (one per airing or slate), one live
//! HLS playlist. Segments get one continuous media sequence; the first segment of every item
//! carries `#EXT-X-DISCONTINUITY` and its own `#EXT-X-MAP` (each ffmpeg run writes its own init
//! segment), and old segments slide out of the window.

use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq)]
struct Entry {
    uri: String,
    dur: f64,
    /// The init segment this segment needs.
    map: String,
    /// First segment of an item after the first: `#EXT-X-DISCONTINUITY` precedes it.
    disc: bool,
}

/// Sliding-window live playlist across items.
#[derive(Debug)]
pub struct Stitcher {
    window: usize,
    min_target: u32,
    entries: VecDeque<Entry>,
    /// Media sequence number of `entries[0]`.
    seq: u64,
    /// Discontinuities that have slid out of the window.
    disc_seq: u64,
    /// The next segment starts an item.
    item_start: bool,
    started: bool,
    map: String,
}

impl Stitcher {
    pub fn new(window: usize, min_target_secs: u32) -> Self {
        Self {
            window: window.max(2),
            min_target: min_target_secs.max(1),
            entries: VecDeque::new(),
            seq: 0,
            disc_seq: 0,
            item_start: false,
            started: false,
            map: String::new(),
        }
    }

    /// The next segment belongs to a new item whose init segment is `init_uri`.
    pub fn begin_item(&mut self, init_uri: &str) {
        self.map = init_uri.to_string();
        self.item_start = true;
    }

    /// Appends a finished segment. Returns the files that left the window (segments, and init
    /// segments nothing in the window uses any more).
    pub fn push(&mut self, uri: &str, dur: f64) -> Vec<String> {
        let disc = self.item_start && self.started;
        self.entries.push_back(Entry {
            uri: uri.to_string(),
            dur,
            map: self.map.clone(),
            disc,
        });
        self.item_start = false;
        self.started = true;
        let mut gone = vec![];
        while self.entries.len() > self.window {
            let e = self.entries.pop_front().expect("longer than the window");
            self.seq += 1;
            if e.disc {
                self.disc_seq += 1;
            }
            gone.push(e.uri.clone());
            if !self.entries.iter().any(|o| o.map == e.map) && e.map != self.map {
                gone.push(e.map);
            }
        }
        gone
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn media_sequence(&self) -> u64 {
        self.seq
    }

    pub fn discontinuity_sequence(&self) -> u64 {
        self.disc_seq
    }

    /// Every file the playlist (and the item being written) refers to.
    pub fn live_files(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .entries
            .iter()
            .flat_map(|e| [e.uri.clone(), e.map.clone()])
            .collect();
        v.sort();
        v.dedup();
        v
    }

    pub fn render(&self) -> String {
        let target = self
            .entries
            .iter()
            .map(|e| e.dur.ceil() as u32)
            .max()
            .unwrap_or(0)
            .max(self.min_target);
        let mut s = String::from("#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n");
        s.push_str(&format!(
            "#EXT-X-TARGETDURATION:{target}\n#EXT-X-MEDIA-SEQUENCE:{}\n",
            self.seq
        ));
        if self.disc_seq > 0 {
            s.push_str(&format!(
                "#EXT-X-DISCONTINUITY-SEQUENCE:{}\n",
                self.disc_seq
            ));
        }
        let mut prev_map: Option<&str> = None;
        for e in &self.entries {
            if e.disc {
                s.push_str("#EXT-X-DISCONTINUITY\n");
            }
            if prev_map != Some(e.map.as_str()) {
                s.push_str(&format!("#EXT-X-MAP:URI=\"{}\"\n", e.map));
                prev_map = Some(&e.map);
            }
            s.push_str(&format!("#EXTINF:{:.3},\n{}\n", e.dur, e.uri));
        }
        s
    }
}

/// `(uri, duration)` of every segment in an ffmpeg-written media playlist, in order.
pub fn parse_media_playlist(text: &str) -> Vec<(String, f64)> {
    let mut out = vec![];
    let mut dur: Option<f64> = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            dur = rest.split(',').next().and_then(|d| d.trim().parse().ok());
        } else if !line.is_empty() && !line.starts_with('#') {
            if let Some(d) = dur.take() {
                out.push((line.to_string(), d));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(n: u32) -> String {
        format!("a1_seg_{n:05}.m4s")
    }

    #[test]
    fn sequence_numbers_slide_with_the_window() {
        let mut s = Stitcher::new(3, 2);
        s.begin_item("a1_init.mp4");
        for n in 0..3 {
            assert!(s.push(&seg(n), 2.0).is_empty());
        }
        assert_eq!(s.media_sequence(), 0);
        let gone = s.push(&seg(3), 2.0);
        assert_eq!(gone, vec![seg(0)]);
        assert_eq!(s.media_sequence(), 1);
        let text = s.render();
        assert!(text.contains("#EXT-X-MEDIA-SEQUENCE:1\n"));
        assert!(!text.contains(&seg(0)) && text.contains(&seg(3)));
        assert!(
            !text.contains("DISCONTINUITY"),
            "one item has no discontinuity"
        );
        assert_eq!(text.matches("#EXT-X-MAP").count(), 1);
        assert!(text.contains("#EXT-X-TARGETDURATION:2\n"));
    }

    #[test]
    fn a_new_item_starts_with_a_discontinuity_and_its_own_map() {
        let mut s = Stitcher::new(8, 2);
        s.begin_item("a1_init.mp4");
        s.push("a1_seg_00000.m4s", 2.0);
        s.push("a1_seg_00001.m4s", 1.5);
        s.begin_item("a2_init.mp4");
        s.push("a2_seg_00000.m4s", 2.0);
        s.push("a2_seg_00001.m4s", 2.0);
        let t = s.render();
        let lines: Vec<&str> = t.lines().collect();
        let d = lines
            .iter()
            .position(|l| *l == "#EXT-X-DISCONTINUITY")
            .expect("discontinuity");
        assert!(lines[d + 1].starts_with("#EXT-X-MAP:URI=\"a2_init.mp4\""));
        assert!(lines[d + 3] == "a2_seg_00000.m4s");
        assert_eq!(t.matches("#EXT-X-DISCONTINUITY\n").count(), 1);
        assert_eq!(t.matches("#EXT-X-MAP").count(), 2);
        assert!(!t.contains("DISCONTINUITY-SEQUENCE"));
    }

    #[test]
    fn discontinuity_sequence_counts_those_that_left_the_window() {
        let mut s = Stitcher::new(3, 2);
        s.begin_item("a1_init.mp4");
        s.push("a1_seg_00000.m4s", 2.0);
        s.begin_item("a2_init.mp4");
        s.push("a2_seg_00000.m4s", 2.0);
        s.push("a2_seg_00001.m4s", 2.0);
        s.push("a2_seg_00002.m4s", 2.0); // a1's only segment leaves
        assert_eq!(
            s.discontinuity_sequence(),
            0,
            "the first item had no discontinuity tag"
        );
        let gone = s.push("a2_seg_00003.m4s", 2.0); // the segment that carried the discontinuity leaves
        assert_eq!(s.discontinuity_sequence(), 1);
        assert_eq!(gone, vec!["a2_seg_00000.m4s".to_string()]);
        let t = s.render();
        assert!(t.contains("#EXT-X-DISCONTINUITY-SEQUENCE:1\n"));
        assert!(
            t.contains("#EXT-X-MAP:URI=\"a2_init.mp4\""),
            "the window's first segment still has its map"
        );
    }

    #[test]
    fn an_init_segment_is_released_with_its_last_segment() {
        let mut s = Stitcher::new(2, 2);
        s.begin_item("a1_init.mp4");
        s.push("a1_seg_00000.m4s", 2.0);
        s.begin_item("a2_init.mp4");
        s.push("a2_seg_00000.m4s", 2.0);
        let gone = s.push("a2_seg_00001.m4s", 2.0);
        assert_eq!(
            gone,
            vec!["a1_seg_00000.m4s".to_string(), "a1_init.mp4".to_string()]
        );
        assert!(s.live_files().contains(&"a2_init.mp4".to_string()));
    }

    #[test]
    fn target_duration_covers_the_longest_segment() {
        let mut s = Stitcher::new(4, 2);
        s.begin_item("a1_init.mp4");
        s.push("a1_seg_00000.m4s", 2.0);
        s.push("a1_seg_00001.m4s", 6.4);
        assert!(s.render().contains("#EXT-X-TARGETDURATION:7\n"));
    }

    #[test]
    fn parses_ffmpegs_playlist() {
        let t = "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:2\n#EXT-X-MAP:URI=\"a1_init.mp4\"\n#EXTINF:2.000000,\na1_seg_00000.m4s\n#EXTINF:1.960000,\na1_seg_00001.m4s\n#EXT-X-ENDLIST\n";
        assert_eq!(
            parse_media_playlist(t),
            vec![
                ("a1_seg_00000.m4s".to_string(), 2.0),
                ("a1_seg_00001.m4s".to_string(), 1.96)
            ]
        );
    }
}
