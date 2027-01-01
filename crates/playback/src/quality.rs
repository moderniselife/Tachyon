//! Picture quality of a play session: the levels a viewer can choose, and the measuring that
//! tells the server (and the player) when the original quality truly can't be kept up.
//!
//! The original file is always the default. Lower levels are a cap on the video bitrate and
//! height that goes through the same decision as any client cap (`ClientProfile`), so what the
//! server's settings allow (a remote bitrate cap, transcoding slots) still applies.
//!
//! The whole path is measured, not only the viewer's line: how fast segments are made (the
//! storage read, ffmpeg), how far ahead of the playhead they are, how long the first one took and
//! what the player says about its stalls. Only a cause that a lower bitrate helps with leads to a
//! step down: a slow storage read costs the same at any quality, so there the viewer is told so
//! instead.

use std::time::{Duration, Instant};

use serde::Serialize;

use crate::decision::Method;
use crate::profile::PlayRequest;

/// One step of the quality ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Original,
    High,
    Medium,
    Low,
}

impl Level {
    pub const LADDER: [Level; 4] = [Level::Original, Level::High, Level::Medium, Level::Low];

    pub fn parse(s: &str) -> Option<Level> {
        match s.trim().to_ascii_lowercase().as_str() {
            "original" => Some(Level::Original),
            "high" => Some(Level::High),
            "medium" => Some(Level::Medium),
            "low" => Some(Level::Low),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Level::Original => "original",
            Level::High => "high",
            Level::Medium => "medium",
            Level::Low => "low",
        }
    }

    /// Video bitrate cap in kbit/s (None: no cap).
    pub fn max_kbps(self) -> Option<i64> {
        match self {
            Level::Original => None,
            Level::High => Some(8000),
            Level::Medium => Some(4000),
            Level::Low => Some(1500),
        }
    }

    /// Tallest picture (None: as the file).
    pub fn max_height(self) -> Option<i32> {
        match self {
            Level::Original => None,
            Level::High => Some(1080),
            Level::Medium => Some(720),
            Level::Low => Some(480),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Level::Original => "Original",
            Level::High => "High (1080p)",
            Level::Medium => "Medium (720p)",
            Level::Low => "Low (480p)",
        }
    }

    /// Whether this level would change anything for a file of this bitrate and height.
    pub fn lowers(self, file_kbps: Option<i64>, file_height: Option<i32>) -> bool {
        if self == Level::Original {
            return false;
        }
        let by_rate = match (self.max_kbps(), file_kbps) {
            (Some(cap), Some(b)) => b > cap,
            // unknown bitrate: offer it (the decision decides)
            (Some(_), None) => true,
            _ => false,
        };
        let by_height = match (self.max_height(), file_height) {
            (Some(cap), Some(h)) => h > cap,
            _ => false,
        };
        by_rate || by_height
    }
}

/// The level a request asks for. `auto` and nothing at all are the original: auto only differs in
/// that the server may advise a step down later.
pub fn requested(req: &PlayRequest) -> Option<Level> {
    req.quality.as_deref().and_then(Level::parse)
}

/// Whether the player lets the server step the quality down by itself.
pub fn is_auto(req: &PlayRequest) -> bool {
    req.quality
        .as_deref()
        .is_some_and(|q| q.trim().eq_ignore_ascii_case("auto"))
}

/// Puts the level's caps on the request's profile (the lower of any cap already there stays).
pub fn apply(req: &mut PlayRequest) {
    let Some(level) = requested(req) else { return };
    let Some(profile) = req.profile.as_mut() else {
        return;
    };
    if let Some(cap) = level.max_kbps() {
        profile.max_bitrate_kbps = Some(match profile.max_bitrate_kbps {
            Some(m) if m > 0 => m.min(cap),
            _ => cap,
        });
    }
    if let Some(h) = level.max_height() {
        profile.max_height = Some(profile.max_height.map_or(h, |m| m.min(h)));
    }
}

/// A level offered for one file.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LevelOption {
    pub id: &'static str,
    pub label: &'static str,
}

