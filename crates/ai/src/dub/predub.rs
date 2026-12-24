//! Pre-dubbing: the most played titles are dubbed ahead of time, in the owner's time window and
//! inside the dubbing budget, so they start at once. What is made is the same cache a viewer's
//! dub uses (transcripts, translations, speech); a finished title is remembered with a marker
//! row (`predub`) in the cache index, which goes when anything of that dub is removed.
//!
//! The work gives way to people: it only starts while nobody is watching, drops what it is
//! doing within a couple of seconds of someone pressing Play, and never spends the last fifth
//! of the monthly budget, which is kept for viewers. A run that is cut off resumes where it
//! stopped (every step is cached). The loop that calls [`AiService::run_pre_dub`] is the
//! `ai-predub` task in the server.

use std::sync::Mutex;

use chrono::{NaiveTime, Timelike};
use serde::Serialize;

use super::cache::dub_key;
use super::PreDubOutcome;
use crate::config::{Feature, Settings};
use crate::error::Result;
use crate::service::{month_key, AiService};

/// Pre-dubbing stops when this share of the dubbing budget is spent: the rest is for viewers.
pub const PRE_DUB_SHARE: f64 = 0.8;

/// A title that was played a lot lately, with the file that would be played.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PopularFile {
    pub title_id: i64,
    pub title: String,
    pub plays: i64,
    /// Source name and path as playback takes them.
    pub source: String,
    pub path: String,
    pub duration_ms: i64,
    /// The language of the default audio track (a tag as the file says it), when known.
    pub audio_lang: Option<String>,
}

impl PopularFile {
    /// What identifies the file in the cache (the same as a viewer's session of it).
    pub fn file_key(&self) -> String {
        format!("{}\0{}", self.source, self.path)
    }
}

/// Whether `now` is inside a window like `02:00-06:00` (it may cross midnight) or `anytime`.
/// A window that cannot be read counts as never.
pub fn in_window(schedule: &str, now: NaiveTime) -> bool {
    let s = schedule.trim();
    if s.eq_ignore_ascii_case("anytime") {
        return true;
    }
    let Some((a, b)) = s.split_once('-') else {
        return false;
    };
    let (Ok(a), Ok(b)) = (
        NaiveTime::parse_from_str(a.trim(), "%H:%M"),
        NaiveTime::parse_from_str(b.trim(), "%H:%M"),
    ) else {
        return false;
    };
    let now = NaiveTime::from_hms_opt(now.hour(), now.minute(), 0).unwrap_or(now);
    if a <= b {
        now >= a && now < b
    } else {
        now >= a || now < b
    }
}

/// The most the pre-dubbing may have spent this month, in millionths of a dollar: its share of
/// the dubbing budget, or of the overall spending cap when dubbing has no budget of its own.
/// None when there is no limit at all.
pub fn pre_dub_limit_micro(s: &Settings) -> Option<i64> {
    let cap = s.dubbing.budget_usd.or(s.spend_cap_usd)?;
    Some((cap * 1_000_000.0 * PRE_DUB_SHARE) as i64)
}

/// Why a pass ended.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PassEnd {
    /// Every popular title is dubbed.
    Finished,
    /// Switched off, or dubbing is not usable.
    Off,
    /// Outside the time window.
    Outside,
    /// The pre-dubbing share of the monthly budget is spent.
    Budget,
    /// Someone is watching.
    Viewers,
    /// A provider is failing.
    Failed(String),
}

impl PassEnd {
    pub fn text(&self) -> String {
        match self {
            Self::Finished => "all popular titles are dubbed".into(),
            Self::Off => "switched off".into(),
            Self::Outside => "waiting for the time window".into(),
            Self::Budget => {
                "stopped: the pre-dubbing share of the monthly budget is used up".into()
            }
            Self::Viewers => "paused: someone is watching".into(),
            Self::Failed(e) => format!("stopped: {e}"),
        }
    }
}

/// What a pass did.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PassReport {
    /// Dubs finished in this pass (a title in one language is one dub).
    pub dubbed: usize,
    /// Dubs that were already in the cache.
    pub cached: usize,
    pub end: PassEnd,
}

