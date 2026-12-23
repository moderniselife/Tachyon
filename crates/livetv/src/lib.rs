//! Live TV and DVR for Tachyon.
//!
//! - [`xmltv`], [`m3u`], [`hdhr`], [`matching`]: parsing tuner lineups and guides.
//! - [`store`]: Postgres (migration `0300_livetv.sql` in the catalog crate).
//! - [`refresh`]: lineup and guide refresh per tuner.
//! - [`live`]: live playback (ffmpeg MPEG-TS to HLS fMP4, shared per channel, tuner limits).
//! - [`dvr`]: recording rules, conflicts, the scheduler and the recorder.
//! - [`virt`], [`playout`], [`stitch`], [`hdhr_out`]: the built-in channels (a `virtual` tuner whose
//!   channels play from the schedule as one stitched HLS stream, with optional HDHomeRun output).
//!
//! [`LiveTv`] ties them together; the API crate serves it under `/api/v1/livetv`.

pub mod devices;
pub mod discovery;
pub mod dvr;
pub mod hdhr;
pub mod hdhr_out;
pub mod hlsproxy;
pub mod ingest;
pub mod live;
pub mod m3u;
pub mod matching;
pub mod model;
pub mod networks;
pub mod playout;
pub mod refresh;
pub mod slots;
pub mod stitch;
pub mod store;
pub mod virt;
pub mod xmltv;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Every profile's full channel list, kept briefly: a page of 60 channels otherwise read all
/// 20,000 from the database (half a second), for every page and every search keystroke.
const CHANNELS_FRESH: Duration = Duration::from_secs(30);

type ChannelCache = Mutex<HashMap<(i64, bool), (Instant, Arc<Vec<Channel>>)>>;

pub(crate) struct ForgetChannels<'a>(&'a LiveTv);

impl Drop for ForgetChannels<'_> {
    fn drop(&mut self) {
        self.0.forget_channels();
    }
}

use async_trait::async_trait;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use sqlx::PgPool;
use tachyon_playback::{ClientProfile, FetchError};
use tokio::sync::Notify;

pub use live::{ChannelRef, LiveConfig, LiveError, LiveManager, LiveSession};
pub use model::*;
pub use networks::{ChannelNetwork, NetworkDetail, NetworkSummary};
pub use refresh::RefreshReport;
use slots::Slots;
use store::{NewRecording, NewRule, Store};

/// Where finished recordings are announced, so the server can add them to the catalog.
#[async_trait]
pub trait RecordingSink: Send + Sync + 'static {
    /// A file (path relative to `recordings_dir`) is complete.
    async fn recorded(&self, rel_path: &str, size: u64);
    /// A file was deleted.
    async fn removed(&self, rel_path: &str);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Container {
    #[default]
    Mkv,
    Ts,
}

impl Container {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Mkv => "mkv",
            Self::Ts => "ts",
        }
    }
    pub fn format(self) -> &'static str {
        match self {
            Self::Mkv => "matroska",
            Self::Ts => "mpegts",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub tuners: Vec<TunerConfig>,
    pub recordings_dir: Option<PathBuf>,
    /// Name of the catalog source that points at `recordings_dir`.
    pub recordings_source: String,
    pub container: Container,
    /// Hours between guide refreshes (0 = only on demand).
    pub refresh_hours: f64,
    /// Guide data older than this is deleted.
    pub keep_guide_hours: i64,
    pub pad_before_secs: i32,
    pub pad_after_secs: i32,
    pub ffmpeg_path: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tuners: vec![],
            recordings_dir: None,
            recordings_source: "recordings".into(),
            container: Container::Mkv,
            refresh_hours: 6.0,
            keep_guide_hours: 24,
            pad_before_secs: 60,
            pad_after_secs: 180,
            ffmpeg_path: "ffmpeg".into(),
        }
    }
}

#[derive(Debug)]
pub enum LiveTvError {
    NotFound(&'static str),
    Invalid(String),
    Conflict(String),
    Unavailable(String),
    /// Every tuner slot is taken.
    Busy(String),
    Failed(String),
    Db(sqlx::Error),
}

impl std::fmt::Display for LiveTvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound(w) => write!(f, "no such {w}"),
            Self::Invalid(m)
            | Self::Conflict(m)
            | Self::Unavailable(m)
            | Self::Busy(m)
            | Self::Failed(m) => write!(f, "{m}"),
            Self::Db(e) => write!(f, "database: {e}"),
        }
    }
}

impl std::error::Error for LiveTvError {}

impl From<sqlx::Error> for LiveTvError {
    fn from(e: sqlx::Error) -> Self {
        match &e {
            sqlx::Error::Database(d) if d.is_unique_violation() => {
                Self::Conflict("already exists".into())
            }
            _ => Self::Db(e),
        }
    }
}

type Result<T> = std::result::Result<T, LiveTvError>;

/// Shared state; the recorder and refresher tasks hold it too.
/// When the display numbers were worked out, and what they are.
pub(crate) type NumbersCache = (std::time::Instant, Arc<HashMap<i64, String>>);

