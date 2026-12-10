//! The DVR: resolving rules against the guide, finding tuner conflicts, naming files (all pure
//! and unit-tested), plus the scheduler tick and the recorder that run them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::sync::Notify;

use crate::model::{Recording, Rule};
use crate::store::{NewRecording, UpcomingRow};
use crate::Core;

/// Smallest file that counts as a recording.
const MIN_BYTES: u64 = 64 * 1024;

// ---- rules ------------------------------------------------------------------------------

pub fn rule_matches(rule: &Rule, p: &UpcomingRow) -> bool {
    if !rule.enabled {
        return false;
    }
    if rule.channel_id.is_some_and(|c| c != p.channel_id) {
        return false;
    }
    if rule.new_only && !(p.is_new || p.is_premiere) {
        return false;
    }
    match rule.kind.as_str() {
        "series" => rule
            .title
            .as_deref()
            .is_some_and(|t| !t.trim().is_empty() && t.trim().eq_ignore_ascii_case(p.title.trim())),
        "keyword" => {
            let Some(k) = rule
                .keyword
                .as_deref()
                .map(str::trim)
                .filter(|k| !k.is_empty())
            else {
                return false;
            };
            let k = k.to_lowercase();
            p.title.to_lowercase().contains(&k)
                || p.subtitle
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(&k))
                || p.description
                    .as_deref()
                    .is_some_and(|s| s.to_lowercase().contains(&k))
                || p.categories.iter().any(|c| c.to_lowercase().contains(&k))
        }
        _ => false,
    }
}

/// What already exists, so rules do not schedule it twice.
#[derive(Debug, Clone)]
pub struct Existing {
    pub channel_id: Option<i64>,
    pub start: DateTime<Utc>,
    pub title_lower: String,
    pub episode_num: Option<String>,
    pub state: String,
}

/// Recordings the rules want, for guide items not yet over. A programme is skipped when a
/// recording for the same channel and start exists in any state (a cancelled one stays
/// cancelled), and an episode (same title and episode number) is recorded once, not again
/// on every repeat, unless that earlier recording failed or was cancelled.
pub fn resolve_rules(
    rules: &[Rule],
    items: &[UpcomingRow],
    existing: &[Existing],
    now: DateTime<Utc>,
) -> Vec<NewRecording> {
    let mut taken: HashSet<(Option<i64>, DateTime<Utc>)> =
        existing.iter().map(|e| (e.channel_id, e.start)).collect();
    let mut episodes: HashSet<(String, String)> = existing
        .iter()
        .filter(|e| {
            matches!(
                e.state.as_str(),
                "scheduled" | "conflict" | "recording" | "recorded"
            )
        })
        .filter_map(|e| {
            e.episode_num
                .as_ref()
                .filter(|n| !n.is_empty())
                .map(|n| (e.title_lower.clone(), n.clone()))
        })
        .collect();
    let mut out = vec![];
    for item in items.iter().filter(|i| i.stop_at > now) {
        for rule in rules {
            if !rule_matches(rule, item) {
                continue;
            }
            let key = (Some(item.channel_id), item.start_at);
            if taken.contains(&key) {
                break;
            }
            let ep = item
                .episode_num
                .clone()
                .filter(|n| !n.is_empty())
                .map(|n| (item.title.to_lowercase(), n));
            if ep.as_ref().is_some_and(|e| episodes.contains(e)) {
                break;
            }
            taken.insert(key);
            if let Some(e) = ep {
                episodes.insert(e);
            }
            out.push(NewRecording {
                rule_id: Some(rule.id),
                channel_id: item.channel_id,
                programme_id: Some(item.programme_id),
                channel_name: item.channel_name.clone(),
                title: item.title.clone(),
                subtitle: item.subtitle.clone(),
                description: item.description.clone(),
                episode_num: item.episode_num.clone(),
                season: item.season,
                episode: item.episode,
                icon: item.icon.clone(),
                is_new: item.is_new || item.is_premiere,
                start_at: item.start_at,
                stop_at: item.stop_at,
                pad_before_secs: rule.pad_before_secs,
                pad_after_secs: rule.pad_after_secs,
            });
            break;
        }
    }
    out
}