/// Where pre-dubbing is, for the admin screen.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreDubProgress {
    /// `off`, `waiting`, `working`, `paused`, `budget`, `done` or `failed`.
    pub state: String,
    /// What it is doing now: `Title (es)`.
    pub current: Option<String>,
    /// Chunks of the current dub ready, and its total.
    pub chunks_done: usize,
    pub chunks_total: usize,
    /// Dubs finished in the last pass, found cached, and wanted in all.
    pub dubbed: usize,
    pub cached: usize,
    pub wanted: usize,
    pub message: String,
}

/// Makes the dub of one file in one language ahead of time. [`super::hook::DubManager`] is the
/// real one; tests bring their own.
#[async_trait::async_trait]
pub trait PreDubRunner: Send + Sync {
    async fn dub(
        &self,
        file: &PopularFile,
        lang: &str,
        voice: &str,
        busy: &(dyn Fn() -> bool + Send + Sync),
        progress: &(dyn Fn(usize, usize) + Send + Sync),
    ) -> Result<PreDubOutcome>;
}

impl AiService {
    /// The titles played most in the last 30 days (plays by anyone, newest play breaking ties),
    /// each with the file that was added last, among those that can be played and have a known
    /// length. Films and episodes only.
    pub async fn popular_files(&self, limit: i64) -> Result<Vec<PopularFile>> {
        #[allow(clippy::type_complexity)]
        let rows: Vec<(i64, String, i64, String, String, i64, Option<String>)> = sqlx::query_as(
            "SELECT p.title_id, t.name, p.plays, s.name, f.path, f.duration_ms,
                    (SELECT st.language FROM streams st WHERE st.file_id = f.id AND st.kind = 'audio'
                      ORDER BY st.is_default DESC, st.idx LIMIT 1)
               FROM (SELECT title_id, count(*)::bigint AS plays, max(started_at) AS last_play
                       FROM play_history
                      WHERE title_id IS NOT NULL AND started_at > now() - interval '30 days'
                      GROUP BY title_id) p
               JOIN titles t ON t.id = p.title_id AND t.kind IN ('movie', 'episode')
               JOIN LATERAL (SELECT f.id, f.source_id, f.path, f.duration_ms
                               FROM files f
                              WHERE f.title_id = p.title_id AND f.state = 'available' AND f.duration_ms > 0
                              ORDER BY f.added_at DESC, f.id DESC LIMIT 1) f ON true
               JOIN sources s ON s.id = f.source_id
              ORDER BY p.plays DESC, p.last_play DESC, p.title_id
              LIMIT $1",
        )
        .bind(limit.max(0))
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(title_id, title, plays, source, path, duration_ms, lang)| PopularFile {
                    title_id,
                    title,
                    plays,
                    source,
                    path,
                    duration_ms,
                    audio_lang: lang.filter(|l| !l.trim().is_empty()).and_then(|l| {
                        tachyon_playback::subs::language_info(&l).map(|i| i.0.to_owned())
                    }),
                },
            )
            .collect())
    }

    /// Whether the dub of `file` in `lang` with `voice` has been pre-dubbed and still is.
    pub async fn pre_dubbed(&self, file: &PopularFile, lang: &str, voice: &str) -> bool {
        let key = dub_key(&file.file_key(), None, lang, voice);
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM ai_dub_chunks WHERE key = $1 AND kind = 'predub'",
        )
        .bind(key)
        .fetch_one(&self.pool)
        .await
        .map(|n| n > 0)
        .unwrap_or(false)
    }

    /// Remember that the dub is complete in the cache.
    pub async fn mark_pre_dubbed(&self, file: &PopularFile, lang: &str, voice: &str) {
        let key = dub_key(&file.file_key(), None, lang, voice);
        self.dub_index_put(&key, "predub", 0, "", 0).await;
    }

    /// Whether the pre-dubbing share of the budget still has room.
    pub async fn pre_dub_has_budget(&self) -> Result<bool> {
        let s = self.settings();
        let Some(limit) = pre_dub_limit_micro(&s) else {
            return Ok(true);
        };
        let spent: i64 = sqlx::query_scalar(
            "SELECT coalesce(sum(cost_micro), 0)::bigint FROM ai_usage WHERE month = $1 AND feature = $2",
        )
        .bind(month_key())
        .bind(Feature::Dubbing.as_str())
        .fetch_one(&self.pool)
        .await?;
        // the overall cap (all features) counts too
        if let Some(cap) = s.spend_cap_usd {
            if self.spend_micro(&month_key()).await? as f64 >= cap * 1_000_000.0 * PRE_DUB_SHARE {
                return Ok(false);
            }
        }
        Ok(spent < limit)
    }

    /// How many dubs are complete in the cache from pre-dubbing.
    pub async fn pre_dubbed_count(&self) -> Result<i64> {
        Ok(
            sqlx::query_scalar("SELECT count(*)::bigint FROM ai_dub_chunks WHERE kind = 'predub'")
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// How many voices cloned from films' audio exist (at the provider).
    pub async fn cloned_voice_count(&self) -> Result<i64> {
        Ok(
            sqlx::query_scalar("SELECT count(*)::bigint FROM ai_dub_chunks WHERE kind = 'voice'")
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// The pre-dubbing progress for the admin screen.
    pub fn pre_dub_progress(&self) -> PreDubProgress {
        self.predub
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(|| PreDubProgress {
                state: "off".into(),
                ..Default::default()
            })
    }

    pub(crate) fn set_pre_dub(&self, f: impl FnOnce(&mut PreDubProgress)) {
        let mut g = self.predub.lock().unwrap();
        f(g.get_or_insert_with(Default::default));
    }

    /// One pass: dub the popular titles that are not cached yet, in the owner's languages, until
    /// they are all done, the window closes, the budget share is spent or someone watches.
    /// `now` is the server's local time of day.
    pub async fn run_pre_dub(
        &self,
        runner: &dyn PreDubRunner,
        busy: &(dyn Fn() -> bool + Send + Sync),
        now: impl Fn() -> NaiveTime + Send + Sync,
    ) -> PassReport {
        let report = self.pass(runner, busy, &now).await;
        let end = report.end.clone();
        self.set_pre_dub(|p| {
            p.state = match &end {
                PassEnd::Finished => "done",
                PassEnd::Off => "off",
                PassEnd::Outside => "waiting",
                PassEnd::Budget => "budget",
                PassEnd::Viewers => "paused",
                PassEnd::Failed(_) => "failed",
            }
            .into();
            p.current = None;
            p.dubbed = report.dubbed;
            p.cached = report.cached;
            p.message = end.text();
        });
        report
    }

    async fn pass(
        &self,
        runner: &dyn PreDubRunner,
        busy: &(dyn Fn() -> bool + Send + Sync),
        now: &(dyn Fn() -> NaiveTime + Send + Sync),
    ) -> PassReport {
        let mut r = PassReport {
            dubbed: 0,
            cached: 0,
            end: PassEnd::Finished,
        };
        let s = self.settings();
        let p = &s.dubbing.pre_dub;
        if !p.enabled || p.popular_count == 0 || !self.feature_on(Feature::Dubbing) {
            r.end = PassEnd::Off;
            return r;
        }
        if !in_window(&p.schedule, now()) {
            r.end = PassEnd::Outside;
            return r;
        }
        let files = match self.popular_files(p.popular_count as i64).await {
            Ok(f) => f,
            Err(e) => {
                r.end = PassEnd::Failed(e.to_string());
                return r;
            }
        };
        // a language needs a voice, as for a viewer
        let langs: Vec<(String, String)> = s
            .dubbing
            .languages
            .iter()
            .filter_map(|l| {
                let l = crate::tts::normalise_lang(l);
                s.dubbing.voice_for(&l).map(|v| (l.clone(), v.to_owned()))
            })
            .collect();
        let wanted = files.len() * langs.len();
        self.set_pre_dub(|p| {
            p.state = "working".into();
            p.wanted = wanted;
            p.dubbed = 0;
            p.cached = 0;
            p.message = String::new();
        });
        for f in &files {
            for (lang, voice) in &langs {
                if busy() {
                    r.end = PassEnd::Viewers;
                    return r;
                }
                // settings can change while a pass runs
                let live = self.settings();
                if !live.dubbing.pre_dub.enabled || !self.feature_on(Feature::Dubbing) {
                    r.end = PassEnd::Off;
                    return r;
                }
                if !in_window(&live.dubbing.pre_dub.schedule, now()) {
                    r.end = PassEnd::Outside;
                    return r;
                }
                if self.pre_dubbed(f, lang, voice).await {
                    r.cached += 1;
                    continue;
                }
                match self.pre_dub_has_budget().await {
                    Ok(true) => {}
                    Ok(false) => {
                        r.end = PassEnd::Budget;
                        return r;
                    }
                    Err(e) => {
                        r.end = PassEnd::Failed(e.to_string());
                        return r;
                    }
                }
                let label = format!("{} ({lang})", f.title);
                self.set_pre_dub(|p| {
                    p.current = Some(label.clone());
                    p.chunks_done = 0;
                    p.chunks_total = 0;
                    p.dubbed = r.dubbed;
                    p.cached = r.cached;
                });
                let progress = |done: usize, total: usize| {
                    self.set_pre_dub(|p| {
                        p.chunks_done = done;
                        p.chunks_total = total;
                    })
                };
                match runner.dub(f, lang, voice, busy, &progress).await {
                    Ok(PreDubOutcome::Done { .. }) => {
                        self.mark_pre_dubbed(f, lang, voice).await;
                        r.dubbed += 1;
                    }
                    Ok(PreDubOutcome::Interrupted { .. }) => {
                        r.end = PassEnd::Viewers;
                        return r;
                    }
                    Err(e) if e.is_stop() => {
                        r.end = PassEnd::Budget;
                        return r;
                    }
                    Err(e) => {
                        r.end = PassEnd::Failed(e.to_string());
                        return r;
                    }
                }
            }
        }
        r
    }

    /// Forget a pre-dub marker (its dub lost something from the cache).
    pub(crate) async fn forget_pre_dub(&self, key: &str) {
        let _ = sqlx::query("DELETE FROM ai_dub_chunks WHERE key = $1 AND kind = 'predub'")
            .bind(key)
            .execute(&self.pool)
            .await;
    }
}

/// The progress as the service keeps it.
pub(crate) type Slot = Mutex<Option<PreDubProgress>>;

#[cfg(test)]
mod tests {
    use super::*;

    fn t(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn windows_may_cross_midnight() {
        assert!(in_window("02:00-06:00", t(2, 0)));
        assert!(in_window("02:00-06:00", t(5, 59)));
        assert!(!in_window("02:00-06:00", t(6, 0)));
        assert!(!in_window("02:00-06:00", t(12, 0)));
        assert!(in_window("23:00-05:30", t(23, 30)));
        assert!(in_window("23:00-05:30", t(1, 0)));
        assert!(!in_window("23:00-05:30", t(5, 30)));
        assert!(!in_window("23:00-05:30", t(12, 0)));
        assert!(in_window("anytime", t(13, 0)) && in_window(" Anytime ", t(3, 0)));
        assert!(!in_window("whenever", t(3, 0)) && !in_window("", t(3, 0)));
        assert!(!in_window("25:00-26:00", t(3, 0)));
    }

    #[test]
    fn pre_dubbing_keeps_a_fifth_of_the_budget_for_viewers() {
        let s = |b: Option<f64>, cap: Option<f64>| {
            let mut s = Settings::build(&crate::config::FileConfig::default(), None);
            s.dubbing.budget_usd = b;
            s.spend_cap_usd = cap;
            s
        };
        assert_eq!(pre_dub_limit_micro(&s(Some(50.0), None)), Some(40_000_000));
        assert_eq!(
            pre_dub_limit_micro(&s(Some(50.0), Some(10.0))),
            Some(40_000_000)
        );
        assert_eq!(pre_dub_limit_micro(&s(None, Some(10.0))), Some(8_000_000));
        assert_eq!(pre_dub_limit_micro(&s(None, None)), None);
    }
}