/// Which levels make sense for a file, original first. A level that would play the file exactly
/// as it is isn't listed.
pub fn options(file_kbps: Option<i64>, file_height: Option<i32>) -> Vec<LevelOption> {
    Level::LADDER
        .into_iter()
        .filter(|l| *l == Level::Original || l.lowers(file_kbps, file_height))
        .map(|l| LevelOption {
            id: l.id(),
            label: l.label(),
        })
        .collect()
}

/// The level that actually plays: the one asked for, or the original when it changes nothing.
pub fn effective(asked: Option<Level>, file_kbps: Option<i64>, file_height: Option<i32>) -> Level {
    match asked {
        Some(l) if l.lowers(file_kbps, file_height) => l,
        _ => Level::Original,
    }
}

/// The next level down that changes something for this file.
pub fn next_lower(now: Level, file_kbps: Option<i64>, file_height: Option<i32>) -> Option<Level> {
    let at = Level::LADDER.iter().position(|l| *l == now)?;
    Level::LADDER[at + 1..]
        .iter()
        .copied()
        .find(|l| l.lowers(file_kbps, file_height))
}

// ---- measuring ----------------------------------------------------------------------------

/// One media segment as the player asked for it.
#[derive(Debug, Clone, Copy)]
pub struct Sample {
    /// How long the request waited for the segment.
    pub wait: Duration,
    /// How long the segment plays.
    pub dur: Duration,
    /// Segments already made beyond this one when it was asked for.
    pub ahead: usize,
    /// A run of ffmpeg was started for it (the first segment, a seek): the wait includes the
    /// start-up, which says nothing about the steady speed.
    pub cold: bool,
}

/// What the server has seen of a session so far.
#[derive(Debug)]
pub struct Health {
    pub began: Instant,
    pub first_segment: Option<Duration>,
    samples: Vec<Sample>,
    /// (when, stalls, buffering ms) as the player reported them, newest last.
    stalls: Vec<(Instant, u32, u64)>,
    last_total: (u32, u64),
    /// The player's own estimate of its line (kbit/s) and how much it has buffered ahead (ms).
    bandwidth_kbps: Option<u64>,
    buffer_ahead_ms: Option<u64>,
    /// The level that was last advised (so the same advice isn't repeated every report).
    pub advised: Option<Level>,
}

const KEEP_SAMPLES: usize = 12;
/// Stalls older than this don't count.
const STALL_WINDOW: Duration = Duration::from_secs(120);

impl Health {
    pub fn new() -> Self {
        Self {
            began: Instant::now(),
            first_segment: None,
            samples: Vec::new(),
            stalls: Vec::new(),
            last_total: (0, 0),
            bandwidth_kbps: None,
            buffer_ahead_ms: None,
            advised: None,
        }
    }

    pub fn note_segment(&mut self, s: Sample) {
        if self.first_segment.is_none() {
            self.first_segment = Some(self.began.elapsed());
        }
        self.samples.push(s);
        if self.samples.len() > KEEP_SAMPLES {
            self.samples.remove(0);
        }
    }

    /// The player's running totals (stalls, milliseconds spent buffering) since it began.
    pub fn note_client(
        &mut self,
        stalls: u32,
        buffering_ms: u64,
        bandwidth_kbps: Option<u64>,
        buffer_ahead_ms: Option<u64>,
    ) {
        self.bandwidth_kbps = bandwidth_kbps.filter(|b| *b > 0);
        self.buffer_ahead_ms = buffer_ahead_ms;
        let (ps, pb) = self.last_total;
        // a player that restarted its counters starts over
        let (ds, db) = if stalls < ps || buffering_ms < pb {
            (stalls, buffering_ms)
        } else {
            (stalls - ps, buffering_ms - pb)
        };
        self.last_total = (stalls, buffering_ms);
        if ds > 0 || db > 0 {
            self.stalls.push((Instant::now(), ds, db));
        }
        self.stalls.retain(|(t, _, _)| t.elapsed() < STALL_WINDOW);
    }