// ---- conflicts --------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct SlotReq {
    pub id: i64,
    pub channel_id: i64,
    pub tuner_id: i64,
    /// Padded window.
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    /// 0 = recording now, 1 = asked for by hand, 2 = from a rule.
    pub class: u8,
    pub rule_id: i64,
}

/// Decides which requests fit the tuners (a slot is a channel: two recordings of the same
/// channel share one). Priority: running, then by hand, then by rule (older rules first),
/// then earlier start. Returns, for each request that does not fit, the requests that
/// block it.
pub fn find_conflicts(
    reqs: &[SlotReq],
    tuner_counts: &HashMap<i64, i32>,
) -> HashMap<i64, Vec<i64>> {
    let mut order: Vec<&SlotReq> = reqs.iter().collect();
    order.sort_by_key(|r| (r.class, r.rule_id, r.start, r.id));
    let mut accepted: Vec<&SlotReq> = vec![];
    let mut conflicts = HashMap::new();
    for c in order {
        let count = tuner_counts.get(&c.tuner_id).copied().unwrap_or(1).max(1) as usize;
        let mut points = vec![c.start];
        points.extend(
            accepted
                .iter()
                .filter(|a| a.tuner_id == c.tuner_id && a.start > c.start && a.start < c.end)
                .map(|a| a.start),
        );
        let mut blockers: Vec<i64> = vec![];
        let mut fits = true;
        if c.class != 0 {
            for t in points {
                let active: Vec<&&SlotReq> = accepted
                    .iter()
                    .filter(|a| {
                        a.tuner_id == c.tuner_id
                            && a.start <= t
                            && t < a.end
                            && a.start < c.end
                            && a.end > c.start
                    })
                    .collect();
                let mut chans: HashSet<i64> = active.iter().map(|a| a.channel_id).collect();
                chans.insert(c.channel_id);
                if chans.len() > count {
                    fits = false;
                    blockers.extend(
                        active
                            .iter()
                            .filter(|a| a.channel_id != c.channel_id)
                            .map(|a| a.id),
                    );
                }
            }
        }
        if fits {
            accepted.push(c);
        } else {
            blockers.sort();
            blockers.dedup();
            conflicts.insert(c.id, blockers);
        }
    }
    conflicts
}

// ---- file names -------------------------------------------------------------------------

fn clean(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                ' '
            } else {
                c
            }
        })
        .collect();
    out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let out: String = out.chars().take(80).collect();
    out.trim().trim_matches('.').trim().to_string()
}

/// Where a recording goes, relative to the recordings folder, named so the ingester files it
/// as an episode of a show: `Show/Season 02/Show - S02E05 - Subtitle.mkv`. Programmes without
/// an episode number are filed under their air date: `Show/Show - 2026-12-09 1930.mkv`.
pub fn recording_rel_path(r: &Recording, ext: &str) -> String {
    let title = Some(clean(&r.title))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "Recording".into());
    let sub = r
        .subtitle
        .as_deref()
        .map(clean)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case(&title));
    let sub = sub.map(|s| format!(" - {s}")).unwrap_or_default();
    match (r.season, r.episode) {
        (Some(s), Some(e)) => format!("{title}/Season {s:02}/{title} - S{s:02}E{e:02}{sub}.{ext}"),
        _ => format!(
            "{title}/{title} - {}{sub}.{ext}",
            r.start_at.format("%Y-%m-%d %H%M")
        ),
    }
}

// ---- the scheduler and the recorder -----------------------------------------------------