pub struct Core {
    pub store: Store,
    pub settings: Settings,
    pub live: Option<Arc<LiveManager>>,
    pub slots: Arc<Slots>,
    pub sink: Option<Arc<dyn RecordingSink>>,
    /// The schedule of the built-in channels (set before `start`).
    pub schedule: OnceLock<Arc<dyn virt::Schedule>>,
    /// Playout of the built-in channels.
    pub playout: OnceLock<Arc<playout::PlayoutManager>>,
    pub(crate) http: reqwest::Client,
    pub(crate) refresh_lock: tokio::sync::Mutex<()>,
    pub(crate) dvr_dirty: AtomicBool,
    pub(crate) running: Mutex<HashMap<i64, Arc<Notify>>>,
    pub(crate) discovered: Mutex<HashMap<i64, i32>>,
    /// Tuners with a channel scan in flight (their lineup is refreshed when it ends).
    pub(crate) scanning: Mutex<std::collections::HashSet<i64>>,
    /// The numbers channels are shown with (every playlist starts at 1), worked out at most once
    /// a minute.
    pub(crate) numbers: Mutex<Option<NumbersCache>>,
    /// Each profile's channel list, kept for `CHANNELS_FRESH`.
    pub(crate) channel_lists: ChannelCache,
}

impl Core {
    /// What playout needs to know about a channel of the built-in tuner.
    pub(crate) async fn playout_channel(&self, ch: &Channel) -> Result<playout::PlayoutChannel> {
        let vchannel =
            virt::parse_channel_url(&ch.stream_url).ok_or(LiveTvError::NotFound("channel"))?;
        let tuner = self
            .store
            .tuner(ch.tuner_id)
            .await?
            .ok_or(LiveTvError::NotFound("tuner"))?;
        Ok(playout::PlayoutChannel {
            id: ch.id,
            vchannel,
            name: ch.name.clone(),
            tuner_id: ch.tuner_id,
            tuner_name: tuner.name,
            tuner_count: tuner.tuner_count.max(1) as usize,
        })
    }
}

