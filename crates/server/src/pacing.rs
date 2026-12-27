//! How fast background analysis (trickplay, intro and credits markers, loudness) may go.
//!
//! No fixed number per hour: the next job starts when the last one finishes, unless something
//! says wait. The decision is one pure function, [`decide`], over an [`Inputs`] struct whose
//! clock is injected (a `Duration` since an arbitrary start), so a simulated clock can drive it
//! in tests: a slow source, a burst of 429s, a viewer starting, a busy CPU.
//!
//! What says wait, in the order it is checked:
//! - **Viewers**: anyone watching (a lane may tolerate a couple of players, but never one playing
//!   from the remote source its own reads would come from). Viewers always win.
//! - **Errors**: after errors or timeouts from a source, back off sharply (1, 4, 16, 60 minutes),
//!   then speed up slowly (one step less per good job).
//! - **Requests**: the source's request budget (the one set by hand or learned from 429s):
//!   wait while the provider recently pushed back or the last minute used 80 % of the budget.
//!   The background share inside the budget is enforced by the source itself on every read.
//! - **CPU**: ffmpeg already runs at nice 15; on top of that jobs only run while the cores that
//!   are busy with other work (not low-priority work) leave room: `cores * 0.8 - busy`.
//! - **Reads slow down**: background reads that run at less than half the best speed seen lately.
//! - **Bandwidth**: background traffic stays under half of the measured capacity, except for what
//!   someone is about to watch while nobody is watching: copies can fill that half all night.
//! - **A ceiling** from the settings (`*_per_hour`): blank = none, 0 = off, a number = at most
//!   that many starts an hour.
//!
//! Jobs also give way while they run: [`Lane::run`] drops the job (which kills ffmpeg and with it
//! the reads through `/stream`) within two seconds of a viewer starting or the source being
//! told "too many requests".
//!
//! Everything here is O(1) per decision: a few counters, a 60-slot ring, no queries.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tachyon_api::admin::PaceInfo;

use crate::admin_hooks::Tasks;

/// What a `*_per_hour` setting says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ceiling {
    /// Blank: the server finds its own pace.
    Auto,
    /// 0: the job is off.
    Off,
    /// At most this many starts an hour.
    PerHour(u32),
}

impl Ceiling {
    pub fn from_setting(v: Option<u32>) -> Self {
        match v {
            None => Self::Auto,
            Some(0) => Self::Off,
            Some(n) => Self::PerHour(n),
        }
    }
}

/// What is holding a job back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    Viewers,
    Errors,
    Requests,
    Cpu,
    SlowReads,
    Bandwidth,
    Ceiling,
    Off,
}

impl Limit {
    pub fn code(self) -> &'static str {
        match self {
            Self::Viewers => "viewers",
            Self::Errors => "errors",
            Self::Requests => "requests",
            Self::Cpu => "cpu",
            Self::SlowReads => "slow_reads",
            Self::Bandwidth => "bandwidth",
            Self::Ceiling => "ceiling",
            Self::Off => "off",
        }
    }

    /// In plain words, for the admin panel. `source` names the source for request limits.
    pub fn message(self, source: Option<&str>) -> String {
        let on = |what: &str| match source {
            Some(s) if !s.is_empty() => format!("{s} {what}"),
            _ => format!("the source's {what}"),
        };
        match self {
            Self::Viewers => "Waiting: someone is watching".into(),
            Self::Errors => format!(
                "Backing off: {} had errors",
                source.filter(|s| !s.is_empty()).unwrap_or("the source")
            ),
            Self::Requests => format!("Limited by {}", on("requests")),
            Self::Cpu => "Limited by CPU".into(),
            Self::SlowReads => "Slowed down: reads are slow".into(),
            Self::Bandwidth => "Limited by bandwidth".into(),
            Self::Ceiling => "Held to the per-hour ceiling in Settings".into(),
            Self::Off => "Off in Settings".into(),
        }
    }
}

/// A source's request budget, as far as the pacing cares.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SourceState {
    /// The budget in force (set by hand or learned), requests a minute; `None` = none.
    pub rpm: Option<u32>,
    pub used_last_minute: u32,
    /// The provider said "too many requests" in the last ten minutes.
    pub recently_busy: bool,
    /// The source is failing or very slow (its circuit is open or health is not "healthy").
    pub unhealthy: bool,
    /// Someone is playing from it and it is remote: what a job read from it would be taken from them.
    pub watched: bool,
}