impl Core {
    /// Resolves rules against the guide and creates the recordings they want.
    pub async fn evaluate_rules(&self) -> Result<usize, sqlx::Error> {
        let now = Utc::now();
        let rules: Vec<Rule> = self
            .store
            .rules()
            .await?
            .into_iter()
            .filter(|r| r.enabled)
            .collect();
        if rules.is_empty() {
            return Ok(0);
        }
        let items = self
            .store
            .upcoming(now, now + chrono::Duration::days(15))
            .await?;
        let existing: Vec<Existing> = self
            .store
            .recording_keys()
            .await?
            .into_iter()
            .map(
                |(channel_id, start, title_lower, episode_num, state)| Existing {
                    channel_id,
                    start,
                    title_lower,
                    episode_num,
                    state,
                },
            )
            .collect();
        let new = resolve_rules(&rules, &items, &existing, now);
        let mut made = 0;
        for r in &new {
            if self.store.insert_recording(r, true).await?.is_some() {
                made += 1;
            }
        }
        if made > 0 {
            tracing::info!("rules scheduled {made} recordings");
        }
        Ok(made)
    }

    /// Re-decides which waiting recordings fit the tuners and records conflicts on the rows.
    pub async fn assign_conflicts(&self) -> Result<(), sqlx::Error> {
        let now = Utc::now();
        let active = self.store.active_recordings().await?;
        let tuners = self.store.tuners().await?;
        let counts: HashMap<i64, i32> = tuners.iter().map(|t| (t.id, t.tuner_count)).collect();
        let names: HashMap<i64, String> = tuners.iter().map(|t| (t.id, t.name.clone())).collect();
        let chan_tuner = self.store.channel_tuners().await?;
        let mut reqs = vec![];
        for r in active.iter().filter(|r| r.window().1 > now) {
            let Some(ch) = r.channel_id else { continue };
            let Some(&tuner) = chan_tuner.get(&ch) else {
                continue;
            };
            let (start, end) = r.window();
            reqs.push(SlotReq {
                id: r.id,
                channel_id: ch,
                tuner_id: tuner,
                start,
                end,
                class: if r.state == "recording" {
                    0
                } else if r.rule_id.is_none() {
                    1
                } else {
                    2
                },
                rule_id: r.rule_id.unwrap_or(0),
            });
        }
        let conflicts = find_conflicts(&reqs, &counts);
        let by_id: HashMap<i64, &Recording> = active.iter().map(|r| (r.id, r)).collect();
        for req in &reqs {
            let Some(rec) = by_id.get(&req.id) else {
                continue;
            };
            if rec.state == "recording" {
                continue;
            }
            match conflicts.get(&req.id) {
                Some(blockers) => {
                    let who: Vec<String> = blockers
                        .iter()
                        .filter_map(|b| by_id.get(b))
                        .map(|b| format!("{} ({})", b.title, b.channel_name))
                        .collect();
                    let msg = format!(
                        "{} has no free tuner slot ({}): also recording {}",
                        names
                            .get(&req.tuner_id)
                            .map(String::as_str)
                            .unwrap_or("the tuner"),
                        counts.get(&req.tuner_id).copied().unwrap_or(1),
                        who.join(", ")
                    );
                    if rec.state != "conflict" || rec.detail.as_deref() != Some(&msg) {
                        self.store
                            .set_recording_state(rec.id, "conflict", Some(&msg))
                            .await?;
                    }
                }
                None if rec.state == "conflict" => {
                    self.store
                        .set_recording_state(rec.id, "scheduled", None)
                        .await?
                }
                None => {}
            }
        }
        Ok(())
    }