#[derive(Clone)]
pub struct LiveTv {
    core: Arc<Core>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ScheduleRequest {
    pub programme_id: Option<String>,
    pub channel_id: Option<String>,
    pub start: Option<DateTime<Utc>>,
    pub stop: Option<DateTime<Utc>>,
    pub title: Option<String>,
    pub pad_before_secs: Option<i32>,
    pub pad_after_secs: Option<i32>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RuleRequest {
    pub kind: Option<String>,
    pub programme_id: Option<String>,
    pub title: Option<String>,
    pub keyword: Option<String>,
    pub channel_id: Option<String>,
    pub new_only: Option<bool>,
    pub pad_before_secs: Option<i32>,
    pub pad_after_secs: Option<i32>,
    pub keep_last: Option<i32>,
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TunerPatch {
    pub name: Option<String>,
    pub url: Option<String>,
    /// An empty string clears it.
    pub xmltv_url: Option<String>,
    pub tuner_count: Option<i32>,
    /// HDHomeRun EXTEND/SCRIBE: `heavy`, `mobile`, `internet720`, ... An empty string clears it.
    pub device_transcode: Option<String>,
    pub enabled: Option<bool>,
}

pub struct LivePlay {
    pub session: LiveSession,
    pub channel: Channel,
    pub now: Option<Programme>,
    pub next: Option<Programme>,
}

pub fn parse_id(s: &str, what: &'static str) -> Result<i64> {
    s.trim().parse().map_err(|_| LiveTvError::NotFound(what))
}

fn check_transcode(t: Option<&str>, kind: TunerKind) -> Result<()> {
    let Some(t) = t.map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(());
    };
    if kind != TunerKind::Hdhomerun {
        return Err(LiveTvError::Invalid(
            "deviceTranscode only applies to HDHomeRun tuners".into(),
        ));
    }
    if !hdhr::DEVICE_TRANSCODE_PROFILES.contains(&t.to_ascii_lowercase().as_str()) {
        return Err(LiveTvError::Invalid(format!(
            "deviceTranscode must be one of {}",
            hdhr::DEVICE_TRANSCODE_PROFILES.join(", ")
        )));
    }
    Ok(())
}

fn clamp_pad(v: i32) -> i32 {
    v.clamp(0, 6 * 3600)
}

impl LiveTv {
    pub fn new(
        pool: PgPool,
        settings: Settings,
        live: Option<LiveConfig>,
        sink: Option<Arc<dyn RecordingSink>>,
    ) -> Self {
        let slots = Arc::new(Slots::default());
        let live = live.map(|c| LiveManager::new(c, slots.clone()));
        Self {
            core: Arc::new(Core {
                store: Store::new(pool),
                settings,
                live,
                slots,
                sink,
                schedule: OnceLock::new(),
                playout: OnceLock::new(),
                http: refresh::http_client(),
                refresh_lock: tokio::sync::Mutex::new(()),
                dvr_dirty: AtomicBool::new(true),
                running: Mutex::new(HashMap::new()),
                discovered: Mutex::new(HashMap::new()),
                scanning: Mutex::new(Default::default()),
                numbers: Mutex::new(None),
                channel_lists: Default::default(),
            }),
        }
    }

    pub fn core(&self) -> &Arc<Core> {
        &self.core
    }

    /// Turns on the built-in channels: `schedule` is where the programmes come from, `playout`
    /// plays them. Call before [`LiveTv::start`], which then adds the "Tachyon channels" tuner.
    pub fn enable_virtual(
        &self,
        schedule: Arc<dyn virt::Schedule>,
        playout: Option<Arc<playout::PlayoutManager>>,
    ) {
        let _ = self.core.schedule.set(schedule);
        if let Some(p) = playout {
            let _ = self.core.playout.set(p);
        }
    }

    pub fn virtual_enabled(&self) -> bool {
        self.core.schedule.get().is_some()
    }

    /// The channels of the built-in tuner (for the HDHomeRun lineup).
    pub async fn virtual_channels(&self) -> Result<Vec<Channel>> {
        let Some(t) = self
            .core
            .store
            .tuners()
            .await?
            .into_iter()
            .find(|t| t.kind == virt::TUNER_KIND && t.enabled)
        else {
            return Ok(vec![]);
        };
        Ok(self
            .core
            .store
            .channels(0, true)
            .await?
            .into_iter()
            .filter(|c| c.tuner_id == t.id)
            .collect())
    }

    /// The channel to stream as MPEG-TS for `/auto/v<number>`.
    pub async fn virtual_ts(&self, number: &str) -> Result<playout::TsStream> {
        let playout = self.core.playout.get().ok_or_else(|| {
            LiveTvError::Unavailable("playout needs ffmpeg, which is not available".into())
        })?;
        let ch = self
            .virtual_channels()
            .await?
            .into_iter()
            .find(|c| c.number == number)
            .ok_or(LiveTvError::NotFound("channel"))?;
        let pc = self.core.playout_channel(&ch).await?;
        playout.open_ts(&pc).await.map_err(|e| match e {
            LiveError::Busy { .. } | LiveError::TunerBusy(_) => LiveTvError::Busy(e.to_string()),
            LiveError::Failed(m) => LiveTvError::Failed(m),
        })
    }

    pub fn store(&self) -> &Store {
        &self.core.store
    }

    pub fn recordings_enabled(&self) -> bool {
        self.core.settings.recordings_dir.is_some()
    }

    pub fn can_play(&self) -> bool {
        self.core.live.is_some()
    }

    /// Syncs the config's tuners into the database and starts the background tasks: guide
    /// refresh, the DVR scheduler and the live-run sweeper.
    pub async fn start(&self) -> Result<()> {
        let c = &self.core;
        for t in c
            .settings
            .tuners
            .iter()
            .filter(|t| t.kind != TunerKind::Virtual)
        {
            c.store.upsert_config_tuner(t).await?;
        }
        if c.schedule.get().is_some() {
            c.store.ensure_virtual_tuner(virt::TUNER_NAME, 16).await?;
            virt::spawn_sync(c.clone());
        }
        let names: Vec<String> = c
            .settings
            .tuners
            .iter()
            .filter(|t| t.kind != TunerKind::Virtual)
            .map(|t| t.name.clone())
            .collect();
        c.store.remove_config_tuners_except(&names).await?;
        if let Err(e) = c.recover_recordings().await {
            tracing::warn!("recovering recordings: {e}");
        }
        if let Some(live) = c.live.clone() {
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    live.sweep().await;
                }
            });
        }
        if let Some(p) = c.playout.get().cloned() {
            tokio::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    p.sweep().await;
                }
            });
        }
        let me = c.clone();
        tokio::spawn(async move {
            // first refresh shortly after start, then on the schedule
            tokio::time::sleep(Duration::from_secs(3)).await;
            let every = Duration::from_secs_f64((me.settings.refresh_hours * 3600.0).max(60.0));
            loop {
                me.refresh_all().await;
                if me.settings.refresh_hours <= 0.0 {
                    return;
                }
                tokio::time::sleep(every).await;
            }
        });
        let me = c.clone();
        tokio::spawn(async move {
            let mut last_eval = Instant::now() - Duration::from_secs(3600);
            loop {
                tokio::time::sleep(Duration::from_secs(15)).await;
                let evaluate = me.dvr_dirty.swap(false, Ordering::Relaxed)
                    || last_eval.elapsed() > Duration::from_secs(600);
                if evaluate {
                    last_eval = Instant::now();
                }
                me.dvr_tick(evaluate).await;
            }
        });
        Ok(())
    }

    // ---- tuners -------------------------------------------------------------------------

    pub async fn tuner_status(&self) -> Result<Vec<TunerStatus>> {
        self.tuner_status_with(true).await
    }

    /// [`Self::tuner_status`] without the programme counts, for the apps (quick).
    pub async fn tuner_status_light(&self) -> Result<Vec<TunerStatus>> {
        self.tuner_status_with(false).await
    }

    async fn tuner_status_with(&self, programmes: bool) -> Result<Vec<TunerStatus>> {
        let c = &self.core;
        let tuners = if programmes {
            c.store.tuners().await?
        } else {
            c.store.tuners_light().await?
        };
        Ok(tuners
            .into_iter()
            .map(|t| {
                let mut chans = c.slots.channels(t.id);
                if let Some(l) = &c.live {
                    chans.extend(l.live_channels(t.id));
                }
                if let Some(p) = c.playout.get() {
                    chans.extend(p.live_channels(t.id));
                }
                let live_viewers = c.live.as_ref().map_or(0, |l| l.viewers(t.id))
                    + c.playout.get().map_or(0, |p| p.viewers(t.id));
                TunerStatus {
                    in_use: chans.len(),
                    live_viewers,
                    recordings: c.slots.recording_count(t.id),
                    tuner: t,
                }
            })
            .collect())
    }

    pub fn live_runs(&self) -> Vec<live::RunInfo> {
        let mut runs = self
            .core
            .live
            .as_ref()
            .map(|l| l.runs())
            .unwrap_or_default();
        if let Some(p) = self.core.playout.get() {
            runs.extend(p.runs().into_iter().map(|r| live::RunInfo {
                channel_id: r.channel_id,
                tuner_id: r.tuner_id,
                viewers: r.viewers,
                method: format!("playout ({})", r.method),
                started_secs_ago: r.started_secs_ago,
            }));
        }
        runs
    }

    fn check_tuner(c: &TunerConfig) -> Result<()> {
        if c.name.trim().is_empty() {
            return Err(LiveTvError::Invalid("a tuner needs a name".into()));
        }
        if c.kind == TunerKind::Virtual {
            return Err(LiveTvError::Invalid(
                "the built-in channels tuner is added by Tachyon itself".into(),
            ));
        }
        if !(c.url.starts_with("http://") || c.url.starts_with("https://")) {
            return Err(LiveTvError::Invalid(
                "url must start with http:// or https://".into(),
            ));
        }
        if c.xmltv_url.as_deref().is_some_and(|u| {
            !u.is_empty() && !(u.starts_with("http://") || u.starts_with("https://"))
        }) {
            return Err(LiveTvError::Invalid(
                "xmltvUrl must start with http:// or https://".into(),
            ));
        }
        if c.tuner_count.is_some_and(|n| !(1..=64).contains(&n)) {
            return Err(LiveTvError::Invalid(
                "tunerCount must be between 1 and 64".into(),
            ));
        }
        check_transcode(c.device_transcode.as_deref(), c.kind)?;
        Ok(())
    }

    /// Adds a tuner and refreshes it in the background.
    pub async fn create_tuner(&self, c: TunerConfig) -> Result<Tuner> {
        self.forget_channels();
        Self::check_tuner(&c)?;
        let id =
            self.core
                .store
                .create_tuner(&c)
                .await
                .map_err(|e| match LiveTvError::from(e) {
                    LiveTvError::Conflict(_) => {
                        LiveTvError::Conflict(format!("a tuner named {} already exists", c.name))
                    }
                    o => o,
                })?;
        let core = self.core.clone();
        tokio::spawn(async move {
            core.refresh_tuner(id).await;
            core.dvr_dirty.store(true, Ordering::Relaxed);
        });
        self.core
            .store
            .tuner(id)
            .await?
            .ok_or(LiveTvError::NotFound("tuner"))
    }

    pub async fn update_tuner(&self, id: i64, p: TunerPatch) -> Result<Tuner> {
        self.forget_channels();
        let cur = self
            .core
            .store
            .tuner(id)
            .await?
            .ok_or(LiveTvError::NotFound("tuner"))?;
        if cur.origin != "admin"
            && (p.name.is_some()
                || p.url.is_some()
                || p.xmltv_url.is_some()
                || p.tuner_count.is_some()
                || p.device_transcode.is_some())
        {
            return Err(LiveTvError::Conflict("this tuner is defined in the config file; edit it there (only enabled can be changed here)".into()));
        }
        if p.tuner_count.is_some_and(|n| !(1..=64).contains(&n)) {
            return Err(LiveTvError::Invalid(
                "tunerCount must be between 1 and 64".into(),
            ));
        }
        if p.url
            .as_deref()
            .is_some_and(|u| !(u.starts_with("http://") || u.starts_with("https://")))
        {
            return Err(LiveTvError::Invalid(
                "url must start with http:// or https://".into(),
            ));
        }
        if let Some(t) = p.device_transcode.as_deref().filter(|t| !t.is_empty()) {
            let kind = if cur.kind == "hdhomerun" {
                TunerKind::Hdhomerun
            } else {
                TunerKind::M3u
            };
            check_transcode(Some(t), kind)?;
        }
        if let Some(t) = &p.device_transcode {
            self.core
                .store
                .set_tuner_transcode(
                    id,
                    Some(t.trim().to_ascii_lowercase())
                        .filter(|t| !t.is_empty())
                        .as_deref(),
                )
                .await?;
        }
        let x = p
            .xmltv_url
            .as_deref()
            .map(|u| if u.is_empty() { None } else { Some(u) });
        self.core
            .store
            .update_tuner(
                id,
                p.name.as_deref().map(str::trim).filter(|n| !n.is_empty()),
                p.url.as_deref(),
                x,
                p.tuner_count,
                p.enabled,
            )
            .await?;
        self.core
            .store
            .tuner(id)
            .await?
            .ok_or(LiveTvError::NotFound("tuner"))
    }

    pub async fn delete_tuner(&self, id: i64) -> Result<()> {
        let cur = self
            .core
            .store
            .tuner(id)
            .await?
            .ok_or(LiveTvError::NotFound("tuner"))?;
        if cur.origin == "builtin" {
            return Err(LiveTvError::Conflict(
                "this is the built-in channels tuner; disable it instead".into(),
            ));
        }
        if cur.origin == "config" {
            return Err(LiveTvError::Conflict(
                "this tuner is defined in the config file; remove it there".into(),
            ));
        }
        self.core.store.delete_tuner(id).await?;
        self.forget_channels();
        Ok(())
    }

    /// Refreshes one tuner (or all) and waits for it.
    pub async fn refresh(&self, tuner: Option<i64>) -> Result<Vec<RefreshReport>> {
        self.forget_channels();
        match tuner {
            Some(id) => {
                self.core
                    .store
                    .tuner(id)
                    .await?
                    .ok_or(LiveTvError::NotFound("tuner"))?;
                let r = self.core.refresh_tuner(id).await;
                self.core.dvr_dirty.store(true, Ordering::Relaxed);
                Ok(vec![r])
            }
            None => Ok(self.core.refresh_all().await),
        }
    }

    /// Mirrors the built-in channels and their guide into the "Tachyon channels" tuner now (the
    /// schedule just changed), instead of at the next periodic sync. No-op when they are off.
    pub async fn refresh_virtual(&self) {
        self.forget_channels();
        if !self.virtual_enabled() {
            return;
        }
        let tuners = match self.core.store.tuners().await {
            Ok(t) => t,
            Err(e) => return tracing::warn!("listing tuners: {e}"),
        };
        for t in tuners
            .into_iter()
            .filter(|t| t.kind == virt::TUNER_KIND && t.enabled)
        {
            self.core.refresh_tuner(t.id).await;
        }
        self.core.dvr_dirty.store(true, Ordering::Relaxed);
    }

    /// Starts a refresh without waiting for it.
    pub fn refresh_in_background(&self, tuner: Option<i64>) {
        let me = self.clone();
        tokio::spawn(async move {
            let _ = me.refresh(tuner).await;
        });
    }

    // ---- channels and guide -------------------------------------------------------------

    pub async fn channels(&self, profile: i64, all: bool) -> Result<Vec<Channel>> {
        if let Some(hit) = self
            .core
            .channel_lists
            .lock()
            .unwrap()
            .get(&(profile, all))
            .filter(|(at, _)| at.elapsed() < CHANNELS_FRESH)
        {
            return Ok(hit.1.as_ref().clone());
        }
        let mut chans = self.core.store.channels(profile, !all).await?;
        self.attach_networks(&mut chans).await?;
        self.core
            .channel_lists
            .lock()
            .unwrap()
            .insert((profile, all), (Instant::now(), Arc::new(chans.clone())));
        Ok(chans)
    }

    /// Drops the kept channel lists (a favourite, a channel switched on or off, a refresh).
    pub fn forget_channels(&self) {
        self.core.channel_lists.lock().unwrap().clear();
    }

    /// Drops the kept channel lists when the returned guard goes out of scope: after the change
    /// it guards, whichever way the function returns.
    pub(crate) fn forget_channels_after(&self) -> ForgetChannels<'_> {
        ForgetChannels(self)
    }

    pub async fn channel(&self, profile: i64, id: i64) -> Result<Channel> {
        let mut ch = self
            .core
            .store
            .channel(profile, id)
            .await?
            .ok_or(LiveTvError::NotFound("channel"))?;
        self.attach_networks(std::slice::from_mut(&mut ch)).await?;
        Ok(ch)
    }

    pub async fn set_favourite(&self, profile: i64, id: i64, on: bool) -> Result<Channel> {
        self.channel(profile, id).await?;
        self.core.store.set_favourite(profile, id, on).await?;
        self.forget_channels();
        self.channel(profile, id).await
    }

    pub async fn set_channel_enabled(&self, id: i64, enabled: bool) -> Result<()> {
        self.forget_channels();
        if !self.core.store.set_channel_enabled(id, enabled).await? {
            return Err(LiveTvError::NotFound("channel"));
        }
        Ok(())
    }

    pub async fn guide(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        channels: &[i64],
    ) -> Result<Guide> {
        if end <= start {
            return Err(LiveTvError::Invalid("end must be after start".into()));
        }
        if end - start > chrono::Duration::hours(72) {
            return Err(LiveTvError::Invalid(
                "the window can be at most 72 hours".into(),
            ));
        }
        let progs = self.core.store.guide(start, end, channels).await?;
        let mut out: Vec<GuideChannel> = vec![];
        for p in progs {
            match out.last_mut() {
                Some(c) if c.channel_id == p.channel_id => c.programmes.push(p),
                _ => out.push(GuideChannel {
                    channel_id: p.channel_id,
                    programmes: vec![p],
                }),
            }
        }
        Ok(Guide {
            start,
            end,
            channels: out,
        })
    }

    pub async fn now_next(&self, channels: &[i64]) -> Result<Vec<NowNext>> {
        Ok(self.core.store.now_next(Utc::now(), channels).await?)
    }

    pub async fn programme(&self, id: i64) -> Result<Programme> {
        self.core
            .store
            .programme(id)
            .await?
            .ok_or(LiveTvError::NotFound("programme"))
    }

    // ---- live ---------------------------------------------------------------------------

    pub async fn play(
        &self,
        profile: i64,
        channel: i64,
        client: Option<&ClientProfile>,
    ) -> Result<LivePlay> {
        let ch = self.channel(profile, channel).await?;
        if virt::parse_channel_url(&ch.stream_url).is_some() {
            let p = self.core.playout.get().ok_or_else(|| {
                LiveTvError::Unavailable(
                    "the built-in channels need ffmpeg, which is not available".into(),
                )
            })?;
            let tuner = self
                .core
                .store
                .tuner(ch.tuner_id)
                .await?
                .ok_or(LiveTvError::NotFound("tuner"))?;
            if !ch.enabled || !tuner.enabled {
                return Err(LiveTvError::Conflict("this channel is disabled".into()));
            }
            let pc = self.core.playout_channel(&ch).await?;
            let session = p.play(&pc, client).await.map_err(|e| match e {
                LiveError::Busy { .. } | LiveError::TunerBusy(_) => {
                    LiveTvError::Busy(e.to_string())
                }
                LiveError::Failed(m) => LiveTvError::Failed(m),
            })?;
            let nn = self
                .core
                .store
                .now_next(Utc::now(), &[ch.id])
                .await
                .unwrap_or_default()
                .into_iter()
                .next();
            return Ok(LivePlay {
                session,
                channel: ch,
                now: nn.as_ref().and_then(|n| n.now.clone()),
                next: nn.and_then(|n| n.next),
            });
        }
        let live = self.core.live.as_ref().ok_or_else(|| {
            LiveTvError::Unavailable("live playback needs ffmpeg, which is not available".into())
        })?;
        let tuner = self
            .core
            .store
            .tuner(ch.tuner_id)
            .await?
            .ok_or(LiveTvError::NotFound("tuner"))?;
        if !ch.enabled || !tuner.enabled {
            return Err(LiveTvError::Conflict("this channel is disabled".into()));
        }
        if ch.drm {
            return Err(LiveTvError::Conflict(
                "This channel is copy-protected and can't be streamed".into(),
            ));
        }
        let hdhr = tuner.kind == "hdhomerun";
        // a device-side transcode profile makes the device send progressive H.264 + AAC
        let device_profile = tuner.device_transcode.as_deref().filter(|_| hdhr);
        let cref = ChannelRef {
            id: ch.id,
            name: ch.name.clone(),
            tuner_id: ch.tuner_id,
            tuner_name: tuner.name.clone(),
            tuner_count: tuner.tuner_count as usize,
            url: device_profile.map_or_else(
                || ch.stream_url.clone(),
                |p| hdhr::with_transcode(&ch.stream_url, p),
            ),
            video_hint: if device_profile.is_some() {
                Some("h264".into())
            } else {
                ch.video_codec.clone()
            },
            audio_hint: if device_profile.is_some() {
                Some("aac".into())
            } else {
                ch.audio_codec.clone()
            },
            hdhr,
            audio_langs: self.audio_languages().await,
        };
        let session = live.play(&cref, client).await.map_err(|e| match e {
            LiveError::Busy { .. } | LiveError::TunerBusy(_) => LiveTvError::Busy(e.to_string()),
            LiveError::Failed(m) => LiveTvError::Failed(m),
        })?;
        let nn = self
            .core
            .store
            .now_next(Utc::now(), &[ch.id])
            .await
            .unwrap_or_default()
            .into_iter()
            .next();
        Ok(LivePlay {
            session,
            channel: ch,
            now: nn.as_ref().and_then(|n| n.now.clone()),
            next: nn.and_then(|n| n.next),
        })
    }

    pub async fn hls_file(
        &self,
        session: &str,
        name: &str,
    ) -> std::result::Result<(Bytes, &'static str), FetchError> {
        if let Some(p) = self.core.playout.get() {
            if p.has_session(session) {
                return p.file(session, name).await;
            }
        }
        match &self.core.live {
            Some(l) => l.file(session, name).await,
            None => Err(FetchError::NotFound),
        }
    }

    /// The server's audio languages (ISO 639-1), from the language settings; English by default.
    async fn audio_languages(&self) -> Vec<String> {
        let v: Option<serde_json::Value> =
            sqlx::query_scalar("SELECT value FROM settings WHERE key = 'languages'")
                .fetch_optional(&self.core.store.pool)
                .await
                .ok()
                .flatten();
        let langs: Vec<String> = v
            .and_then(|v| v.get("preferred").cloned())
            .and_then(|p| serde_json::from_value(p).ok())
            .unwrap_or_default();
        if langs.is_empty() {
            vec!["en".into()]
        } else {
            langs
        }
    }

    /// Ends a live session by an admin's order: the ffmpeg run and the tuner slot it holds are
    /// released now (when nobody else is on that channel), not after the usual grace period.
    /// Whether a session by that id existed.
    pub async fn stop_session_now(&self, session: &str) -> bool {
        let mut found = false;
        if let Some(p) = self.core.playout.get() {
            found |= p.stop_now(session).await;
        }
        if let Some(l) = &self.core.live {
            found |= l.stop_now(session).await;
        }
        found
    }

    /// Everyone watching a live channel right now (one entry per session).
    pub fn viewer_sessions(&self) -> Vec<live::ViewerInfo> {
        let mut v = self
            .core
            .live
            .as_ref()
            .map(|l| l.viewers_list())
            .unwrap_or_default();
        if let Some(p) = self.core.playout.get() {
            v.extend(p.viewers_list());
        }
        v
    }

    pub async fn stop_session(&self, session: &str) {
        if let Some(p) = self.core.playout.get() {
            p.stop(session).await;
        }
        if let Some(l) = &self.core.live {
            l.stop(session).await;
        }
    }

    // ---- recordings ---------------------------------------------------------------------

    async fn with_titles(&self, mut recs: Vec<Recording>) -> Result<Vec<Recording>> {
        let paths: Vec<String> = recs
            .iter()
            .filter(|r| r.state == "recorded" || r.state == "failed")
            .filter_map(|r| r.file_path.clone())
            .collect();
        if !paths.is_empty() {
            let titles = self
                .core
                .store
                .recording_titles(&self.core.settings.recordings_source, &paths)
                .await?;
            for r in recs.iter_mut() {
                r.title_id = r.file_path.as_ref().and_then(|p| titles.get(p)).copied();
            }
        }
        Ok(recs)
    }

    pub async fn recordings(&self, states: &[String]) -> Result<Vec<Recording>> {
        let recs = self.core.store.recordings(states).await?;
        self.with_titles(recs).await
    }

    pub async fn recording(&self, id: i64) -> Result<Recording> {
        let rec = self
            .core
            .store
            .recording(id)
            .await?
            .ok_or(LiveTvError::NotFound("recording"))?;
        Ok(self.with_titles(vec![rec]).await?.remove(0))
    }

    fn need_dir(&self) -> Result<()> {
        if self.core.settings.recordings_dir.is_none() {
            return Err(LiveTvError::Unavailable(
                "recording is not set up: set recordings_dir in the config".into(),
            ));
        }
        Ok(())
    }

    /// Schedules one recording, from a guide programme or by hand (channel, start, stop, title).
    pub async fn schedule(&self, r: ScheduleRequest) -> Result<Recording> {
        self.need_dir()?;
        let s = &self.core.settings;
        let (before, after) = (
            clamp_pad(r.pad_before_secs.unwrap_or(s.pad_before_secs)),
            clamp_pad(r.pad_after_secs.unwrap_or(s.pad_after_secs)),
        );
        let new = if let Some(pid) = &r.programme_id {
            let p = self.programme(parse_id(pid, "programme")?).await?;
            let ch = self
                .core
                .store
                .channel(0, p.channel_id)
                .await?
                .ok_or(LiveTvError::NotFound("channel"))?;
            let (season, episode) = self.core.store.programme_numbers(p.id).await?;
            NewRecording {
                rule_id: None,
                channel_id: ch.id,
                programme_id: Some(p.id),
                channel_name: ch.name,
                title: p.title,
                subtitle: p.subtitle,
                description: p.description,
                episode_num: p.episode_num,
                season,
                episode,
                icon: p.icon,
                is_new: p.is_new || p.is_premiere,
                start_at: p.start_at,
                stop_at: p.stop_at,
                pad_before_secs: before,
                pad_after_secs: after,
            }
        } else {
            let (Some(cid), Some(start), Some(stop)) = (&r.channel_id, r.start, r.stop) else {
                return Err(LiveTvError::Invalid(
                    "give a programmeId, or channelId with start and stop".into(),
                ));
            };
            let ch = self.channel(0, parse_id(cid, "channel")?).await?;
            let title = r
                .title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .ok_or_else(|| LiveTvError::Invalid("title is required".into()))?;
            if stop <= start {
                return Err(LiveTvError::Invalid("stop must be after start".into()));
            }
            if stop - start > chrono::Duration::hours(12) {
                return Err(LiveTvError::Invalid(
                    "a recording can be at most 12 hours".into(),
                ));
            }
            NewRecording {
                rule_id: None,
                channel_id: ch.id,
                programme_id: None,
                channel_name: ch.name,
                title: title.into(),
                subtitle: None,
                description: None,
                episode_num: None,
                season: None,
                episode: None,
                icon: None,
                is_new: false,
                start_at: start,
                stop_at: stop,
                pad_before_secs: before,
                pad_after_secs: after,
            }
        };
        if new.stop_at + chrono::Duration::seconds(new.pad_after_secs as i64) <= Utc::now() {
            return Err(LiveTvError::Invalid(
                "that programme is already over".into(),
            ));
        }
        let rec = self
            .core
            .store
            .insert_recording(&new, false)
            .await?
            .ok_or(LiveTvError::Conflict("already scheduled".into()))?;
        self.core.assign_conflicts().await?;
        self.core.dvr_dirty.store(true, Ordering::Relaxed);
        self.recording(rec.id).await
    }

    /// Cancels a waiting recording, stops a running one (keeping what it has), or deletes a
    /// finished one together with its file.
    pub async fn delete_recording(&self, id: i64) -> Result<()> {
        let c = &self.core;
        let rec = self.recording(id).await?;
        match rec.state.as_str() {
            "scheduled" | "conflict" => {
                if rec.rule_id.is_some() {
                    c.store.set_recording_state(id, "cancelled", None).await?;
                } else {
                    c.store.delete_recording(id).await?;
                }
            }
            "recording" => {
                if !c.stop_recording(id) {
                    c.store.set_recording_state(id, "scheduled", None).await?;
                }
            }
            "cancelled" => {
                if rec.rule_id.is_none() {
                    c.store.delete_recording(id).await?;
                }
            }
            _ => {
                if let Some(dir) = &c.settings.recordings_dir {
                    c.remove_recording_files(&rec, dir).await;
                }
                c.store.delete_recording(id).await?;
            }
        }
        c.assign_conflicts().await?;
        Ok(())
    }

    // ---- rules --------------------------------------------------------------------------

    pub async fn rules(&self) -> Result<Vec<Rule>> {
        Ok(self.core.store.rules().await?)
    }

    fn build_rule(
        &self,
        cur: Option<&Rule>,
        r: &RuleRequest,
        from_programme: Option<&Programme>,
    ) -> Result<NewRule> {
        let s = &self.core.settings;
        let kind = cur
            .map(|c| c.kind.clone())
            .or_else(|| r.kind.clone())
            .unwrap_or_else(|| {
                if r.keyword.is_some() && r.title.is_none() && from_programme.is_none() {
                    "keyword".into()
                } else {
                    "series".into()
                }
            });
        if kind != "series" && kind != "keyword" {
            return Err(LiveTvError::Invalid(
                "kind must be series or keyword".into(),
            ));
        }
        let trim = |s: &Option<String>| {
            s.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let title = trim(&r.title)
            .or_else(|| from_programme.map(|p| p.title.clone()))
            .or_else(|| cur.and_then(|c| c.title.clone()));
        let keyword = trim(&r.keyword).or_else(|| cur.and_then(|c| c.keyword.clone()));
        match kind.as_str() {
            "series" if title.is_none() => {
                return Err(LiveTvError::Invalid(
                    "a series rule needs a title (or a programmeId)".into(),
                ))
            }
            "keyword" if keyword.is_none() => {
                return Err(LiveTvError::Invalid(
                    "a keyword rule needs a keyword".into(),
                ))
            }
            _ => {}
        }
        let channel_id = match &r.channel_id {
            Some(c) if c.is_empty() => None,
            Some(c) => Some(parse_id(c, "channel")?),
            None => cur.and_then(|c| c.channel_id),
        };
        if r.keep_last.is_some_and(|k| k < 0) {
            return Err(LiveTvError::Invalid("keepLast must be positive".into()));
        }
        Ok(NewRule {
            kind: kind.clone(),
            title: if kind == "series" { title } else { None },
            keyword: if kind == "keyword" { keyword } else { None },
            channel_id,
            new_only: r.new_only.or(cur.map(|c| c.new_only)).unwrap_or(false),
            pad_before_secs: clamp_pad(
                r.pad_before_secs
                    .or(cur.map(|c| c.pad_before_secs))
                    .unwrap_or(s.pad_before_secs),
            ),
            pad_after_secs: clamp_pad(
                r.pad_after_secs
                    .or(cur.map(|c| c.pad_after_secs))
                    .unwrap_or(s.pad_after_secs),
            ),
            keep_last: match r.keep_last {
                Some(0) => None,
                Some(k) => Some(k),
                None => cur.and_then(|c| c.keep_last),
            },
            enabled: r.enabled.or(cur.map(|c| c.enabled)).unwrap_or(true),
        })
    }

    pub async fn create_rule(&self, r: RuleRequest) -> Result<Rule> {
        self.need_dir()?;
        let prog = match &r.programme_id {
            Some(p) => Some(self.programme(parse_id(p, "programme")?).await?),
            None => None,
        };
        let new = self.build_rule(None, &r, prog.as_ref())?;
        let rule = self.core.store.create_rule(&new).await?;
        self.core.evaluate_rules().await?;
        self.core.assign_conflicts().await?;
        self.core.dvr_dirty.store(true, Ordering::Relaxed);
        Ok(rule)
    }

    pub async fn update_rule(&self, id: i64, r: RuleRequest) -> Result<Rule> {
        let cur = self
            .core
            .store
            .rule(id)
            .await?
            .ok_or(LiveTvError::NotFound("rule"))?;
        let new = self.build_rule(Some(&cur), &r, None)?;
        let rule = self
            .core
            .store
            .update_rule(id, &new)
            .await?
            .ok_or(LiveTvError::NotFound("rule"))?;
        self.core.evaluate_rules().await?;
        self.core.assign_conflicts().await?;
        self.core.dvr_dirty.store(true, Ordering::Relaxed);
        Ok(rule)
    }

    pub async fn delete_rule(&self, id: i64) -> Result<()> {
        if !self.core.store.delete_rule(id).await? {
            return Err(LiveTvError::NotFound("rule"));
        }
        self.core.assign_conflicts().await?;
        Ok(())
    }
}