    fn recent_stalls(&self) -> (u32, u64) {
        self.stalls
            .iter()
            .filter(|(t, _, _)| t.elapsed() < STALL_WINDOW)
            .fold((0, 0), |(a, b), (_, s, ms)| (a + s, b + ms))
    }

    fn steady(&self) -> Vec<Sample> {
        self.samples.iter().copied().filter(|s| !s.cold).collect()
    }
}

impl Default for Health {
    fn default() -> Self {
        Self::new()
    }
}

/// Why a session is struggling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Cause {
    /// Segments are ready ahead of the player and it still stalls: its connection is the limit.
    Connection,
    /// The server makes segments too slowly while converting (processor, or storage under it).
    Server,
    /// The file is copied as it is and the storage it lives on is too slow: lowering the quality
    /// would read the same bytes, so it doesn't help.
    Storage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    None,
    Lower,
    Raise,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Advice {
    pub action: Action,
    /// The level to switch to (for `lower` and `raise`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<Level>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cause: Option<Cause>,
    /// A plain sentence for the player to show.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl Advice {
    pub fn none() -> Self {
        Advice {
            action: Action::None,
            level: None,
            cause: None,
            message: None,
        }
    }
}

/// The highest level whose cap the player's line carries (with a margin), else the lowest that
/// changes anything.
pub fn fit_to_line(
    now: Level,
    bandwidth_kbps: u64,
    file_kbps: Option<i64>,
    file_height: Option<i32>,
) -> Option<Level> {
    let usable = (bandwidth_kbps as f64 * 0.8) as i64;
    let at = Level::LADDER.iter().position(|l| *l == now)?;
    let below: Vec<Level> = Level::LADDER[at + 1..]
        .iter()
        .copied()
        .filter(|l| l.lowers(file_kbps, file_height))
        .collect();
    below
        .iter()
        .copied()
        .find(|l| l.max_kbps().is_some_and(|c| c <= usable))
        .or_else(|| below.last().copied())
}

/// What `assess` needs to know about the session besides its measurements.
#[derive(Debug, Clone, Copy)]
pub struct Context {
    pub method: Method,
    /// The player left the choice to the server (`quality: auto`).
    pub auto: bool,
    /// The level playing now.
    pub level: Level,
    /// The file's bitrate and height.
    pub file_kbps: Option<i64>,
    pub file_height: Option<i32>,
    /// A transcode could start now (a slot is free).
    pub can_transcode: bool,
    /// The current level was chosen by the server (not by the viewer).
    pub lowered_by_server: bool,
    /// What one stream can read from the source (kbit/s), as the server measured it; None when
    /// nothing is measured (then nothing is assumed about the storage).
    pub source: Option<crate::source_fit::SourceStats>,
}

/// A segment is slow when making it took about as long as playing it.
fn slow(s: &Sample) -> bool {
    s.wait.as_secs_f64() >= 0.9 * s.dur.as_secs_f64().max(0.5)
}

fn quick(s: &Sample) -> bool {
    s.wait.as_secs_f64() < 0.25 * s.dur.as_secs_f64().max(0.5)
}

/// A first segment this late is the storage or the converter, whatever the player's line.
const VERY_SLOW_FIRST: Duration = Duration::from_secs(25);
/// Stalls in the window that count as "can't keep up".
const STALLS_TO_ACT: u32 = 2;
const BUFFERING_TO_ACT_MS: u64 = 8_000;
/// Time at a lowered level, without a stall, before offering the way back.
const CALM_BEFORE_RAISE: Duration = Duration::from_secs(8 * 60);
/// A session the server already lowered must play this long before it may be lowered again.
/// Each step down starts a new session (a cold buffer, counters from zero), so without this a
/// thin buffer right after a swap would read as trouble and walk down the ladder.
const SETTLE_AFTER_LOWER: Duration = Duration::from_secs(90);

const STORAGE_SLOW_START: &str =
    "The storage this is kept on can't deliver it fast enough, so it is slow to start. A lower quality would not help, so it stays as it is.";