    /// Starts recordings whose time has come; marks the ones that were missed.
    pub async fn start_due(self: &Arc<Self>) -> Result<(), sqlx::Error> {
        let now = Utc::now();
        let dir = self.settings.recordings_dir.clone();
        for r in self.store.active_recordings().await? {
            let (start, end) = r.window();
            if r.state != "scheduled" || start > now {
                continue;
            }
            if end <= now + chrono::Duration::seconds(10) {
                self.store
                    .set_recording_state(
                        r.id,
                        "failed",
                        Some("missed: the server was not running or the tuner was busy"),
                    )
                    .await?;
                continue;
            }
            if self.running.lock().unwrap().contains_key(&r.id) {
                continue;
            }
            let Some(dir) = dir.clone() else {
                self.store
                    .set_recording_state(r.id, "failed", Some("recordings_dir is not configured"))
                    .await?;
                continue;
            };
            let stop = Arc::new(Notify::new());
            self.running.lock().unwrap().insert(r.id, stop.clone());
            let me = self.clone();
            tokio::spawn(async move {
                let id = r.id;
                if let Err(e) = me.record(r, dir, stop).await {
                    tracing::warn!(recording = id, "recording failed: {e}");
                    let _ = me
                        .store
                        .mark_recording_finished(id, "failed", Some(&e.to_string()), None)
                        .await;
                }
                me.running.lock().unwrap().remove(&id);
                me.slots.remove_recording(id);
                me.dvr_dirty
                    .store(true, std::sync::atomic::Ordering::Relaxed);
            });
        }
        Ok(())
    }

    /// Asks a running recording to stop (it keeps what it has).
    pub fn stop_recording(&self, id: i64) -> bool {
        match self.running.lock().unwrap().get(&id) {
            Some(n) => {
                n.notify_one();
                true
            }
            None => false,
        }
    }