/// Background read speeds, bytes a second.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Bandwidth {
    /// Background bytes over the last minute, per second.
    pub bg_rate: f64,
    /// The best speed background reads reached lately (decays with a six hour half-life).
    pub capacity: Option<f64>,
    /// The speed of the latest background reads; `None` when there were none for five minutes.
    pub recent: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cpu {
    pub cores: usize,
    /// Cores busy with work that isn't low priority; `None` where the OS can't say.
    pub other_busy: Option<f64>,
    /// Background jobs running now (all lanes).
    pub running: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Errors {
    /// How many steps of back-off the source is on (0 = none).
    pub streak: u32,
    pub last_error: Option<Duration>,
}

/// Everything the decision looks at.
#[derive(Debug, Clone, PartialEq)]
pub struct Inputs {
    /// The clock: time since an arbitrary start.
    pub now: Duration,
    pub ceiling: Ceiling,
    pub last_start: Option<Duration>,
    pub last_finish: Option<Duration>,
    pub viewers: usize,
    /// The lane waits while more than this many people are watching.
    pub max_viewers: usize,
    /// Viewers above `max_viewers` slow the lane down (it takes a breather between the steps of
    /// a job, see [`breather`]) instead of holding it back; only a viewer on the source it reads
    /// from (`SourceState::watched`) still does.
    pub slow_for_viewers: bool,
    /// Something someone is about to watch: while nobody is watching, it does not wait for other
    /// background work (copies, previews) to leave it a share of the line.
    pub wanted_next: bool,
    pub source: Option<SourceState>,
    pub bandwidth: Bandwidth,
    pub cpu: Cpu,
    pub errors: Errors,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Go,
    Wait { limit: Limit, retry_in: Duration },
}

/// Background traffic may use this share of the measured capacity.
pub const BANDWIDTH_SHARE: f64 = 0.5;
/// Reads below this share of the best recent speed count as slowed down.
pub const SLOW_BELOW: f64 = 0.5;
/// Share of the cores background work may count on, less what other work uses.
pub const CPU_SHARE: f64 = 0.8;
/// Most jobs at once, across the three lanes.
pub const MAX_PARALLEL: usize = 3;
/// Share of a source's budget that, once spent in the last minute, holds new jobs back.
pub const REQUESTS_USED: f64 = 0.8;
/// A breath between two jobs of one lane.
pub const MIN_GAP: Duration = Duration::from_secs(1);
const VIEWER_POLL: Duration = Duration::from_secs(15);
const ERROR_BASE: Duration = Duration::from_secs(60);
const ERROR_MAX: Duration = Duration::from_secs(3600);
/// Steps of error back-off (1, 4, 16, 60 minutes, then it stays at an hour).
const MAX_STREAK: u32 = 8;

/// How long a lane that slows down (rather than stops) for viewers rests between two steps of a
/// job, for each person watching: one viewer 20 seconds, two 40, three or more a minute. A sheet
/// of previews takes a minute or more to read, so this at least halves what the job takes from
/// the server while somebody is watching, and costs nothing when nobody is.
pub fn breather(viewers: usize) -> Duration {
    Duration::from_secs(20 * viewers.min(3) as u64)
}

/// How long to stay away after the `streak`th error step: 1, 4, 16 minutes, then an hour.
pub fn error_backoff(streak: u32) -> Duration {
    if streak == 0 {
        return Duration::ZERO;
    }
    let mult = 4u64.saturating_pow((streak - 1).min(6));
    ERROR_BASE
        .checked_mul(mult.min(u32::MAX as u64) as u32)
        .unwrap_or(ERROR_MAX)
        .min(ERROR_MAX)
}

/// How many jobs may run at once, given the cores and what other work keeps busy.
pub fn cpu_allowed(cores: usize, other_busy: Option<f64>) -> usize {
    let room = cores.max(1) as f64 * CPU_SHARE - other_busy.unwrap_or(0.0);
    ((room + 0.5).floor().max(0.0) as usize).min(MAX_PARALLEL)
}

/// About how long `waiting` items take at `per_hour` items an hour. `None` when nothing is
/// getting done (no honest estimate); zero when nothing waits.
pub fn eta_secs(waiting: u64, per_hour: Option<f64>) -> Option<u64> {
    if waiting == 0 {
        return Some(0);
    }
    let rate = per_hour.filter(|r| *r >= 0.5)?;
    Some((waiting as f64 / rate * 3600.0).min(10.0 * 365.0 * 86_400.0) as u64)
}

fn wait(limit: Limit, retry_in: Duration) -> Decision {
    Decision::Wait { limit, retry_in }
}

/// Whether a job may start now, and if not, what holds it and when to look again. Pure.
pub fn decide(i: &Inputs) -> Decision {
    if i.ceiling == Ceiling::Off {
        return wait(Limit::Off, Duration::from_secs(3600));
    }
    if (i.viewers > i.max_viewers && !i.slow_for_viewers) || i.source.is_some_and(|s| s.watched) {
        return wait(Limit::Viewers, VIEWER_POLL);
    }
    if let Some(last) = i.errors.last_error {
        let until = last + error_backoff(i.errors.streak);
        if i.errors.streak > 0 && i.now < until {
            return wait(Limit::Errors, until - i.now);
        }
    }
    if let Some(s) = &i.source {
        if s.recently_busy {
            return wait(Limit::Requests, Duration::from_secs(30));
        }
        if let Some(rpm) = s.rpm {
            if f64::from(s.used_last_minute) >= f64::from(rpm) * REQUESTS_USED {
                return wait(Limit::Requests, Duration::from_secs(10));
            }
        }
    }
    if i.cpu.running >= cpu_allowed(i.cpu.cores, i.cpu.other_busy) {
        return wait(Limit::Cpu, Duration::from_secs(20));
    }
    if let (Some(cap), recent) = (i.bandwidth.capacity, i.bandwidth.recent) {
        if cap > 0.0 && !(i.wanted_next && i.viewers == 0) {
            let allowed = cap * BANDWIDTH_SHARE;
            if i.bandwidth.bg_rate > allowed {
                // idle for as long as it takes the last minute's average to fall to the share
                let secs = ((i.bandwidth.bg_rate / allowed - 1.0) * 60.0).clamp(1.0, 60.0);
                return wait(Limit::Bandwidth, Duration::from_secs_f64(secs));
            }
            if let Some(r) = recent.filter(|r| *r > 0.0 && *r < cap * SLOW_BELOW) {
                let secs = ((cap / r) * 15.0).min(150.0);
                return wait(Limit::SlowReads, Duration::from_secs_f64(secs));
            }
        }
    }
    if let (Ceiling::PerHour(n), Some(start)) = (i.ceiling, i.last_start) {
        let next = start + Duration::from_secs_f64(3600.0 / f64::from(n));
        if i.now < next {
            return wait(Limit::Ceiling, next - i.now);
        }
    }
    if let Some(done) = i.last_finish {
        if i.now < done + MIN_GAP {
            return wait(Limit::Ceiling, done + MIN_GAP - i.now);
        }
    }
    Decision::Go
}

// ---- errors ---------------------------------------------------------------------------------

/// A source's back-off. Errors within 15 seconds of each other are one burst.
#[derive(Debug, Clone, Copy, Default)]
pub struct ErrorState {
    streak: u32,
    last_error: Option<Duration>,
}

impl ErrorState {
    pub fn error(&mut self, now: Duration) {
        if self
            .last_error
            .is_some_and(|t| self.streak > 0 && now.saturating_sub(t) < Duration::from_secs(15))
        {
            return;
        }
        self.streak = (self.streak + 1).min(MAX_STREAK);
        self.last_error = Some(now);
    }

    /// A job read fine: one step less back-off, so speeding up takes as many good jobs as there
    /// were steps.
    pub fn success(&mut self) {
        self.streak = self.streak.saturating_sub(1);
    }

    pub fn view(&self) -> Errors {
        Errors {
            streak: self.streak,
            last_error: self.last_error,
        }
    }
}

// ---- bandwidth ------------------------------------------------------------------------------

const CAPACITY_HALF_LIFE: f64 = 6.0 * 3600.0;
const RECENT_FOR: Duration = Duration::from_secs(300);

/// Measures how fast background reads go: bytes in the last minute (a 60-slot ring) and the
/// speed of the latest reads and the best of them. Memory never grows.
#[derive(Debug)]
pub struct BwMeter {
    slots: [u64; 60],
    newest: u64,
    started: bool,
    smooth: Option<f64>,
    last_sample: Option<Duration>,
    capacity: f64,
    capacity_at: Duration,
}

impl Default for BwMeter {
    fn default() -> Self {
        Self {
            slots: [0; 60],
            newest: 0,
            started: false,
            smooth: None,
            last_sample: None,
            capacity: 0.0,
            capacity_at: Duration::ZERO,
        }
    }
}

impl BwMeter {
    fn advance(&mut self, now: Duration) {
        let sec = now.as_secs();
        if !self.started {
            self.started = true;
            self.newest = sec;
            return;
        }
        if sec <= self.newest {
            return;
        }
        let steps = (sec - self.newest).min(60);
        for k in 1..=steps {
            self.slots[((self.newest + k) % 60) as usize] = 0;
        }
        self.newest = sec;
    }

    /// A background read of `bytes` that took `took` (waiting for the source included).
    pub fn record(&mut self, now: Duration, bytes: u64, took: Duration) {
        self.advance(now);
        self.slots[(self.newest % 60) as usize] += bytes;
        // tiny or instant reads say nothing about speed
        if bytes < 64 * 1024 || took < Duration::from_millis(5) {
            return;
        }
        let sample = bytes as f64 / took.as_secs_f64();
        let smooth = match self.smooth {
            Some(s)
                if self
                    .last_sample
                    .is_some_and(|t| now.saturating_sub(t) < RECENT_FOR) =>
            {
                s * 0.7 + sample * 0.3
            }
            _ => sample,
        };
        self.smooth = Some(smooth);
        self.last_sample = Some(now);
        let decayed = self.capacity
            * 0.5f64.powf(now.saturating_sub(self.capacity_at).as_secs_f64() / CAPACITY_HALF_LIFE);
        self.capacity = decayed.max(smooth);
        self.capacity_at = now;
    }

    pub fn snapshot(&mut self, now: Duration) -> Bandwidth {
        self.advance(now);
        let bg_rate = self.slots.iter().sum::<u64>() as f64 / 60.0;
        let capacity = (self.capacity > 0.0).then(|| {
            self.capacity
                * 0.5f64
                    .powf(now.saturating_sub(self.capacity_at).as_secs_f64() / CAPACITY_HALF_LIFE)
        });
        let recent = self
            .last_sample
            .filter(|t| now.saturating_sub(*t) < RECENT_FOR)
            .and(self.smooth);
        Bandwidth {
            bg_rate,
            capacity,
            recent,
        }
    }
}

/// The meter shared by the `/stream` handler (which records) and the pacing (which reads).
pub struct BgMeter {
    start: tokio::time::Instant,
    inner: Mutex<BwMeter>,
}

impl Default for BgMeter {
    fn default() -> Self {
        Self {
            start: tokio::time::Instant::now(),
            inner: Mutex::new(BwMeter::default()),
        }
    }
}

impl BgMeter {
    pub fn now(&self) -> Duration {
        self.start.elapsed()
    }

    pub fn record(&self, bytes: u64, took: Duration) {
        let now = self.now();
        self.inner.lock().unwrap().record(now, bytes, took);
    }

    fn snapshot(&self) -> Bandwidth {
        let now = self.now();
        self.inner.lock().unwrap().snapshot(now)
    }
}

// ---- cpu ------------------------------------------------------------------------------------

/// (busy without low-priority work, total) jiffies from the first line of `/proc/stat`.
/// Work at a lowered priority (`nice`, like our ffmpeg) is left out of "busy": it never
/// takes anything from the work that matters.
pub fn parse_stat(stat: &str) -> Option<(u64, u64)> {
    let mut it = stat.lines().next()?.split_whitespace();
    if it.next()? != "cpu" {
        return None;
    }
    let v: Vec<u64> = it.filter_map(|x| x.parse().ok()).collect();
    if v.len() < 4 {
        return None;
    }
    let g = |i: usize| v.get(i).copied().unwrap_or(0);
    let busy = g(0) + g(2) + g(5) + g(6) + g(7);
    let total = v.iter().take(8).sum();
    Some((busy, total))
}

/// Cores busy between two readings.
pub fn busy_cores(prev: (u64, u64), now: (u64, u64), cores: usize) -> Option<f64> {
    let total = now.1.checked_sub(prev.1).filter(|t| *t > 0)?;
    let busy = now.0.saturating_sub(prev.0);
    Some((busy as f64 / total as f64 * cores as f64).clamp(0.0, cores as f64))
}

struct CpuSampler {
    cores: usize,
    last: Option<(Instant, (u64, u64))>,
    busy: Option<f64>,
}

impl CpuSampler {
    fn new() -> Self {
        Self {
            cores: std::thread::available_parallelism().map_or(1, |n| n.get()),
            last: None,
            busy: None,
        }
    }

    /// Looks at `/proc/stat` at most every two seconds; elsewhere the answer stays unknown.
    fn read(&mut self) -> (usize, Option<f64>) {
        let due = self
            .last
            .is_none_or(|(t, _)| t.elapsed() >= Duration::from_secs(2));
        if due {
            if let Some(cur) = std::fs::read_to_string("/proc/stat")
                .ok()
                .and_then(|s| parse_stat(&s))
            {
                if let Some((_, prev)) = self.last {
                    self.busy = busy_cores(prev, cur, self.cores).or(self.busy);
                }
                self.last = Some((Instant::now(), cur));
            }
        }
        (self.cores, self.busy)
    }
}

// ---- running it -----------------------------------------------------------------------------

/// How a source is doing, looked up by name.
pub type SourceLookup = Arc<dyn Fn(&str) -> Option<SourceState> + Send + Sync>;

/// How many people are watching.
pub type Viewers = Arc<dyn Fn() -> usize + Send + Sync>;

/// How a job ended, for the error back-off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    /// Failed, and the source is the likely reason (timeout, "too many requests", unhealthy).
    SourceError,
    /// Failed for a reason of its own (a broken file): says nothing about the source.
    FileError,
}