const LOWER_CONNECTION: &str =
    "Playing in lower quality to keep it smooth (your connection can't keep up with the original).";

pub fn assess(h: &Health, c: &Context) -> Advice {
    if !c.auto {
        return Advice::none();
    }
    let steady = h.steady();
    let last5: Vec<&Sample> = steady.iter().rev().take(5).collect();
    let production_slow = last5.len() >= 3 && last5.iter().filter(|s| slow(s)).count() >= 3;
    let first_very_slow = h.first_segment.is_some_and(|d| d >= VERY_SLOW_FIRST);
    let (stalls, buffering) = h.recent_stalls();
    let struggling = stalls >= STALLS_TO_ACT || buffering >= BUFFERING_TO_ACT_MS;
    // Just swapped by the server: give the new session time to fill its buffer before judging it.
    let settling = c.lowered_by_server && h.began.elapsed() < SETTLE_AFTER_LOWER;
    let ahead = steady.last().map_or(0, |s| s.ahead);
    // The source is measured not to deliver the file's bitrate. Whatever is done with the file
    // afterwards (copied, repackaged, converted, at any quality) every byte of it is still read at
    // playing speed, so a lower quality changes nothing for the storage: only another copy does.
    let source_short = !crate::source_fit::carries(c.file_kbps, c.source.as_ref());

    // A slow start: no segment yet, and the storage is what holds it back. Said early, as it is.
    if h.first_segment.is_none()
        && source_short
        && h.began.elapsed() >= crate::source_fit::Tuning::of(c.source.as_ref()).slow_start_after
    {
        return Advice {
            action: Action::None,
            level: None,
            cause: Some(Cause::Storage),
            message: Some(STORAGE_SLOW_START.into()),
        };
    }

    // The player's own measurement of its line comes first: a line that can't carry the bitrate
    // being played is the limit, whatever the storage does. Only real stalls or buffering confirm
    // it: a thin buffer alone is normal right after a start or a swap, and the player's estimate
    // of its line is noisy (it only measures while it is fetching), so neither steps down alone.
    let playing_kbps = match c.level.max_kbps() {
        Some(cap) => c.file_kbps.map_or(cap, |f| f.min(cap)),
        None => c.file_kbps.unwrap_or(0),
    };
    if let (Some(bw), true) = (h.bandwidth_kbps, playing_kbps > 0) {
        let short = (bw as f64) < playing_kbps as f64 * 1.15;
        if short && struggling && !settling && h.began.elapsed() >= Duration::from_secs(8) {
            if let Some(l) = fit_to_line(c.level, bw, c.file_kbps, c.file_height) {
                if c.can_transcode {
                    return Advice {
                        action: Action::Lower,
                        level: Some(l),
                        cause: Some(Cause::Connection),
                        message: Some(LOWER_CONNECTION.into()),
                    };
                }
            }
        }
    }

    // What is the limit, over the whole path?
    let cause = if production_slow || (first_very_slow && struggling) {
        if c.method == Method::Remux || source_short {
            Some(Cause::Storage)
        } else {
            Some(Cause::Server)
        }
    } else if struggling {
        // The server kept up (or the player didn't tell): its connection is what is short.
        if c.method == Method::Remux && h.first_segment.is_some_and(|d| d >= VERY_SLOW_FIRST) {
            Some(Cause::Storage)
        } else if ahead >= 2 || steady.is_empty() {
            Some(Cause::Connection)
        } else {
            Some(Cause::Server)
        }
    } else {
        None
    };

    if let Some(cause) = cause.filter(|_| !settling) {
        let lower = next_lower(c.level, c.file_kbps, c.file_height);
        return match (cause, lower) {
            (Cause::Storage, _) => Advice {
                action: Action::None,
                level: None,
                cause: Some(cause),
                message: Some(
                    "The storage this is kept on is slow right now. A lower quality would not help, so it stays as it is."
                        .into(),
                ),
            },
            (_, Some(l)) if c.can_transcode => Advice {
                action: Action::Lower,
                level: Some(l),
                cause: Some(cause),
                message: Some(match cause {
                    Cause::Connection => LOWER_CONNECTION,
                    _ => "Playing in lower quality to keep it smooth (the server can't keep up with the original).",
                }
                .into()),
            },
            _ => Advice {
                action: Action::None,
                level: None,
                cause: Some(cause),
                message: None,
            },
        };
    }

    // Back up: only after a calm stretch at a level the server chose, with the server well ahead.
    if c.level != Level::Original
        && c.lowered_by_server
        && h.began.elapsed() >= CALM_BEFORE_RAISE
        && stalls == 0
        && buffering == 0
        && steady.len() >= 5
        && steady.iter().rev().take(5).all(quick)
        && ahead >= 5
    {
        return Advice {
            action: Action::Raise,
            level: Some(Level::Original),
            cause: None,
            message: Some(
                "Playback has been smooth. You can go back to the original quality.".into(),
            ),
        };
    }
    Advice::none()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(wait_ms: u64, ahead: usize, cold: bool) -> Sample {
        Sample {
            wait: Duration::from_millis(wait_ms),
            dur: Duration::from_secs(6),
            ahead,
            cold,
        }
    }

    fn ctx(method: Method) -> Context {
        Context {
            method,
            auto: true,
            level: Level::Original,
            file_kbps: Some(22_000),
            file_height: Some(1080),
            can_transcode: true,
            lowered_by_server: false,
            source: None,
        }
    }

    /// A measured source: one connection gives `kbps`, one connection a stream, no latency data
    /// yet (so the fallback limits apply: 1.3 times the bitrate, eight seconds).
    fn slow_source(kbps: u64) -> crate::source_fit::SourceStats {
        crate::source_fit::SourceStats {
            conn_kbps: kbps,
            lanes: 1,
            p50_ms: None,
            p95_ms: None,
            typical_first_ms: None,
        }
    }

    fn stalled(h: &mut Health) {
        h.note_client(2, 9_000, None, None);
    }

    #[test]
    fn a_healthy_session_is_left_alone() {
        let mut h = Health::new();
        for _ in 0..6 {
            h.note_segment(sample(20, 8, false));
        }
        assert_eq!(assess(&h, &ctx(Method::Remux)).action, Action::None);
    }

    #[test]
    fn stalls_with_segments_waiting_are_the_connection_and_step_down() {
        let mut h = Health::new();
        for _ in 0..6 {
            h.note_segment(sample(20, 8, false));
        }
        stalled(&mut h);
        let a = assess(&h, &ctx(Method::Remux));
        assert_eq!(a.action, Action::Lower);
        assert_eq!(a.cause, Some(Cause::Connection));
        assert_eq!(a.level, Some(Level::High));
        assert!(a.message.is_some());
    }

    #[test]
    fn a_slow_storage_read_is_not_cured_by_a_lower_quality() {
        // a copied 22 Mbit/s file whose segments take as long to make as to play
        let mut h = Health::new();
        h.note_segment(sample(37_000, 0, true));
        for _ in 0..5 {
            h.note_segment(sample(7_000, 0, false));
        }
        stalled(&mut h);
        let a = assess(&h, &ctx(Method::Remux));
        assert_eq!(a.action, Action::None);
        assert_eq!(a.cause, Some(Cause::Storage));
        assert!(a.message.is_some());
    }

    #[test]
    fn a_slow_start_on_a_source_that_cannot_carry_the_file_says_storage_early() {
        // 22 Mbit/s file, the source gives one stream 15 Mbit/s; eight seconds in, no segment
        let mut h = Health::new();
        h.began = Instant::now() - Duration::from_secs(9);
        let mut c = ctx(Method::Remux);
        c.source = Some(slow_source(15_000));
        let a = assess(&h, &c);
        assert_eq!(
            a.action,
            Action::None,
            "a lower quality reads the same bytes"
        );
        assert_eq!(a.cause, Some(Cause::Storage));
        assert!(a.message.is_some());
        // a transcode reads every byte of the file too: the same answer, no step down
        c.method = Method::Transcode;
        let a = assess(&h, &c);
        assert_eq!((a.action, a.cause), (Action::None, Some(Cause::Storage)));
        // not before the wait is over
        h.began = Instant::now() - Duration::from_secs(3);
        assert_eq!(assess(&h, &c).cause, None);
        // not when nothing was measured: today's behaviour
        h.began = Instant::now() - Duration::from_secs(9);
        c.source = None;
        assert_eq!(assess(&h, &c).cause, None);
        // not when the source carries it
        c.source = Some(slow_source(80_000));
        assert_eq!(assess(&h, &c).cause, None);
        // not once the first segment is out
        c.source = Some(slow_source(15_000));
        h.note_segment(sample(9_000, 0, true));
        assert_eq!(assess(&h, &c).cause, None);
    }

    #[test]
    fn a_converter_held_up_by_a_slow_source_is_the_storage_not_the_server() {
        let mut h = Health::new();
        for _ in 0..5 {
            h.note_segment(sample(6_500, 0, false));
        }
        let mut c = ctx(Method::Transcode);
        c.source = Some(slow_source(15_000));
        let a = assess(&h, &c);
        assert_eq!((a.action, a.cause), (Action::None, Some(Cause::Storage)));
    }

    #[test]
    fn a_slow_line_steps_down_to_what_it_carries_even_with_a_slow_storage_read() {
        // 22 Mbit/s remux over a 5 Mbit/s line; the player's own estimate says so
        let mut h = Health::new();
        h.began = Instant::now() - Duration::from_secs(20);
        h.note_segment(sample(30_000, 0, true));
        for _ in 0..4 {
            h.note_segment(sample(7_000, 0, false));
        }
        h.note_client(2, 9_000, Some(5_000), Some(2_000));
        let a = assess(&h, &ctx(Method::Remux));
        assert_eq!(a.action, Action::Lower);
        assert_eq!(a.cause, Some(Cause::Connection));
        assert_eq!(a.level, Some(Level::Medium), "4 Mbit/s fits 80% of 5");
    }

    #[test]
    fn a_thin_buffer_and_a_low_estimate_without_a_stall_do_not_step_down() {
        // what the Apple TV sent: no stalls, no buffering, a short line estimate, a thin buffer
        let mut h = Health::new();
        h.began = Instant::now() - Duration::from_secs(20);
        for _ in 0..5 {
            h.note_segment(sample(800, 1, false));
        }
        h.note_client(0, 0, Some(10_000), Some(2_000));
        assert_eq!(assess(&h, &ctx(Method::Remux)).action, Action::None);
    }

    #[test]
    fn a_session_just_lowered_is_not_lowered_again_until_it_settles() {
        let mut c = ctx(Method::Transcode);
        c.level = Level::High;
        c.lowered_by_server = true;
        let mut h = Health::new();
        for _ in 0..5 {
            h.note_segment(sample(20, 8, false));
        }
        h.note_client(2, 9_000, Some(3_000), Some(1_000));
        assert_eq!(assess(&h, &c).action, Action::None, "still settling");
        h.began = Instant::now() - Duration::from_secs(120);
        assert_eq!(
            assess(&h, &c).action,
            Action::Lower,
            "real stalls after settling"
        );
    }

    #[test]
    fn no_way_back_offer_in_a_fresh_lowered_session() {
        let mut c = ctx(Method::Transcode);
        c.level = Level::High;
        c.lowered_by_server = true;
        let mut h = Health::new();
        for _ in 0..6 {
            h.note_segment(sample(20, 9, false));
        }
        assert_eq!(assess(&h, &c).action, Action::None);
    }

    #[test]
    fn a_fast_line_with_a_thin_buffer_is_left_to_the_other_signals() {
        let mut h = Health::new();
        h.began = Instant::now() - Duration::from_secs(20);
        h.note_client(0, 0, Some(500_000), Some(1_000));
        assert_eq!(assess(&h, &ctx(Method::Remux)).action, Action::None);
    }

    #[test]
    fn a_converter_that_cannot_keep_up_steps_down() {
        let mut h = Health::new();
        for _ in 0..5 {
            h.note_segment(sample(6_500, 0, false));
        }
        let a = assess(&h, &ctx(Method::Transcode));
        assert_eq!(a.action, Action::Lower);
        assert_eq!(a.cause, Some(Cause::Server));
    }

    #[test]
    fn the_viewers_own_choice_is_never_overridden() {
        let mut h = Health::new();
        stalled(&mut h);
        let mut c = ctx(Method::Remux);
        c.auto = false;
        assert_eq!(assess(&h, &c).action, Action::None);
    }

    #[test]
    fn no_step_down_without_a_free_transcode_or_a_level_left() {
        let mut h = Health::new();
        for _ in 0..4 {
            h.note_segment(sample(20, 8, false));
        }
        stalled(&mut h);
        let mut c = ctx(Method::Remux);
        c.can_transcode = false;
        assert_eq!(assess(&h, &c).action, Action::None);
        let mut c = ctx(Method::Transcode);
        c.level = Level::Low;
        assert_eq!(assess(&h, &c).action, Action::None);
    }

    #[test]
    fn a_stretch_without_stalls_offers_the_way_back() {
        let mut h = Health::new();
        h.began = Instant::now() - Duration::from_secs(9 * 60);
        for _ in 0..6 {
            h.note_segment(sample(20, 9, false));
        }
        let mut c = ctx(Method::Transcode);
        c.level = Level::High;
        c.lowered_by_server = true;
        let a = assess(&h, &c);
        assert_eq!(a.action, Action::Raise);
        assert_eq!(a.level, Some(Level::Original));
        c.lowered_by_server = false;
        assert_eq!(
            assess(&h, &c).action,
            Action::None,
            "the viewer's pick stays"
        );
    }

    #[test]
    fn totals_become_changes_and_a_restart_of_the_counters_is_not_negative() {
        let mut h = Health::new();
        h.note_client(1, 2_000, None, None);
        h.note_client(3, 9_000, None, None);
        assert_eq!(h.recent_stalls(), (3, 9_000));
        h.note_client(0, 0, None, None);
        h.note_client(1, 500, None, None);
        assert_eq!(h.recent_stalls(), (4, 9_500));
    }

    #[test]
    fn levels_only_apply_where_they_change_something() {
        assert!(Level::High.lowers(Some(22_000), Some(2160)));
        assert!(!Level::High.lowers(Some(5_000), Some(1080)));
        assert!(Level::Medium.lowers(Some(5_000), Some(1080)));
        let ids: Vec<_> = options(Some(5_000), Some(1080))
            .iter()
            .map(|o| o.id)
            .collect();
        assert_eq!(ids, ["original", "medium", "low"]);
        assert_eq!(
            effective(Some(Level::High), Some(5_000), Some(1080)),
            Level::Original
        );
        assert_eq!(
            next_lower(Level::Original, Some(5_000), Some(1080)),
            Some(Level::Medium)
        );
        assert_eq!(next_lower(Level::Low, Some(5_000), Some(1080)), None);
    }

    #[test]
    fn apply_keeps_a_lower_cap_that_was_already_there() {
        let mut req = PlayRequest {
            quality: Some("medium".into()),
            profile: Some(crate::ClientProfile {
                max_bitrate_kbps: Some(2_000),
                max_height: Some(1080),
                ..Default::default()
            }),
            ..Default::default()
        };
        apply(&mut req);
        let p = req.profile.unwrap();
        assert_eq!(p.max_bitrate_kbps, Some(2_000));
        assert_eq!(p.max_height, Some(720));
        let mut orig = PlayRequest {
            quality: Some("auto".into()),
            profile: Some(Default::default()),
            ..Default::default()
        };
        apply(&mut orig);
        assert_eq!(
            orig.profile.unwrap().max_bitrate_kbps,
            None,
            "auto starts at the original"
        );
    }
}