    async fn record(&self, rec: Recording, dir: PathBuf, stop: Arc<Notify>) -> anyhow::Result<()> {
        let ch_id = rec
            .channel_id
            .ok_or_else(|| anyhow::anyhow!("the channel no longer exists"))?;
        let ch = self
            .store
            .channel(0, ch_id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("the channel no longer exists"))?;
        let tuner = self
            .store
            .tuner(ch.tuner_id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("the tuner no longer exists"))?;
        // The built-in channels are recorded from their own playout (a local HLS playlist); the
        // hold keeps that run alive until the recording ends.
        let mut _hold = None;
        let mut input = ch.stream_url.clone();
        let from_playout = crate::virt::parse_channel_url(&ch.stream_url).is_some();
        if from_playout {
            let p = self.playout.get().ok_or_else(|| {
                anyhow::anyhow!("recording the built-in channels needs ffmpeg playout")
            })?;
            let pc = self
                .playout_channel(&ch)
                .await
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            let hold = p.hold(&pc, None).await?;
            input = hold.playlist_path().to_string_lossy().into_owned();
            _hold = Some(hold);
        }
        self.slots.add_recording(rec.id, ch.tuner_id, ch.id);
        if let Some(live) = &self.live {
            live.make_room(ch.tuner_id, tuner.tuner_count as usize, ch.id)
                .await;
        }
        let ext = self.settings.container.ext();
        let mut rel = recording_rel_path(&rec, ext);
        let mut n = 2;
        while tokio::fs::try_exists(dir.join(&rel)).await.unwrap_or(false) {
            rel =
                recording_rel_path(&rec, ext).replace(&format!(".{ext}"), &format!(" ({n}).{ext}"));
            n += 1;
        }
        let path = dir.join(&rel);
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        self.store.mark_recording_started(rec.id, &rel).await?;
        let end = rec.window().1;
        let mut stopped = false;
        let mut last_error = None;
        for attempt in 1..=3 {
            let remaining = (end - Utc::now()).num_seconds();
            if remaining < 5 {
                break;
            }
            tracing::info!(recording = rec.id, channel = %ch.name, title = %rec.title, attempt, "recording started");
            let mut cmd = Command::new(&self.settings.ffmpeg_path);
            cmd.args([
                "-hide_banner",
                "-loglevel",
                "warning",
                "-y",
                "-fflags",
                "+genpts",
            ]);
            if from_playout {
                cmd.args(["-allowed_extensions", "ALL"]);
            }
            // playlist-specified request headers go in front of the input
            let (plain_input, headers) = if from_playout {
                (input.clone(), vec![])
            } else {
                crate::m3u::split_stream_url(&input)
            };
            cmd.args(crate::m3u::ffmpeg_header_args(&headers));
            cmd.args(["-i", &plain_input, "-t", &remaining.to_string()]);
            cmd.args([
                "-map",
                "0:v:0?",
                "-map",
                "0:a?",
                "-c",
                "copy",
                "-avoid_negative_ts",
                "make_zero",
                "-f",
                self.settings.container.format(),
            ]);
            cmd.arg(&path)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            let mut child = cmd.spawn()?;
            let mut stdin = child.stdin.take();
            let stderr = child.stderr.take();
            let log = tokio::spawn(async move {
                use tokio::io::AsyncReadExt;
                let mut s = String::new();
                if let Some(mut e) = stderr {
                    let _ = e.read_to_string(&mut s).await;
                }
                s
            });
            let status = tokio::select! {
                s = child.wait() => s?,
                _ = stop.notified() => {
                    stopped = true;
                    if let Some(si) = stdin.as_mut() {
                        let _ = si.write_all(b"q").await;
                        let _ = si.flush().await;
                    }
                    match tokio::time::timeout(Duration::from_secs(15), child.wait()).await {
                        Ok(s) => s?,
                        Err(_) => {
                            let _ = child.kill().await;
                            child.wait().await?
                        }
                    }
                }
            };
            drop(stdin);
            let log = log.await.unwrap_or_default();
            let size = tokio::fs::metadata(&path)
                .await
                .map(|m| m.len())
                .unwrap_or(0);
            if status.success() || stopped {
                last_error = None;
                break;
            }
            let tail: Vec<&str> = log.lines().rev().take(2).collect();
            last_error = Some(format!(
                "ffmpeg exited with {status}: {}",
                tail.into_iter().rev().collect::<Vec<_>>().join(" | ")
            ));
            if size >= MIN_BYTES && (end - Utc::now()).num_seconds() > 30 {
                // a stream that dropped part-way: keep what there is
                break;
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        let size = tokio::fs::metadata(&path)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        if size < MIN_BYTES {
            let _ = tokio::fs::remove_file(&path).await;
            anyhow::bail!(last_error.unwrap_or_else(|| "nothing was recorded".into()));
        }
        let detail = last_error.map(|e| format!("stopped early: {e}"));
        self.store
            .mark_recording_finished(
                rec.id,
                if detail.is_some() {
                    "failed"
                } else {
                    "recorded"
                },
                detail.as_deref(),
                Some(size as i64),
            )
            .await?;
        tracing::info!(recording = rec.id, bytes = size, "recording finished");
        if let Some(sink) = &self.sink {
            sink.recorded(&rel, size).await;
        }
        if let Some(rule) = rec.rule_id {
            if let Err(e) = self.apply_retention(rule, &dir).await {
                tracing::warn!(rule, "retention: {e}");
            }
        }
        Ok(())
    }

    /// Keeps the newest `keep_last` recorded episodes of a rule and deletes the rest.
    pub async fn apply_retention(&self, rule: i64, dir: &Path) -> anyhow::Result<usize> {
        let Some(r) = self.store.rule(rule).await? else {
            return Ok(0);
        };
        let Some(keep) = r.keep_last.filter(|k| *k > 0) else {
            return Ok(0);
        };
        let recorded = self.store.recorded_for_rule(rule).await?;
        let mut n = 0;
        for old in recorded.into_iter().skip(keep as usize) {
            self.remove_recording_files(&old, dir).await;
            self.store.delete_recording(old.id).await?;
            n += 1;
        }
        Ok(n)
    }

    pub async fn remove_recording_files(&self, rec: &Recording, dir: &Path) {
        let Some(rel) = rec.file_path.as_deref() else {
            return;
        };
        let path = dir.join(rel);
        if !path.starts_with(dir) || rel.split('/').any(|c| c == "..") {
            return;
        }
        let _ = tokio::fs::remove_file(&path).await;
        // tidy empty show / season folders
        let mut p = path.parent().map(Path::to_path_buf);
        while let Some(d) = p.filter(|d| d != dir && d.starts_with(dir)) {
            if tokio::fs::remove_dir(&d).await.is_err() {
                break;
            }
            p = d.parent().map(Path::to_path_buf);
        }
        if let Some(sink) = &self.sink {
            sink.removed(rel).await;
        }
    }

    /// After a restart: recordings that were running are finished (partial files are kept) or rescheduled.
    pub async fn recover_recordings(&self) -> anyhow::Result<()> {
        let Some(dir) = self.settings.recordings_dir.clone() else {
            return Ok(());
        };
        for r in self.store.recordings(&["recording".to_string()]).await? {
            let size = match &r.file_path {
                Some(p) => tokio::fs::metadata(dir.join(p))
                    .await
                    .map(|m| m.len())
                    .unwrap_or(0),
                None => 0,
            };
            if size >= MIN_BYTES {
                self.store
                    .mark_recording_finished(
                        r.id,
                        "failed",
                        Some("interrupted by a server restart"),
                        Some(size as i64),
                    )
                    .await?;
                if let (Some(sink), Some(p)) = (&self.sink, &r.file_path) {
                    sink.recorded(p, size).await;
                }
            } else {
                self.store
                    .set_recording_state(r.id, "scheduled", None)
                    .await?;
            }
        }
        Ok(())
    }

    /// One scheduler pass.
    pub async fn dvr_tick(self: &Arc<Self>, evaluate: bool) {
        if evaluate {
            if let Err(e) = self.evaluate_rules().await {
                tracing::warn!("evaluating rules: {e}");
            }
        }
        if let Err(e) = self.assign_conflicts().await {
            tracing::warn!("finding conflicts: {e}");
        }
        if let Err(e) = self.start_due().await {
            tracing::warn!("starting recordings: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn t(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 10, h, m, 0).unwrap()
    }

    fn item(id: i64, ch: i64, title: &str, start: (u32, u32), mins: i64) -> UpcomingRow {
        UpcomingRow {
            programme_id: id,
            channel_id: ch,
            tuner_id: 1,
            channel_name: format!("Ch{ch}"),
            title: title.into(),
            subtitle: None,
            description: None,
            episode_num: None,
            season: None,
            episode: None,
            categories: vec![],
            icon: None,
            is_new: false,
            is_premiere: false,
            start_at: t(start.0, start.1),
            stop_at: t(start.0, start.1) + chrono::Duration::minutes(mins),
        }
    }

    fn series(id: i64, title: &str) -> Rule {
        Rule {
            id,
            kind: "series".into(),
            title: Some(title.into()),
            keyword: None,
            channel_id: None,
            new_only: false,
            pad_before_secs: 60,
            pad_after_secs: 120,
            keep_last: None,
            enabled: true,
            created_at: t(0, 0),
        }
    }

    fn keyword(id: i64, k: &str) -> Rule {
        Rule {
            kind: "keyword".into(),
            title: None,
            keyword: Some(k.into()),
            ..series(id, "")
        }
    }

    #[test]
    fn series_rule_matches_title_exactly_ignoring_case() {
        let r = series(1, "Neighbours");
        assert!(rule_matches(&r, &item(1, 1, "neighbours", (18, 0), 30)));
        assert!(rule_matches(&r, &item(1, 1, " Neighbours ", (18, 0), 30)));
        assert!(!rule_matches(
            &r,
            &item(1, 1, "Neighbours: Best Of", (18, 0), 30)
        ));
        let mut off = r.clone();
        off.enabled = false;
        assert!(!rule_matches(&off, &item(1, 1, "Neighbours", (18, 0), 30)));
        let mut chan = r;
        chan.channel_id = Some(2);
        assert!(!rule_matches(&chan, &item(1, 1, "Neighbours", (18, 0), 30)));
    }

    #[test]
    fn new_only_needs_a_new_or_premiere_flag() {
        let mut r = series(1, "Show");
        r.new_only = true;
        let mut i = item(1, 1, "Show", (18, 0), 30);
        assert!(!rule_matches(&r, &i));
        i.is_new = true;
        assert!(rule_matches(&r, &i));
        i.is_new = false;
        i.is_premiere = true;
        assert!(rule_matches(&r, &i));
    }

    #[test]
    fn keyword_rule_searches_title_description_and_categories() {
        let r = keyword(1, "cricket");
        let mut i = item(1, 1, "Sports Tonight", (18, 0), 30);
        assert!(!rule_matches(&r, &i));
        i.description = Some("Highlights of the Cricket test".into());
        assert!(rule_matches(&r, &i));
        i.description = None;
        i.categories = vec!["Sport".into(), "CRICKET".into()];
        assert!(rule_matches(&r, &i));
        assert!(rule_matches(&keyword(2, "tonight"), &i));
        assert!(!rule_matches(&keyword(3, "  "), &i));
    }

    #[test]
    fn resolution_applies_padding_skips_existing_and_repeats() {
        let now = t(12, 0);
        let rules = vec![series(1, "Show")];
        let mut a = item(1, 1, "Show", (18, 0), 30);
        a.episode_num = Some("S01E01".into());
        let mut b = item(2, 1, "Show", (19, 0), 30);
        b.episode_num = Some("S01E02".into());
        let mut repeat = item(3, 2, "Show", (20, 0), 30);
        repeat.episode_num = Some("S01E01".into()); // the same episode on another channel
        let past = item(4, 1, "Show", (9, 0), 30);
        let items = vec![past, a, b, repeat];
        let out = resolve_rules(&rules, &items, &[], now);
        assert_eq!(
            out.iter()
                .map(|r| r.programme_id.unwrap())
                .collect::<Vec<_>>(),
            [1, 2],
            "the past item and the repeat are skipped"
        );
        assert_eq!((out[0].pad_before_secs, out[0].pad_after_secs), (60, 120));
        assert_eq!(out[0].rule_id, Some(1));

        // b already exists (even cancelled): not scheduled again; a recorded episode blocks its repeat
        let existing = vec![
            Existing {
                channel_id: Some(1),
                start: t(19, 0),
                title_lower: "show".into(),
                episode_num: Some("S01E02".into()),
                state: "cancelled".into(),
            },
            Existing {
                channel_id: Some(5),
                start: t(8, 0),
                title_lower: "show".into(),
                episode_num: Some("S01E01".into()),
                state: "recorded".into(),
            },
        ];
        assert!(resolve_rules(&rules, &items, &existing, now).is_empty());
        // a failed earlier recording of the episode does not block it
        let existing = vec![Existing {
            channel_id: Some(5),
            start: t(8, 0),
            title_lower: "show".into(),
            episode_num: Some("S01E01".into()),
            state: "failed".into(),
        }];
        assert_eq!(resolve_rules(&rules, &items, &existing, now).len(), 2);
    }

    #[test]
    fn one_programme_matching_two_rules_is_scheduled_once_by_the_first() {
        let rules = vec![series(1, "Show"), keyword(2, "show")];
        let out = resolve_rules(&rules, &[item(1, 1, "Show", (18, 0), 30)], &[], t(12, 0));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].rule_id, Some(1));
    }

    fn req(id: i64, ch: i64, start: (u32, u32), end: (u32, u32), class: u8) -> SlotReq {
        SlotReq {
            id,
            channel_id: ch,
            tuner_id: 1,
            start: t(start.0, start.1),
            end: t(end.0, end.1),
            class,
            rule_id: id,
        }
    }

    #[test]
    fn conflicts_when_the_tuner_is_full() {
        let counts = HashMap::from([(1, 1)]);
        // two channels at once on a one-slot tuner: the manual one wins over the rule one
        let c = find_conflicts(
            &[
                req(1, 10, (18, 0), (19, 0), 2),
                req(2, 11, (18, 30), (19, 30), 1),
            ],
            &counts,
        );
        assert_eq!(c.len(), 1);
        assert_eq!(c[&1], vec![2]);
        // back to back on different channels: fine
        assert!(find_conflicts(
            &[
                req(1, 10, (18, 0), (19, 0), 2),
                req(2, 11, (19, 0), (20, 0), 2)
            ],
            &counts
        )
        .is_empty());
        // the same channel twice shares a slot
        assert!(find_conflicts(
            &[
                req(1, 10, (18, 0), (19, 5), 2),
                req(2, 10, (19, 0), (20, 0), 2)
            ],
            &counts
        )
        .is_empty());
        // two slots: two channels fit, a third does not
        let two = HashMap::from([(1, 2)]);
        let c = find_conflicts(
            &[
                req(1, 10, (18, 0), (19, 0), 2),
                req(2, 11, (18, 0), (19, 0), 2),
                req(3, 12, (18, 30), (19, 0), 2),
            ],
            &two,
        );
        assert_eq!(c.keys().copied().collect::<Vec<_>>(), [3]);
        assert_eq!(c[&3], vec![1, 2]);
    }

    #[test]
    fn running_recordings_always_win_and_other_tuners_are_independent() {
        let counts = HashMap::from([(1, 1), (2, 1)]);
        let mut running = req(5, 10, (18, 0), (19, 0), 0);
        running.rule_id = 99;
        let manual = req(1, 11, (18, 30), (19, 30), 1);
        let c = find_conflicts(&[running, manual], &counts);
        assert_eq!(c[&1], vec![5]);
        let mut other = req(2, 12, (18, 30), (19, 30), 1);
        other.tuner_id = 2;
        assert!(find_conflicts(&[req(5, 10, (18, 0), (19, 0), 0), other], &counts).is_empty());
    }

    #[test]
    fn a_late_overlap_inside_a_long_recording_is_found() {
        // the candidate starts first but an accepted recording starts inside its window
        let counts = HashMap::from([(1, 1)]);
        let c = find_conflicts(
            &[
                req(1, 10, (18, 40), (19, 40), 1),
                req(2, 11, (18, 0), (20, 0), 2),
            ],
            &counts,
        );
        assert_eq!(c[&2], vec![1]);
    }

    fn rec(title: &str, sub: Option<&str>, season: Option<i32>, episode: Option<i32>) -> Recording {
        Recording {
            id: 1,
            rule_id: None,
            channel_id: Some(1),
            programme_id: None,
            channel_name: "x".into(),
            title: title.into(),
            subtitle: sub.map(str::to_string),
            description: None,
            episode_num: None,
            season,
            episode,
            icon: None,
            is_new: false,
            start_at: t(19, 30),
            stop_at: t(20, 0),
            pad_before_secs: 0,
            pad_after_secs: 0,
            state: "scheduled".into(),
            detail: None,
            file_path: None,
            size_bytes: None,
            started_at: None,
            finished_at: None,
            created_at: t(0, 0),
            title_id: None,
        }
    }

    #[test]
    fn file_names() {
        assert_eq!(
            recording_rel_path(
                &rec("Neighbours", Some("The: End?"), Some(2), Some(5)),
                "mkv"
            ),
            "Neighbours/Season 02/Neighbours - S02E05 - The End.mkv"
        );
        assert_eq!(
            recording_rel_path(&rec("AC/DC: Live", None, None, None), "ts"),
            "AC DC Live/AC DC Live - 2026-12-10 1930.ts"
        );
        assert_eq!(
            recording_rel_path(&rec("  ", None, Some(1), Some(1)), "mkv"),
            "Recording/Season 01/Recording - S01E01.mkv"
        );
        assert!(recording_rel_path(&rec(&"x".repeat(300), None, None, None), "mkv").len() < 200);
    }
}