/// What the lanes share: the meter, the CPU reading, who is running, each source's back-off.
pub struct Pacing {
    meter: Arc<BgMeter>,
    cpu: Mutex<CpuSampler>,
    running: AtomicUsize,
    errors: Mutex<HashMap<String, ErrorState>>,
    viewers: Viewers,
    sources: SourceLookup,
    tasks: Arc<Tasks>,
}

struct Running<'a>(&'a AtomicUsize);

impl<'a> Running<'a> {
    fn new(n: &'a AtomicUsize) -> Self {
        n.fetch_add(1, Ordering::Relaxed);
        Self(n)
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Pacing {
    pub fn new(
        meter: Arc<BgMeter>,
        viewers: Viewers,
        sources: SourceLookup,
        tasks: Arc<Tasks>,
    ) -> Arc<Self> {
        Arc::new(Self {
            meter,
            cpu: Mutex::new(CpuSampler::new()),
            running: AtomicUsize::new(0),
            errors: Mutex::new(HashMap::new()),
            viewers,
            sources,
            tasks,
        })
    }

    /// Shows a job that is switched off (a ceiling of 0) in the admin panel.
    pub fn show_off(&self, kind: &'static str) {
        self.tasks.set_pace(
            kind,
            PaceInfo {
                mode: "off".into(),
                state: "off".into(),
                limit: Some(Limit::Off.code().into()),
                message: Limit::Off.message(None),
                ..Default::default()
            },
        );
    }

    pub fn lane(
        self: &Arc<Self>,
        kind: &'static str,
        ceiling: Ceiling,
        max_viewers: usize,
    ) -> Lane {
        Lane {
            p: self.clone(),
            kind,
            ceiling,
            max_viewers,
            last_start: None,
            last_finish: None,
            last_limit: None,
            starts: VecDeque::new(),
            io_only: false,
            slow_for_viewers: false,
        }
    }

    fn error_state(&self, source: Option<&str>) -> Errors {
        self.errors
            .lock()
            .unwrap()
            .get(source.unwrap_or(""))
            .map(ErrorState::view)
            .unwrap_or_default()
    }
}

/// One kind of job (trickplay, markers or loudness) and its own timing.
pub struct Lane {
    p: Arc<Pacing>,
    kind: &'static str,
    ceiling: Ceiling,
    max_viewers: usize,
    last_start: Option<Duration>,
    last_finish: Option<Duration>,
    last_limit: Option<Limit>,
    /// When jobs started in the last hour (capped), for the pace shown in the admin panel.
    starts: VecDeque<Duration>,
    /// Jobs that wait on a source's reads, not on the CPU (copies): the CPU limit does not apply.
    io_only: bool,
    /// Viewers on other sources slow the lane down instead of stopping it (see [`breather`]).
    slow_for_viewers: bool,
}

/// How a running job asks how long to rest between two of its steps.
#[derive(Clone)]
pub struct Breather(Arc<Pacing>);

impl Breather {
    /// How long to rest now: nothing while nobody is watching.
    pub fn pause(&self) -> Duration {
        breather((self.0.viewers)())
    }
}

/// Most start times kept for the pace shown.
const STARTS_KEPT: usize = 10_000;

/// A season someone is watching is worked through at least this fast, whatever the ceiling.
const WATCHED_GAP: Duration = Duration::from_secs(30);
/// How often a running job checks whether it must give way.
const WATCH_EVERY: Duration = Duration::from_secs(2);

impl Lane {
    /// A lane for jobs that only move bytes (copies to local disk): the CPU is not what limits
    /// them, so a busy CPU does not hold them back. Everything else still applies.
    pub fn io_only(mut self) -> Self {
        self.io_only = true;
        self
    }

    /// A lane whose jobs are made of steps that can be picked up again where they stopped (the
    /// preview sheets): viewers watching other sources do not stop it, the job rests between steps
    /// instead (see [`Lane::breather`]). Somebody watching from the source the job reads still
    /// stops it, as everywhere else.
    pub fn slow_for_viewers(mut self) -> Self {
        self.slow_for_viewers = true;
        self
    }

    /// Asks how long a job of this lane rests between two steps while people are watching.
    pub fn breather(&self) -> Breather {
        Breather(self.p.clone())
    }

    /// Whether a job may start now, without waiting: for a worker that has its own loop. When
    /// not, says what holds it (and the lane shows it as waiting).
    pub fn check(&mut self, source: Option<&str>, boost: bool) -> Decision {
        let d = decide(&self.inputs(source, boost));
        match d {
            Decision::Go => self.note(None, source),
            Decision::Wait { limit, .. } => self.note(Some(limit), source),
        }
        d
    }

    /// A job started (after `check` said go): counts the start, for the pace and the gap.
    pub fn started(&mut self) {
        let now = self.p.meter.now();
        self.last_start = Some(now);
        self.starts.push_back(now);
        if self.starts.len() > STARTS_KEPT {
            self.starts.pop_front();
        }
    }

    fn inputs(&self, source: Option<&str>, boost: bool) -> Inputs {
        let now = self.p.meter.now();
        let (cores, other_busy) = self.p.cpu.lock().unwrap().read();
        let (cores, other_busy, running) = if self.io_only {
            (MAX_PARALLEL * 2, None, 0)
        } else {
            (cores, other_busy, self.p.running.load(Ordering::Relaxed))
        };
        let mut ceiling = self.ceiling;
        if let (true, Ceiling::PerHour(n)) = (boost, ceiling) {
            if 3600.0 / f64::from(n) > WATCHED_GAP.as_secs_f64() {
                ceiling = Ceiling::PerHour(3600 / WATCHED_GAP.as_secs() as u32);
            }
        }
        Inputs {
            now,
            ceiling,
            last_start: self.last_start,
            last_finish: self.last_finish,
            viewers: (self.p.viewers)(),
            max_viewers: self.max_viewers,
            slow_for_viewers: self.slow_for_viewers,
            wanted_next: boost,
            source: source.and_then(|s| (self.p.sources)(s)),
            bandwidth: self.p.meter.snapshot(),
            cpu: Cpu {
                cores,
                other_busy,
                running,
            },
            errors: self.p.error_state(source),
        }
    }

    /// Waits until a job may start. `source` is where its reads go; `boost` (something someone
    /// is about to watch) lifts a slow ceiling to one job every 30 seconds.
    pub async fn wait_turn(&mut self, source: Option<&str>, boost: bool) {
        loop {
            match decide(&self.inputs(source, boost)) {
                Decision::Go => {
                    self.note(None, source);
                    return;
                }
                Decision::Wait { limit, retry_in } => {
                    self.note(Some(limit), source);
                    tokio::time::sleep(
                        retry_in.clamp(Duration::from_secs(1), Duration::from_secs(30)),
                    )
                    .await;
                }
            }
        }
    }

    /// Tells the admin panel how this lane is doing.
    fn publish(&mut self, state: &str, limit: Option<Limit>, message: String) {
        let now = self.p.meter.now();
        while self
            .starts
            .front()
            .is_some_and(|t| now.saturating_sub(*t) > Duration::from_secs(3600))
        {
            self.starts.pop_front();
        }
        // a server that started minutes ago has not had an hour to show
        let window = now.as_secs_f64().clamp(300.0, 3600.0);
        let (mode, ceiling_per_hour) = match self.ceiling {
            Ceiling::Auto => ("automatic", None),
            Ceiling::Off => ("off", None),
            Ceiling::PerHour(n) => ("ceiling", Some(n)),
        };
        self.p.tasks.set_pace(
            self.kind,
            PaceInfo {
                mode: mode.into(),
                ceiling_per_hour,
                state: state.into(),
                limit: limit.map(|l| l.code().into()),
                message,
                // Nothing has started since the server did: that is not "0 an hour", there is
                // just no pace to show yet (a lane held back from the start would say "about 0
                // an hour" for as long as it waits).
                per_hour: (!self.starts.is_empty() || now >= Duration::from_secs(3600))
                    .then(|| (self.starts.len() as f64 * 3600.0 / window * 10.0).round() / 10.0),
                backlog: None,
            },
        );
    }

    /// Nothing to analyse right now (the loop is looking again later).
    pub fn idle(&mut self) {
        self.last_limit = None;
        self.publish("idle", None, "Idle: nothing waiting".into());
    }

    fn note(&mut self, limit: Option<Limit>, source: Option<&str>) {
        if let Some(l) = limit {
            self.publish("waiting", Some(l), l.message(source));
        }
        if self.last_limit != limit {
            self.last_limit = limit;
            match limit {
                Some(l) => tracing::debug!(lane = self.kind, "pacing: {}", l.message(source)),
                None => tracing::debug!(lane = self.kind, "pacing: going"),
            }
        }
    }

    /// Runs one job. It is dropped (killing ffmpeg and with it the reads) within two seconds
    /// of a viewer starting or the source being told "too many requests"; then this gives
    /// `None` and nothing is counted against the source.
    pub async fn run<T>(
        &mut self,
        source: Option<&str>,
        job: impl Future<Output = T>,
    ) -> Option<T> {
        let now = self.p.meter.now();
        self.last_start = Some(now);
        self.starts.push_back(now);
        if self.starts.len() > STARTS_KEPT {
            self.starts.pop_front();
        }
        self.publish("running", None, "Running".into());
        let _running = Running::new(&self.p.running);
        let watch = async {
            loop {
                tokio::time::sleep(WATCH_EVERY).await;
                if (self.p.viewers)() > self.max_viewers && !self.slow_for_viewers {
                    return Limit::Viewers;
                }
                let state = source.and_then(|s| (self.p.sources)(s));
                if state.is_some_and(|s| s.watched) {
                    return Limit::Viewers;
                }
                if state.is_some_and(|s| s.recently_busy) {
                    return Limit::Requests;
                }
            }
        };
        let r = tokio::select! {
            r = job => Some(r),
            l = watch => {
                tracing::info!(lane = self.kind, "pacing: stopped a job to give way ({})", l.message(source));
                None
            }
        };
        if r.is_none() {
            self.last_finish = Some(self.p.meter.now());
            self.p.tasks.note_stopped(self.kind);
        }
        r
    }

    /// Tells the pacing how a job ended.
    pub fn done(&mut self, source: Option<&str>, outcome: Outcome) {
        let now = self.p.meter.now();
        self.last_finish = Some(now);
        {
            let mut errors = self.p.errors.lock().unwrap();
            let st = errors.entry(source.unwrap_or("").to_owned()).or_default();
            match outcome {
                Outcome::Ok => {
                    st.success();
                    self.p.tasks.note_made(self.kind);
                }
                Outcome::SourceError => st.error(now),
                Outcome::FileError => {}
            }
        }
        self.publish("idle", None, "Ready for the next one".into());
    }

    /// A failed job: a source error when it timed out or the source is pushing back or failing.
    pub fn classify(&self, source: Option<&str>, error: &str) -> Outcome {
        let s = source.and_then(|s| (self.p.sources)(s));
        if error.contains("timed out") || s.is_some_and(|s| s.recently_busy || s.unhealthy) {
            Outcome::SourceError
        } else {
            Outcome::FileError
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: fn(u64) -> Duration = Duration::from_secs;

    fn idle(now: u64) -> Inputs {
        Inputs {
            slow_for_viewers: false,
            now: S(now),
            ceiling: Ceiling::Auto,
            last_start: None,
            last_finish: None,
            viewers: 0,
            max_viewers: 0,
            wanted_next: false,
            source: None,
            bandwidth: Bandwidth::default(),
            cpu: Cpu {
                cores: 8,
                other_busy: Some(0.5),
                running: 0,
            },
            errors: Errors::default(),
        }
    }

    fn limit(i: &Inputs) -> Option<Limit> {
        match decide(i) {
            Decision::Go => None,
            Decision::Wait { limit, .. } => Some(limit),
        }
    }

    #[test]
    fn nothing_in_the_way_goes() {
        assert_eq!(decide(&idle(100)), Decision::Go);
    }

    #[test]
    fn ceilings_blank_zero_and_a_number() {
        assert_eq!(Ceiling::from_setting(None), Ceiling::Auto);
        assert_eq!(Ceiling::from_setting(Some(0)), Ceiling::Off);
        assert_eq!(Ceiling::from_setting(Some(12)), Ceiling::PerHour(12));
        let mut i = idle(1000);
        i.ceiling = Ceiling::Off;
        assert_eq!(limit(&i), Some(Limit::Off));
        // 12 an hour: one start every five minutes
        i.ceiling = Ceiling::PerHour(12);
        i.last_start = Some(S(900));
        i.last_finish = Some(S(950));
        assert_eq!(
            decide(&i),
            Decision::Wait {
                limit: Limit::Ceiling,
                retry_in: S(200)
            }
        );
        i.now = S(1200);
        assert_eq!(decide(&i), Decision::Go);
        // blank: the next job starts when the last one ended (after a breath)
        i.ceiling = Ceiling::Auto;
        i.now = S(951);
        i.last_start = Some(S(900));
        assert_eq!(decide(&i), Decision::Go);
        i.now = S(950) + Duration::from_millis(100);
        assert_eq!(limit(&i), Some(Limit::Ceiling));
    }

    #[test]
    fn viewers_come_first_and_lanes_may_tolerate_a_few() {
        let mut i = idle(10);
        i.viewers = 1;
        assert_eq!(limit(&i), Some(Limit::Viewers));
        i.max_viewers = 2;
        assert_eq!(limit(&i), None);
        i.viewers = 3;
        assert_eq!(limit(&i), Some(Limit::Viewers));
        // viewers beat every other reason
        i.cpu.other_busy = Some(100.0);
        i.errors = Errors {
            streak: 3,
            last_error: Some(S(5)),
        };
        assert_eq!(limit(&i), Some(Limit::Viewers));
    }

    #[test]
    fn no_lane_reads_from_a_remote_source_someone_is_playing_from() {
        let mut i = idle(10);
        i.viewers = 1;
        i.max_viewers = 2;
        i.source = Some(SourceState::default());
        assert_eq!(limit(&i), None, "they play from somewhere else");
        i.source = Some(SourceState {
            watched: true,
            ..Default::default()
        });
        assert_eq!(limit(&i), Some(Limit::Viewers));
    }

    #[tokio::test(start_paused = true)]
    async fn a_job_a_viewer_is_tolerated_by_still_leaves_their_source() {
        let watched = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let w = watched.clone();
        let p = Pacing::new(
            Arc::new(BgMeter::default()),
            Arc::new(|| 1),
            Arc::new(move |_| {
                Some(SourceState {
                    watched: w.load(Ordering::Relaxed),
                    ..Default::default()
                })
            }),
            Arc::new(Tasks::default()),
        );
        let mut lane = p.lane("markers", Ceiling::Auto, 2);
        assert_eq!(lane.run(Some("dav"), async { 5 }).await, Some(5));
        tokio::spawn(async move {
            tokio::time::sleep(S(7)).await;
            watched.store(true, Ordering::Relaxed);
        });
        let t = tokio::time::Instant::now();
        let r = lane.run(Some("dav"), tokio::time::sleep(S(600))).await;
        assert!(r.is_none());
        assert!(t.elapsed() <= S(10), "took {:?} to give way", t.elapsed());
    }

    #[test]
    fn what_someone_watches_next_does_not_wait_behind_copies_at_night() {
        let mut i = idle(10);
        // copies and previews fill the background's share
        i.bandwidth = Bandwidth {
            bg_rate: 6.8e6,
            capacity: Some(9e6),
            recent: Some(3.4e6),
        };
        assert_eq!(limit(&i), Some(Limit::Bandwidth));
        i.wanted_next = true;
        assert_eq!(limit(&i), None);
        // someone watching from elsewhere on the same line: back to the share
        i.viewers = 1;
        i.max_viewers = 2;
        assert_eq!(limit(&i), Some(Limit::Bandwidth));
        // and a provider that pushes back is still obeyed
        i.viewers = 0;
        i.source = Some(SourceState {
            recently_busy: true,
            ..Default::default()
        });
        assert_eq!(limit(&i), Some(Limit::Requests));
    }

    #[test]
    fn busy_cpu_holds_jobs_back() {
        let mut i = idle(10);
        // 8 cores: three jobs at most, whatever is free
        i.cpu.running = 2;
        assert_eq!(decide(&i), Decision::Go);
        i.cpu.running = 3;
        assert_eq!(limit(&i), Some(Limit::Cpu));
        // other work using nearly all of them: nothing starts, even when nothing runs
        i.cpu.running = 0;
        i.cpu.other_busy = Some(6.9);
        assert_eq!(limit(&i), Some(Limit::Cpu));
        // some room: one job
        i.cpu.other_busy = Some(5.5);
        assert_eq!(decide(&i), Decision::Go);
        i.cpu.running = 1;
        assert_eq!(limit(&i), Some(Limit::Cpu));
        // one core machine that is idle still runs one job; a half busy one waits
        assert_eq!(cpu_allowed(1, Some(0.0)), 1);
        assert_eq!(cpu_allowed(1, Some(0.5)), 0);
        // unknown load (not Linux): only the cores count
        assert_eq!(cpu_allowed(4, None), 3);
        assert_eq!(cpu_allowed(2, None), 2);
    }

    #[test]
    fn a_source_near_its_budget_or_pushing_back_waits() {
        let mut i = idle(10);
        i.source = Some(SourceState {
            rpm: Some(100),
            used_last_minute: 79,
            ..Default::default()
        });
        assert_eq!(decide(&i), Decision::Go);
        i.source.as_mut().unwrap().used_last_minute = 80;
        assert_eq!(limit(&i), Some(Limit::Requests));
        // no budget known: nothing to wait for
        i.source = Some(SourceState {
            rpm: None,
            used_last_minute: 5000,
            ..Default::default()
        });
        assert_eq!(decide(&i), Decision::Go);
        i.source.as_mut().unwrap().recently_busy = true;
        assert_eq!(limit(&i), Some(Limit::Requests));
    }

    #[test]
    fn error_backoff_is_sharp_and_capped() {
        assert_eq!(error_backoff(0), S(0));
        assert_eq!(error_backoff(1), S(60));
        assert_eq!(error_backoff(2), S(240));
        assert_eq!(error_backoff(3), S(960));
        assert_eq!(error_backoff(4), S(3600));
        assert_eq!(error_backoff(MAX_STREAK), S(3600));
    }

    #[test]
    fn bandwidth_stays_under_half_and_backs_off_when_reads_slow() {
        let mut i = idle(10);
        i.bandwidth = Bandwidth {
            bg_rate: 4e6,
            capacity: Some(10e6),
            recent: Some(9e6),
        };
        assert_eq!(decide(&i), Decision::Go);
        i.bandwidth.bg_rate = 6e6;
        assert_eq!(limit(&i), Some(Limit::Bandwidth));
        i.bandwidth.bg_rate = 1e6;
        i.bandwidth.recent = Some(3e6);
        assert_eq!(limit(&i), Some(Limit::SlowReads));
        // no recent reads: nothing says slow
        i.bandwidth.recent = None;
        assert_eq!(decide(&i), Decision::Go);
        // nothing measured yet: the first job goes and measures
        i.bandwidth = Bandwidth::default();
        assert_eq!(decide(&i), Decision::Go);
    }

    #[test]
    fn meter_measures_a_minute_and_forgets() {
        let mut m = BwMeter::default();
        // 8 MB in one second, ten times over ten seconds
        for t in 0..10 {
            m.record(S(t), 8 << 20, S(1));
        }
        let b = m.snapshot(S(10));
        assert!((b.bg_rate - 10.0 * (8 << 20) as f64 / 60.0).abs() < 1.0);
        assert!((b.capacity.unwrap() / (8 << 20) as f64 - 1.0).abs() < 1e-3);
        assert!(b.recent.is_some());
        // a minute later the traffic is gone, the best speed is still known
        let b = m.snapshot(S(75));
        assert_eq!(b.bg_rate, 0.0);
        assert!(b.capacity.unwrap() > 7e6);
        assert!(b.recent.is_some());
        // five minutes without a read: the latest speed is stale
        assert_eq!(m.snapshot(S(400)).recent, None);
        // six hours later the best speed has halved
        let b = m.snapshot(S(400 + 6 * 3600));
        assert!((b.capacity.unwrap() / (8 << 20) as f64 - 0.5).abs() < 0.01);
        // tiny reads count as traffic but not as a speed
        let mut m = BwMeter::default();
        m.record(S(1), 1000, Duration::from_millis(1));
        assert_eq!(m.snapshot(S(1)).capacity, None);
    }

    #[test]
    fn cpu_reading_leaves_out_low_priority_work() {
        // user nice system idle iowait irq softirq steal
        let a = parse_stat("cpu  100 0 100 800 0 0 0 0\ncpu0 1 2 3").unwrap();
        // the next reading: our ffmpeg (nice) used 400 jiffies, others 100 user, 600 idle
        let b = parse_stat("cpu  200 400 100 1400 0 0 0 0").unwrap();
        let busy = busy_cores(a, b, 8).unwrap();
        // 100 of 1100 jiffies were other work: 8 * 100/1100
        assert!((busy - 8.0 * 100.0 / 1100.0).abs() < 1e-9);
        assert_eq!(busy_cores(a, a, 8), None);
        assert_eq!(parse_stat("nonsense"), None);
    }

    #[test]
    fn the_estimate_follows_the_pace() {
        assert_eq!(eta_secs(0, None), Some(0));
        assert_eq!(eta_secs(0, Some(0.0)), Some(0));
        // 2,300 at 48 an hour: two days
        assert_eq!(eta_secs(2300, Some(48.0)), Some(172_500));
        // nothing is getting done: no honest estimate
        assert_eq!(eta_secs(2300, Some(0.0)), None);
        assert_eq!(eta_secs(2300, None), None);
        assert!(eta_secs(u64::MAX / 2, Some(1.0)).unwrap() <= 315_360_000);
    }

    // ---- simulated clock ---------------------------------------------------------------

    /// A world that answers the pacing and lets it run jobs on a simulated clock. `job_secs`
    /// is how long a job takes and the speed it reads at.
    struct Sim {
        now: u64,
        meter: BwMeter,
        errors: ErrorState,
        last_start: Option<Duration>,
        last_finish: Option<Duration>,
        viewers: usize,
        cpu_busy: f64,
        source: SourceState,
        ceiling: Ceiling,
        started: Vec<u64>,
        waits: Vec<(u64, Limit)>,
    }

    impl Sim {
        fn new(ceiling: Ceiling) -> Self {
            Self {
                now: 0,
                meter: BwMeter::default(),
                errors: ErrorState::default(),
                last_start: None,
                last_finish: None,
                viewers: 0,
                cpu_busy: 0.5,
                source: SourceState {
                    rpm: Some(600),
                    ..Default::default()
                },
                ceiling,
                started: vec![],
                waits: vec![],
            }
        }

        fn inputs(&mut self) -> Inputs {
            Inputs {
                now: S(self.now),
                ceiling: self.ceiling,
                last_start: self.last_start,
                last_finish: self.last_finish,
                viewers: self.viewers,
                max_viewers: 0,
                slow_for_viewers: false,
                wanted_next: false,
                source: Some(self.source),
                bandwidth: self.meter.snapshot(S(self.now)),
                cpu: Cpu {
                    cores: 8,
                    other_busy: Some(self.cpu_busy),
                    running: 0,
                },
                errors: self.errors.view(),
            }
        }

        /// Runs the loop until `until`: a job of `secs` seconds reading `bytes_per_sec`;
        /// `fail` says whether the job at that start time errors (a source error).
        fn run(&mut self, until: u64, secs: u64, bytes_per_sec: u64, fail: impl Fn(u64) -> bool) {
            while self.now < until {
                let i = self.inputs();
                match decide(&i) {
                    Decision::Wait { limit, retry_in } => {
                        self.waits.push((self.now, limit));
                        // the lane looks again after at most 30 seconds
                        self.now += retry_in.as_secs().clamp(1, 30);
                    }
                    Decision::Go => {
                        self.started.push(self.now);
                        self.last_start = Some(S(self.now));
                        let failed = fail(self.now);
                        self.now += secs;
                        if failed {
                            self.errors.error(S(self.now));
                        } else {
                            self.errors.success();
                            self.meter
                                .record(S(self.now), bytes_per_sec * secs, S(secs));
                        }
                        self.last_finish = Some(S(self.now));
                    }
                }
            }
        }

        fn started_between(&self, a: u64, b: u64) -> usize {
            self.started.iter().filter(|t| **t >= a && **t < b).count()
        }
    }

    #[test]
    fn automatic_pace_follows_the_source_not_a_number() {
        // fast source: 20 s jobs at 20 MB/s. A job's own reads fill the duty cycle quickly, so the
        // gate lets about as much through as half the capacity allows.
        let mut fast = Sim::new(Ceiling::Auto);
        fast.run(3600, 20, 20 << 20, |_| false);
        // a source four times slower
        let mut slow = Sim::new(Ceiling::Auto);
        slow.run(3600, 20, 5 << 20, |_| false);
        // reading at its best speed never counts as slow, and traffic stays near half of what the
        // source can do: reading about 20 s in every 40
        let busy_share = fast.started.len() as f64 * 20.0 / 3600.0;
        assert!(
            (0.4..=0.6).contains(&busy_share),
            "read {busy_share} of the time"
        );
        let slow_share = slow.started.len() as f64 * 20.0 / 3600.0;
        assert!(
            (0.4..=0.6).contains(&slow_share),
            "read {slow_share} of the time"
        );
        assert!(fast.started.len() > 70, "{}", fast.started.len());
    }

    #[test]
    fn a_source_that_slows_down_is_given_room() {
        let mut s = Sim::new(Ceiling::Auto);
        s.run(1800, 20, 20 << 20, |_| false);
        let before = s.started_between(900, 1800);
        // the same source now serves a quarter of the speed
        s.run(3600, 20, 5 << 20, |_| false);
        let after = s.started_between(2700, 3600);
        assert!(after < before, "{after} not fewer than {before}");
        assert!(s
            .waits
            .iter()
            .any(|(t, l)| *t >= 1800 && *l == Limit::SlowReads));
        // and it still moves: slow is not stopped
        assert!(after > 0);
    }

    #[test]
    fn a_429_burst_backs_off_sharply_and_recovers_slowly() {
        let mut s = Sim::new(Ceiling::Auto);
        s.run(600, 10, 1 << 20, |_| false);
        let ok_before = s.started_between(0, 600);
        // the source refuses everything from 600 to 1000 seconds
        s.run(4000, 10, 1 << 20, |t| (600..1000).contains(&t));
        let failing: Vec<u64> = s
            .started
            .iter()
            .copied()
            .filter(|t| (600..1000).contains(t))
            .collect();
        // sharp: 1 minute after the first error, 4 minutes after the next, then it is over
        assert!(failing.len() <= 3, "{failing:?}");
        assert!(failing.len() >= 2, "{failing:?}");
        assert!(failing[1] >= failing[0] + 10 + 59, "{failing:?}");
        if failing.len() > 2 {
            assert!(failing[2] >= failing[1] + 10 + 239, "{failing:?}");
        }
        assert!(s.waits.iter().any(|(_, l)| *l == Limit::Errors));
        // slow: after it clears the back-off steps down one good job at a time, and the pace
        // is soon the old one again
        assert!(s.started_between(1000, 1800) < ok_before * 2);
        assert!(s.started_between(3000, 3600) as f64 > ok_before as f64 * 0.8);
    }

    #[test]
    fn errors_keep_backing_off_up_to_an_hour() {
        let mut s = Sim::new(Ceiling::Auto);
        // the source fails every job for two hours
        s.run(7200, 10, 1 << 20, |_| true);
        // 1, 4, 16, 60 minutes: a handful of tries, not hundreds
        assert!(s.started.len() <= 10, "{} tries", s.started.len());
        assert!(s.started.len() >= 4);
        let gaps: Vec<u64> = s.started.windows(2).map(|w| w[1] - w[0]).collect();
        assert!(gaps.windows(2).all(|g| g[1] >= g[0]), "{gaps:?}");
    }

    #[test]
    fn a_viewer_starting_stops_everything_until_they_leave() {
        let mut s = Sim::new(Ceiling::Auto);
        s.run(300, 10, 1 << 20, |_| false);
        s.viewers = 1;
        let n = s.started.len();
        s.run(900, 10, 1 << 20, |_| false);
        assert_eq!(s.started.len(), n, "a job started with a viewer watching");
        assert!(s
            .waits
            .iter()
            .all(|(t, l)| *t < 300 || *l == Limit::Viewers));
        s.viewers = 0;
        s.run(1200, 10, 1 << 20, |_| false);
        assert!(s.started.len() > n);
        let first = s.started[n];
        assert!(first <= 900 + 15 + 1, "resumed at {first}");
    }

    #[test]
    fn a_busy_cpu_pauses_and_releases() {
        let mut s = Sim::new(Ceiling::Auto);
        s.cpu_busy = 7.5;
        s.run(600, 10, 1 << 20, |_| false);
        assert!(s.started.is_empty());
        assert!(s.waits.iter().all(|(_, l)| *l == Limit::Cpu));
        s.cpu_busy = 1.0;
        s.run(700, 10, 1 << 20, |_| false);
        assert!(!s.started.is_empty());
    }

    #[test]
    fn ceilings_cap_the_automatic_pace() {
        let mut off = Sim::new(Ceiling::Off);
        off.run(3600, 10, 1 << 20, |_| false);
        assert!(off.started.is_empty());
        let mut capped = Sim::new(Ceiling::PerHour(12));
        capped.run(3600, 10, 1 << 20, |_| false);
        assert!(
            (11..=13).contains(&capped.started.len()),
            "{}",
            capped.started.len()
        );
        let mut auto = Sim::new(Ceiling::Auto);
        auto.run(3600, 10, 1 << 20, |_| false);
        assert!(auto.started.len() > 100);
    }

    #[test]
    fn a_source_out_of_budget_waits_then_continues() {
        let mut s = Sim::new(Ceiling::Auto);
        s.source = SourceState {
            rpm: Some(100),
            used_last_minute: 90,
            ..Default::default()
        };
        s.run(120, 10, 1 << 20, |_| false);
        assert!(s.started.is_empty());
        s.source.used_last_minute = 10;
        s.run(240, 10, 1 << 20, |_| false);
        assert!(!s.started.is_empty());
    }

    #[test]
    fn error_state_counts_a_burst_once_and_recovers_a_step_per_good_job() {
        let mut e = ErrorState::default();
        e.error(S(100));
        e.error(S(101));
        e.error(S(110));
        assert_eq!(e.view().streak, 1);
        e.error(S(200));
        assert_eq!(e.view().streak, 2);
        e.success();
        assert_eq!(e.view().streak, 1);
        e.success();
        e.success();
        assert_eq!(e.view().streak, 0);
    }

    // ---- the lane, on the real clock (tokio's paused time) -----------------------------------

    fn pacing(viewers: Arc<AtomicUsize>, busy: Arc<std::sync::atomic::AtomicBool>) -> Arc<Pacing> {
        Pacing::new(
            Arc::new(BgMeter::default()),
            Arc::new(move || viewers.load(Ordering::Relaxed)),
            Arc::new(move |_| {
                Some(SourceState {
                    recently_busy: busy.load(Ordering::Relaxed),
                    ..Default::default()
                })
            }),
            Arc::new(Tasks::default()),
        )
    }

    #[tokio::test(start_paused = true)]
    async fn an_io_lane_checks_without_waiting_and_ignores_the_cpu() {
        let busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let p = pacing(Arc::default(), busy.clone());
        let mut lane = p.lane("copy", Ceiling::Auto, usize::MAX / 2).io_only();
        // other lanes fill the CPU: an analysis job would wait, a copy does not
        p.running.store(MAX_PARALLEL, Ordering::Relaxed);
        assert_eq!(lane.check(Some("dav"), false), Decision::Go);
        lane.started();
        lane.done(Some("dav"), Outcome::Ok);
        // a breath between two starts
        assert!(matches!(
            lane.check(Some("dav"), false),
            Decision::Wait { .. }
        ));
        tokio::time::sleep(S(2)).await;
        assert_eq!(lane.check(Some("dav"), false), Decision::Go);
        // the provider says "too many requests": it waits
        busy.store(true, Ordering::Relaxed);
        assert!(matches!(
            lane.check(Some("dav"), false),
            Decision::Wait {
                limit: Limit::Requests,
                ..
            }
        ));
        busy.store(false, Ordering::Relaxed);
        // errors from the source back it off, and a good job later speeds it up again
        lane.done(Some("dav"), Outcome::SourceError);
        assert!(matches!(
            lane.check(Some("dav"), false),
            Decision::Wait {
                limit: Limit::Errors,
                ..
            }
        ));
        tokio::time::sleep(S(61)).await;
        assert_eq!(lane.check(Some("dav"), false), Decision::Go);
        // and other sources are not held back by it
        lane.done(Some("dav"), Outcome::SourceError);
        tokio::time::sleep(S(2)).await;
        assert_eq!(lane.check(Some("other"), false), Decision::Go);
    }

    #[tokio::test(start_paused = true)]
    async fn a_running_job_is_dropped_when_a_viewer_starts() {
        let viewers = Arc::new(AtomicUsize::new(0));
        let p = pacing(viewers.clone(), Arc::default());
        let mut lane = p.lane("markers", Ceiling::Auto, 0);
        let v = viewers.clone();
        tokio::spawn(async move {
            tokio::time::sleep(S(7)).await;
            v.store(1, Ordering::Relaxed);
        });
        let t = tokio::time::Instant::now();
        let r = lane.run(Some("s"), tokio::time::sleep(S(600))).await;
        assert!(r.is_none());
        assert!(t.elapsed() <= S(10), "took {:?} to give way", t.elapsed());
        assert_eq!(p.running.load(Ordering::Relaxed), 0);
        // a job that finishes first is returned
        viewers.store(0, Ordering::Relaxed);
        let r = lane.run(Some("s"), async { 5 }).await;
        assert_eq!(r, Some(5));
    }

    #[tokio::test(start_paused = true)]
    async fn a_running_job_is_dropped_when_the_source_pushes_back() {
        let busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let p = pacing(Arc::default(), busy.clone());
        let mut lane = p.lane("trickplay", Ceiling::Auto, 0);
        let b = busy.clone();
        tokio::spawn(async move {
            tokio::time::sleep(S(3)).await;
            b.store(true, Ordering::Relaxed);
        });
        let r = lane.run(Some("s"), tokio::time::sleep(S(600))).await;
        assert!(r.is_none());
        // and it then waits for the source before the next one
        let t = tokio::time::Instant::now();
        let b = busy.clone();
        tokio::spawn(async move {
            tokio::time::sleep(S(100)).await;
            b.store(false, Ordering::Relaxed);
        });
        lane.wait_turn(Some("s"), false).await;
        assert!(t.elapsed() >= S(100));
    }

    #[tokio::test(start_paused = true)]
    async fn the_lane_waits_after_a_source_error_and_not_after_a_bad_file() {
        let p = pacing(Arc::default(), Arc::default());
        let mut lane = p.lane("loudness", Ceiling::Auto, 0);
        assert_eq!(
            lane.classify(Some("s"), "ffmpeg timed out after 60s"),
            Outcome::SourceError
        );
        assert_eq!(
            lane.classify(Some("s"), "Invalid data found"),
            Outcome::FileError
        );
        lane.done(Some("s"), Outcome::FileError);
        let t = tokio::time::Instant::now();
        lane.wait_turn(Some("s"), false).await;
        assert!(t.elapsed() < S(5));
        lane.done(Some("s"), Outcome::SourceError);
        let t = tokio::time::Instant::now();
        lane.wait_turn(Some("s"), false).await;
        assert!(t.elapsed() >= S(55), "{:?}", t.elapsed());
        // another source is not held back
        let t = tokio::time::Instant::now();
        lane.wait_turn(Some("other"), false).await;
        assert!(t.elapsed() < S(5));
    }

    #[tokio::test(start_paused = true)]
    async fn the_admin_panel_is_told_what_holds_a_lane_back() {
        let viewers = Arc::new(AtomicUsize::new(1));
        let tasks = Arc::new(Tasks::default());
        tasks.register("markers", "Markers", "", "continuous", None, false);
        let p = Pacing::new(
            Arc::new(BgMeter::default()),
            {
                let v = viewers.clone();
                Arc::new(move || v.load(Ordering::Relaxed))
            },
            Arc::new(|_| {
                Some(SourceState {
                    rpm: Some(100),
                    used_last_minute: 95,
                    ..Default::default()
                })
            }),
            tasks.clone(),
        );
        let pace = |t: &Tasks| t.list().remove(0).pace.unwrap();
        let mut lane = p.lane("markers", Ceiling::PerHour(30), 0);
        // someone is watching
        let waiter = tokio::spawn(async move {
            lane.wait_turn(Some("RealDebrid"), false).await;
            lane
        });
        tokio::time::sleep(S(2)).await;
        let a = pace(&tasks);
        assert_eq!(
            (a.state.as_str(), a.limit.as_deref()),
            ("waiting", Some("viewers"))
        );
        assert_eq!(a.message, "Waiting: someone is watching");
        assert_eq!(
            a.per_hour, None,
            "nothing started yet is no pace, not 0 an hour"
        );
        assert_eq!((a.mode.as_str(), a.ceiling_per_hour), ("ceiling", Some(30)));
        // they leave: the source's budget is nearly used up
        viewers.store(0, Ordering::Relaxed);
        tokio::time::sleep(S(40)).await;
        let a = pace(&tasks);
        assert_eq!(a.limit.as_deref(), Some("requests"));
        assert_eq!(a.message, "Limited by RealDebrid requests");
        waiter.abort();
        // a lane that runs and finishes says so, and counts its starts
        let mut lane = p.lane("markers", Ceiling::Auto, 5);
        assert_eq!(lane.run(None, async { 1 }).await, Some(1));
        assert_eq!(pace(&tasks).state, "running");
        lane.done(None, Outcome::Ok);
        let a = pace(&tasks);
        assert_eq!(a.state, "idle");
        assert_eq!(a.per_hour, Some(12.0)); // one start in a window of five minutes
        lane.idle();
        assert_eq!(pace(&tasks).message, "Idle: nothing waiting");
        p.show_off("markers");
        assert_eq!(pace(&tasks).message, "Off in Settings");
    }

    #[tokio::test(start_paused = true)]
    async fn the_backlog_is_counted_when_looked_at_and_shown_with_an_estimate() {
        let tasks = Arc::new(Tasks::default());
        for id in ["trickplay", "markers", "loudness"] {
            tasks.register(id, id, "", "continuous", None, false);
        }
        let p = Pacing::new(
            Arc::new(BgMeter::default()),
            Arc::new(|| 0),
            Arc::new(|_| None),
            tasks.clone(),
        );
        // nobody has looked: nothing to count
        assert!(!tasks.backlog_due());
        let mut lane = p.lane("markers", Ceiling::Auto, 0);
        lane.run(None, async {}).await;
        lane.done(None, Outcome::Ok);
        // looking at the tasks asks for a count, once
        assert!(tasks.list()[1].pace.as_ref().unwrap().backlog.is_none());
        assert!(tasks.backlog_due());
        tasks.set_backlog(Some(tachyon_api::AnalysisBacklog {
            trickplay: 10,
            markers_episodes: 2_300,
            markers_films: 40,
            loudness: 0,
        }));
        assert!(!tasks.backlog_due(), "counted a moment ago");
        let list = tasks.list();
        let b = list[1].pace.as_ref().unwrap().backlog.clone().unwrap();
        assert_eq!(
            (b.waiting, b.episodes, b.films),
            (2_340, Some(2_300), Some(40))
        );
        // one start in a window of five minutes is 12 an hour: 195 hours
        assert_eq!(b.eta_secs, Some(2_340 * 300));
        assert!(b.counted_at.is_some());
        // a job that has not published a pace has no backlog line
        assert!(list[0].pace.is_none());
        // a failed count is not retried at once, and not shown
        tokio::time::sleep(S(1000)).await;
        assert!(tasks.backlog_due() || tasks.backlog_age().is_some());
        tasks.set_backlog(None);
        assert!(!tasks.backlog_due());
        assert!(tasks.backlog_age().is_some(), "the last good count is kept");
    }

    // ---- preview sheets: slow down for viewers elsewhere, stop for viewers on the same source ----

    #[test]
    fn viewers_elsewhere_slow_a_resumable_lane_and_the_same_source_stops_it() {
        let mut i = idle(1000);
        i.viewers = 2;
        // a lane that stops for viewers (the others)
        assert_eq!(limit(&i), Some(Limit::Viewers));
        // one that slows down for them goes
        i.slow_for_viewers = true;
        assert_eq!(limit(&i), None);
        // but not while somebody plays from the source it reads
        i.source = Some(SourceState {
            watched: true,
            ..Default::default()
        });
        assert_eq!(limit(&i), Some(Limit::Viewers));
        // and nobody watching: nothing in the way either way
        i.viewers = 0;
        i.source = Some(SourceState::default());
        assert_eq!(limit(&i), None);
    }

    #[test]
    fn the_rest_between_sheets_grows_with_the_viewers_up_to_a_minute() {
        assert_eq!(breather(0), Duration::ZERO);
        assert_eq!(breather(1), S(20));
        assert_eq!(breather(2), S(40));
        assert_eq!(breather(3), S(60));
        assert_eq!(breather(40), S(60));
    }

    /// A pacing whose viewers and "someone plays from the source" are flags the test sets.
    fn pacing_watched(
        viewers: Arc<AtomicUsize>,
        same_source: Arc<std::sync::atomic::AtomicBool>,
    ) -> (Arc<Pacing>, Arc<Tasks>) {
        let tasks = Arc::new(Tasks::default());
        let p = Pacing::new(
            Arc::new(BgMeter::default()),
            Arc::new(move || viewers.load(Ordering::Relaxed)),
            Arc::new(move |_| {
                Some(SourceState {
                    watched: same_source.load(Ordering::Relaxed),
                    ..Default::default()
                })
            }),
            tasks.clone(),
        );
        (p, tasks)
    }

    /// A fake source that is slow: every sheet takes 100 seconds to read. Records which sheets
    /// were read, and writes them out like ffmpeg would.
    fn slow_cut(
        read: Arc<Mutex<Vec<u32>>>,
    ) -> impl Fn(
        u32,
        std::path::PathBuf,
    ) -> std::pin::Pin<Box<dyn Future<Output = anyhow::Result<()>> + Send>> {
        move |n, out| {
            let read = read.clone();
            Box::pin(async move {
                tokio::time::sleep(S(100)).await;
                read.lock().unwrap().push(n);
                tokio::fs::write(out, format!("sheet {n}")).await?;
                Ok(())
            })
        }
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("tachyon-pacing-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    /// The case from the server that made 3 preview sets in a day: a slow source, and a viewer
    /// who starts mid-job. On another source the job goes on, slowly, and finishes; on the same
    /// source it is stopped, keeps the sheets it made, and the next run carries on after them.
    #[tokio::test(start_paused = true)]
    async fn a_slow_job_goes_on_for_viewers_elsewhere_and_is_stopped_by_the_same_source() {
        use tachyon_analysis::trickplay::{sheets_kept, Layout};
        let layout = Layout::plan(80 * 60_000, Some(1920), Some(1080)).unwrap();
        assert_eq!(layout.sheet_count, 5);

        // 1. someone watches something else from t = 50 s: five sheets of 100 s, with 20 s of
        //    rest before each of the last four, and no stop
        let viewers = Arc::new(AtomicUsize::new(0));
        let same = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (p, tasks) = pacing_watched(viewers.clone(), same.clone());
        let mut lane = p.lane("trickplay", Ceiling::Auto, 0).slow_for_viewers();
        let v = viewers.clone();
        tokio::spawn(async move {
            tokio::time::sleep(S(50)).await;
            v.store(1, Ordering::Relaxed);
        });
        let dir = temp("elsewhere");
        let read = Arc::new(Mutex::new(Vec::new()));
        let t = tokio::time::Instant::now();
        let made = lane
            .run(
                Some("s"),
                crate::analysis::make_sheets(layout, &dir, lane.breather(), slow_cut(read.clone())),
            )
            .await
            .expect("not stopped")
            .unwrap();
        assert_eq!(made, layout);
        assert_eq!(*read.lock().unwrap(), vec![0, 1, 2, 3, 4]);
        assert_eq!(t.elapsed(), S(5 * 100 + 4 * 20), "slowed down, not stopped");
        assert_eq!(tasks.list().len(), 0);
        let stopped = |tasks: &Tasks| {
            tasks.register("trickplay", "t", "d", "continuous", None, false);
            tasks.set_pace("trickplay", PaceInfo::default());
            tasks.list()[0].last_24h.unwrap().stopped
        };
        assert_eq!(stopped(&tasks), 0);

        // 2. a viewer on the source the job reads, from t = 250 s into it: stopped within two
        //    seconds; sheets 0 and 1 are on disk, the third was being read
        viewers.store(0, Ordering::Relaxed);
        let dir = temp("same");
        let read = Arc::new(Mutex::new(Vec::new()));
        let sm = same.clone();
        tokio::spawn(async move {
            tokio::time::sleep(S(250)).await;
            sm.store(true, Ordering::Relaxed);
        });
        let t = tokio::time::Instant::now();
        let r = lane
            .run(
                Some("s"),
                crate::analysis::make_sheets(layout, &dir, lane.breather(), slow_cut(read.clone())),
            )
            .await;
        assert!(r.is_none(), "stopped");
        assert!(t.elapsed() <= S(252), "took {:?} to give way", t.elapsed());
        assert_eq!(*read.lock().unwrap(), vec![0, 1]);
        assert_eq!(
            sheets_kept(&dir, &layout).await,
            2,
            "the sheets made are kept"
        );
        assert_eq!(
            stopped(&tasks),
            1,
            "and the stop is counted for the admin panel"
        );

        // 3. the viewer leaves; the next run starts at the third sheet, not the first
        same.store(false, Ordering::Relaxed);
        read.lock().unwrap().clear();
        let made = lane
            .run(
                Some("s"),
                crate::analysis::make_sheets(layout, &dir, lane.breather(), slow_cut(read.clone())),
            )
            .await
            .expect("not stopped")
            .unwrap();
        assert_eq!(made, layout);
        assert_eq!(*read.lock().unwrap(), vec![2, 3, 4]);
        assert_eq!(std::fs::read(dir.join("sheet-0.jpg")).unwrap(), b"sheet 0");
        // a lane that does not slow down is stopped by any viewer, as before
        let mut strict = p.lane("markers", Ceiling::Auto, 0);
        viewers.store(1, Ordering::Relaxed);
        assert!(strict
            .run(Some("s"), tokio::time::sleep(S(600)))
            .await
            .is_none());
        let _ = std::fs::remove_dir_all(temp("elsewhere"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
