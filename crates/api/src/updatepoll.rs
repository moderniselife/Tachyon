//! Server updates, decided by a poll. A new build that is waiting to go in is put to a vote on
//! Discord (a poll in the admin's webhook channel, or posted by the admin's bot) and in the apps
//! (the "restart coming" banner of whoever is watching): now, in an hour, in three hours, tonight
//! at 3 am, or tomorrow. The poll closes after an hour, or as soon as everyone who is watching has
//! voted. The most votes win, a tie goes to the later time, no votes means three hours. Whatever
//! is chosen, an update never waits longer than 24 hours after it was staged, and it goes in
//! earlier when nobody is watching.
//!
//! The deploy scripts run outside Tachyon (`deploy/`): `auto-update.sh` stages a build and writes
//! `update-staged.json` (what changed, whether it is urgent); this module writes the decided time
//! to `deploy-at` (unix seconds), which `deploy-when-idle.sh` waits for. An urgent build (a commit
//! with an `Urgent:` line) skips the poll: it is announced and goes in after five minutes.
//!
//! The decisions are plain functions ([`advance`], [`decide`], [`tally`], [`times`]) so they are
//! tested with real numbers; [`run`] carries them out against Discord, and is tested against a
//! fake Discord server.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use axum::extract::{Path as UrlPath, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use chrono::{Days, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::admin::AdminAuthed;
use crate::discordapi::{Client, Target};
use crate::error::ApiError;
use crate::{ApiState, Authed};

const CONFIG_KEY: &str = "update_poll";
const STATE_KEY: &str = "update_poll_state";
pub const DEFAULT_TZ: &str = "Australia/Sydney";

/// How long the vote stays open.
pub const POLL_SECS: i64 = 3600;
/// The longest a staged build waits.
pub const MAX_WAIT_SECS: i64 = 24 * 3600;
/// An urgent fix goes in this long after it is announced.
pub const URGENT_SECS: i64 = 300;
/// What no votes means.
pub const DEFAULT_CHOICE: &str = "3h";
/// Tries at posting to Discord before giving up on it (the apps still vote).
const MAX_POST_TRIES: u32 = 5;

/// The choices, in the order they are shown.
pub const CHOICES: [(&str, &str); 5] = [
    ("now", "Now"),
    ("1h", "In 1 hour"),
    ("3h", "In 3 hours"),
    ("night", "Tonight at 3 am"),
    ("tomorrow", "Tomorrow"),
];

// ---- settings -----------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Bot {
    /// A secret: written, never read back.
    pub token: String,
    pub guild_id: String,
    pub channel_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    /// Off: updates go in when nobody is watching, as before.
    pub enabled: bool,
    /// Where "Tonight at 3 am" is.
    pub timezone: String,
    /// Without a bot Discord only says how many voted, not who: count those against the people
    /// watching (3 watching and 3 votes = everyone has voted).
    pub rough_match: bool,
    pub bot: Bot,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            timezone: DEFAULT_TZ.into(),
            rough_match: true,
            bot: Bot::default(),
        }
    }
}

impl Config {
    pub fn tz(&self) -> Tz {
        self.timezone
            .parse()
            .unwrap_or(chrono_tz::Australia::Sydney)
    }

    pub fn public(&self, mode: &str) -> Value {
        json!({
            "enabled": self.enabled,
            "timezone": self.timezone,
            "roughMatch": self.rough_match,
            // the token itself never leaves the server
            "bot": { "hasToken": !self.bot.token.is_empty(), "guildId": self.bot.guild_id, "channelId": self.bot.channel_id },
            "discord": mode,
        })
    }
}

fn text(o: &Value, k: &str) -> Result<Option<String>, ApiError> {
    match o.get(k) {
        None => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.trim().to_owned())),
        Some(_) => Err(ApiError::bad_request(&format!("{k} must be text"))),
    }
}

/// The saved settings with the admin's changes applied.
pub fn merged(cur: &Config, b: &Value) -> Result<Config, ApiError> {
    let mut c = cur.clone();
    if let Some(v) = b.get("enabled") {
        c.enabled = v
            .as_bool()
            .ok_or_else(|| ApiError::bad_request("enabled is true or false"))?;
    }
    if let Some(v) = b.get("roughMatch") {
        c.rough_match = v
            .as_bool()
            .ok_or_else(|| ApiError::bad_request("roughMatch is true or false"))?;
    }
    if let Some(tz) = text(b, "timezone")? {
        let tz = if tz.is_empty() {
            DEFAULT_TZ.to_owned()
        } else {
            tz
        };
        tz.parse::<Tz>().map_err(|_| {
            ApiError::bad_request("that is not a time zone name, for example Australia/Sydney")
        })?;
        c.timezone = tz;
    }
    if let Some(o) = b.get("bot") {
        if let Some(t) = text(o, "token")?.filter(|t| !t.is_empty()) {
            if t.len() > 200 || t.chars().any(char::is_whitespace) {
                return Err(ApiError::bad_request("that does not look like a bot token"));
            }
            c.bot.token = t;
        }
        if o.get("clearToken").and_then(Value::as_bool) == Some(true) {
            c.bot = Bot::default();
        }
        for (k, slot) in [
            ("guildId", &mut c.bot.guild_id),
            ("channelId", &mut c.bot.channel_id),
        ] {
            if let Some(v) = text(o, k)? {
                if !v.chars().all(|c| c.is_ascii_digit()) || v.len() > 32 {
                    return Err(ApiError::bad_request(&format!(
                        "{k} is a Discord id (digits)"
                    )));
                }
                *slot = v;
            }
        }
    }
    Ok(c)
}

pub async fn config(pool: &sqlx::PgPool) -> Config {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
        .bind(CONFIG_KEY)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    v.and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}

async fn put_value(pool: &sqlx::PgPool, key: &str, v: Value) -> Result<(), ApiError> {
    sqlx::query("INSERT INTO settings (key, value, updated_at) VALUES ($1, $2, now()) ON CONFLICT (key) DO UPDATE SET value = $2, updated_at = now()")
        .bind(key)
        .bind(v)
        .execute(pool)
        .await?;
    Ok(())
}

/// Where polls are posted: the bot when there is one, else the webhook the admin set up for
/// notifications.
pub fn target(c: &Config, webhook_url: &str) -> Option<Target> {
    if !c.bot.token.is_empty() && !c.bot.channel_id.is_empty() {
        Some(Target::Bot {
            token: c.bot.token.clone(),
            channel: c.bot.channel_id.clone(),
        })
    } else if !webhook_url.is_empty() {
        Some(Target::Webhook {
            url: webhook_url.to_owned(),
        })
    } else {
        None
    }
}

fn mode_of(t: &Option<Target>) -> &'static str {
    match t {
        Some(Target::Bot { .. }) => "bot",
        Some(Target::Webhook { .. }) => "webhook",
        None => "none",
    }
}

// ---- what is waiting ----------------------------------------------------------------------

/// A build `auto-update.sh` has staged (`update-staged.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Staged {
    pub commit: String,
    pub staged_at: i64,
    /// The commit titles since what runs now.
    pub changes: Vec<String>,
    pub urgent: bool,
}

pub async fn read_staged(dir: &Path) -> Option<Staged> {
    let raw = tokio::fs::read(dir.join("update-staged.json")).await.ok()?;
    let s: Staged = serde_json::from_slice(&raw).ok()?;
    (!s.commit.is_empty()).then_some(s)
}

/// Whether two commit ids (one may be shortened) are the same commit.
pub fn same_commit(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    !a.is_empty() && !b.is_empty() && (a.starts_with(b) || b.starts_with(a))
}

// ---- the choices and their times ----------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Opt {
    pub id: String,
    pub label: String,
    /// When it would install, unix seconds.
    pub at: i64,
}

/// The next 03:00 in `tz` after `base`.
pub fn next_3am(base: i64, tz: Tz) -> i64 {
    let local = tz
        .timestamp_opt(base, 0)
        .single()
        .unwrap_or_else(|| tz.from_utc_datetime(&Utc::now().naive_utc()));
    let mut day = local.date_naive();
    for _ in 0..3 {
        let at = [3, 4]
            .iter()
            .find_map(|h| {
                tz.from_local_datetime(&day.and_hms_opt(*h, 0, 0)?)
                    .earliest()
            })
            .map(|d| d.timestamp());
        if let Some(t) = at.filter(|t| *t > base) {
            return t;
        }
        day = day.checked_add_days(Days::new(1)).unwrap_or(day);
    }
    base + 12 * 3600
}

/// The choices with the time each would install at if the vote were decided at `base`. Nothing
/// is later than 24 hours after the build was staged, and nothing is earlier than `base`.
pub fn times(base: i64, staged_at: i64, tz: Tz) -> Vec<Opt> {
    let deadline = staged_at + MAX_WAIT_SECS;
    CHOICES
        .iter()
        .map(|(id, label)| {
            let at = match *id {
                "now" => base,
                "1h" => base + 3600,
                "3h" => base + 3 * 3600,
                "night" => next_3am(base, tz),
                _ => deadline,
            };
            Opt {
                id: (*id).into(),
                label: (*label).into(),
                at: at.min(deadline).max(base),
            }
        })
        .collect()
}

// ---- the poll -----------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Decided {
    pub choice: String,
    pub at: i64,
    pub install_at: i64,
    /// `votes`, `everyone` (everyone watching had voted), `none` (no votes), `admin`, `urgent`.
    pub by: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Poll {
    /// The commit that was running when the build was staged: a new one means it went in.
    pub base_commit: String,
    pub build: String,
    pub changes: Vec<String>,
    pub staged_at: i64,
    pub created_at: i64,
    pub closes_at: i64,
    pub deadline: i64,
    pub urgent: bool,
    /// Signed-in viewers' votes: user id to choice.
    pub app_votes: BTreeMap<i64, String>,
    /// With a bot: Discord id to choice.
    pub discord_votes: BTreeMap<String, String>,
    /// With a webhook: only how many voted for each choice.
    pub discord_counts: BTreeMap<String, u32>,
    pub counts_unreadable: bool,
    /// The Discord message, and whether it was posted by a bot.
    pub message: Option<String>,
    pub message_by_bot: bool,
    pub post_tries: u32,
    pub post_error: Option<String>,
    pub decided: Option<Decided>,
}

impl Poll {
    pub fn is_open(&self) -> bool {
        self.decided.is_none()
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tally {
    pub counts: BTreeMap<String, u32>,
    /// Tachyon accounts that have voted, in the app or on Discord (when linked).
    pub voted: BTreeSet<i64>,
    /// Votes from Discord that can't be tied to an account.
    pub unmatched: u32,
}

impl Tally {
    pub fn total(&self) -> u32 {
        self.counts.values().sum()
    }
}

/// Counts the votes. Someone who voted in the app and on Discord (a linked account) counts once,
/// with the app's vote.
pub fn tally(p: &Poll, links: &BTreeMap<String, i64>) -> Tally {
    let mut t = Tally::default();
    for (user, choice) in &p.app_votes {
        *t.counts.entry(choice.clone()).or_default() += 1;
        t.voted.insert(*user);
    }
    for (discord, choice) in &p.discord_votes {
        match links.get(discord) {
            Some(u) if t.voted.contains(u) => {}
            Some(u) => {
                *t.counts.entry(choice.clone()).or_default() += 1;
                t.voted.insert(*u);
            }
            None => {
                *t.counts.entry(choice.clone()).or_default() += 1;
                t.unmatched += 1;
            }
        }
    }
    for (choice, n) in &p.discord_counts {
        *t.counts.entry(choice.clone()).or_default() += n;
        t.unmatched += n;
    }
    t
}

/// The winner: most votes; a tie goes to the later time; no votes is [`DEFAULT_CHOICE`].
pub fn decide<'a>(counts: &BTreeMap<String, u32>, opts: &'a [Opt]) -> &'a Opt {
    let best = opts
        .iter()
        .map(|o| counts.get(&o.id).copied().unwrap_or(0))
        .max()
        .unwrap_or(0);
    if best == 0 {
        return opts
            .iter()
            .find(|o| o.id == DEFAULT_CHOICE)
            .unwrap_or(&opts[0]);
    }
    opts.iter()
        .filter(|o| counts.get(&o.id).copied().unwrap_or(0) == best)
        .max_by_key(|o| o.at)
        .unwrap_or(&opts[0])
}

/// Everyone who is watching has voted. `watchers` has an entry per stream: the account, or `None`
/// when it is not known whose it is. Votes that can't be tied to an account (a webhook only
/// counts) cover as many of the others as there are of them, when `rough` is on.
pub fn everyone_voted(watchers: &[Option<i64>], t: &Tally, rough: bool) -> bool {
    if watchers.is_empty() {
        return false;
    }
    let people: BTreeSet<i64> = watchers.iter().flatten().copied().collect();
    let anonymous = watchers.iter().filter(|w| w.is_none()).count();
    let remaining = people.difference(&t.voted).count() + anonymous;
    remaining == 0 || (rough && t.unmatched as usize >= remaining)
}

pub struct Inputs<'a> {
    pub now: i64,
    pub running: &'a str,
    pub staged: Option<&'a Staged>,
    pub watchers: &'a [Option<i64>],
    pub links: &'a BTreeMap<String, i64>,
    pub cfg: &'a Config,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    PostPoll,
    PostUrgent,
    /// Closes the Discord poll (a bot can) and says what was decided.
    Close,
    DeployAt(Option<i64>),
    /// The build went in (or was withdrawn): say so on the message and forget the poll.
    Finished(Box<Poll>),
}

fn new_poll(s: &Staged, running: &str, now: i64) -> Poll {
    Poll {
        base_commit: running.to_owned(),
        build: s.commit.clone(),
        changes: s.changes.clone(),
        staged_at: if s.staged_at > 0 { s.staged_at } else { now },
        created_at: now,
        closes_at: now + POLL_SECS,
        deadline: (if s.staged_at > 0 { s.staged_at } else { now }) + MAX_WAIT_SECS,
        urgent: s.urgent,
        ..Poll::default()
    }
}

fn decide_poll(p: &mut Poll, inp: &Inputs, by: &str, tallied: &Tally) {
    let opts = times(inp.now, p.staged_at, inp.cfg.tz());
    let w = decide(&tallied.counts, &opts);
    p.decided = Some(Decided {
        choice: w.id.clone(),
        at: inp.now,
        install_at: w.at.min(p.deadline.max(inp.now)),
        by: by.into(),
    });
}

fn decide_urgent(p: &mut Poll, now: i64) {
    p.urgent = true;
    p.decided = Some(Decided {
        choice: "urgent".into(),
        at: now,
        install_at: now + URGENT_SECS,
        by: "urgent".into(),
    });
}

/// One step of the state machine: what to do now, given the poll (if there is one) and what is
/// going on. The poll is changed in place; what must happen outside (Discord, the `deploy-at` file)
/// comes back as effects.
pub fn advance(poll: &mut Option<Poll>, inp: &Inputs) -> Vec<Effect> {
    let waiting = inp.staged.filter(|s| !same_commit(&s.commit, inp.running));
    let mut fx = vec![];
    let Some(s) = waiting else {
        // nothing waits any more: it went in (or was withdrawn)
        if let Some(p) = poll.take() {
            fx.push(Effect::Finished(Box::new(p)));
        }
        return fx;
    };
    match poll {
        None => {
            if !inp.cfg.enabled {
                return fx;
            }
            if s.urgent {
                let mut p = new_poll(s, inp.running, inp.now);
                decide_urgent(&mut p, inp.now);
                fx.push(Effect::PostUrgent);
                fx.push(Effect::DeployAt(p.decided.as_ref().map(|d| d.install_at)));
                *poll = Some(p);
            } else if !inp.watchers.is_empty() {
                // nobody watching: nothing to vote about, it goes in when the server is quiet
                *poll = Some(new_poll(s, inp.running, inp.now));
                fx.push(Effect::PostPoll);
            }
        }
        Some(p) => {
            // a newer build replaces the waiting one; the poll and its deadline stay
            p.build = s.commit.clone();
            p.changes = s.changes.clone();
            if !inp.cfg.enabled && p.is_open() {
                let gone = Box::new(poll.take().unwrap_or_default());
                fx.push(Effect::DeployAt(None));
                fx.push(Effect::Finished(gone));
                return fx;
            }
            let urgent_now = s.urgent && !p.decided.as_ref().is_some_and(|d| d.by == "urgent");
            if urgent_now {
                let had_poll = p.is_open();
                decide_urgent(p, inp.now);
                fx.push(Effect::PostUrgent);
                if had_poll {
                    fx.push(Effect::Close);
                }
            } else if p.is_open() {
                let t = tally(p, inp.links);
                let by = if inp.now >= p.closes_at || inp.now >= p.deadline {
                    Some(if t.total() == 0 { "none" } else { "votes" })
                } else if everyone_voted(inp.watchers, &t, inp.cfg.rough_match) {
                    Some("everyone")
                } else {
                    None
                };
                if let Some(by) = by {
                    decide_poll(p, inp, by, &t);
                    fx.push(Effect::Close);
                }
            }
            fx.push(Effect::DeployAt(p.decided.as_ref().map(|d| d.install_at)));
        }
    }
    fx
}

/// An admin decides: install at `at` (now, or an hour later than planned).
pub fn admin_decide(
    poll: &mut Option<Poll>,
    s: &Staged,
    running: &str,
    now: i64,
    at: i64,
) -> Vec<Effect> {
    let mut fx = vec![];
    let had_poll = poll.as_ref().is_some_and(Poll::is_open);
    let p = poll.get_or_insert_with(|| new_poll(s, running, now));
    let at = at.min(p.deadline.max(now)).max(now);
    p.decided = Some(Decided {
        choice: if at <= now {
            "now".into()
        } else {
            "admin".into()
        },
        at: now,
        install_at: at,
        by: "admin".into(),
    });
    if had_poll {
        fx.push(Effect::Close);
    }
    fx.push(Effect::DeployAt(Some(at)));
    fx
}

#[derive(Debug, PartialEq)]
pub enum VoteError {
    NoPoll,
    Closed,
    UnknownChoice,
}

/// A signed-in viewer votes (or changes their vote) in the app.
pub fn vote(poll: &mut Option<Poll>, user: i64, choice: &str, now: i64) -> Result<(), VoteError> {
    let p = poll.as_mut().ok_or(VoteError::NoPoll)?;
    if !p.is_open() || p.urgent || now >= p.closes_at {
        return Err(VoteError::Closed);
    }
    if !CHOICES.iter().any(|(id, _)| *id == choice) {
        return Err(VoteError::UnknownChoice);
    }
    p.app_votes.insert(user, choice.to_owned());
    Ok(())
}

// ---- what people read ---------------------------------------------------------------------

fn short(s: &str, n: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= n {
        s.to_owned()
    } else {
        format!("{}…", s.chars().take(n - 1).collect::<String>())
    }
}

fn change_lines(changes: &[String]) -> String {
    let mut out: Vec<String> = changes
        .iter()
        .take(6)
        .map(|c| format!("- {}", short(c, 110)))
        .collect();
    if changes.len() > 6 {
        out.push(format!("- and {} more", changes.len() - 6));
    }
    out.join("\n")
}

fn ts(t: i64, f: &str) -> String {
    format!("<t:{t}:{f}>")
}

/// The poll's message. The times are Discord timestamps: everyone sees their own clock.
pub fn poll_content(p: &Poll, tz: Tz, now: i64) -> String {
    let o = times(now, p.staged_at, tz);
    let at = |id: &str| o.iter().find(|x| x.id == id).map(|x| x.at).unwrap_or(now);
    format!(
        "**A Tachyon update is waiting**\n{}\n\nWhen should it go in? Vote below or in the Tachyon app while you watch. Voting closes {}. It never waits longer than {}, and goes in earlier if nobody is watching.\nTonight at 3 am is {}, Tomorrow is {}.",
        change_lines(&p.changes),
        ts(p.closes_at, "R"),
        ts(p.deadline, "f"),
        ts(at("night"), "t"),
        ts(at("tomorrow"), "t"),
    )
}

pub fn decided_content(p: &Poll, d: &Decided) -> String {
    let label = CHOICES.iter().find(|(id, _)| *id == d.choice).map(|c| c.1);
    let what = match (d.by.as_str(), label) {
        ("admin", _) if d.install_at <= d.at => "An admin chose to install it now".to_owned(),
        ("admin", _) => "An admin moved it".to_owned(),
        ("urgent", _) => "An urgent fix".to_owned(),
        (_, Some(l)) => format!("The vote is decided: **{l}**"),
        _ => "Decided".to_owned(),
    };
    if d.install_at <= d.at {
        return format!(
            "**A Tachyon update is going in now.**\n{}\n\n{what}.",
            change_lines(&p.changes)
        );
    }
    format!(
        "**A Tachyon update is waiting**\n{}\n\n{what}. It installs {} ({}), or earlier if nobody is watching. Anyone still watching gets a 30 second warning first.",
        change_lines(&p.changes),
        ts(d.install_at, "t"),
        ts(d.install_at, "R"),
    )
}

fn urgent_content(p: &Poll) -> String {
    format!(
        "**An urgent fix is going in, in 5 minutes.**\n{}\n\nAnyone watching will see a warning in the app and carries on afterwards.",
        change_lines(&p.changes)
    )
}

/// The choices as the apps and the admin panel show them: label, the time it would install if
/// decided now, and the votes so far.
fn choices_json(p: &Poll, t: &Tally, tz: Tz, now: i64) -> Vec<Value> {
    times(now, p.staged_at, tz)
        .iter()
        .map(|o| json!({ "id": o.id, "label": o.label, "at": o.at, "votes": t.counts.get(&o.id).copied().unwrap_or(0) }))
        .collect()
}

/// What the apps' banner shows (`update` in `/server/notice`): the vote while it is open, the
/// urgent warning, and the decided time for a few minutes after it is made or when it is close.
/// `None` when there is nothing to tell the viewer.
pub fn notice_view(p: &Poll, t: &Tally, tz: Tz, now: i64) -> Option<Value> {
    let summary: Vec<String> = p.changes.iter().take(5).map(|c| short(c, 110)).collect();
    match &p.decided {
        None if now < p.closes_at => Some(json!({
            "state": "voting",
            "closesAt": p.closes_at,
            "installAt": null,
            "summary": summary,
            "choices": choices_json(p, t, tz, now),
            "decided": null,
        })),
        None => None,
        Some(d) => {
            let show = d.by == "urgent" && now < d.install_at + 60
                || (now < d.at + 180 || d.install_at - now <= 600) && now < d.install_at + 60;
            show.then(|| {
                json!({
                    "state": if d.by == "urgent" { "urgent" } else { "decided" },
                    "closesAt": p.closes_at,
                    "installAt": d.install_at,
                    "summary": summary,
                    "choices": choices_json(p, t, tz, d.at),
                    "decided": d.choice,
                })
            })
        }
    }
}

// ---- carrying it out ----------------------------------------------------------------------

pub struct Deps {
    pub client: Client,
    pub target: Option<Target>,
    pub dir: PathBuf,
}

async fn write_deploy_at(dir: &Path, at: Option<i64>) {
    let f = dir.join("deploy-at");
    match at {
        Some(t) => {
            let want = format!("{t}\n");
            if tokio::fs::read_to_string(&f).await.ok().as_deref() != Some(&want) {
                if let Err(e) = tokio::fs::write(&f, want).await {
                    tracing::warn!("can't write deploy-at: {e}");
                }
            }
        }
        None => {
            let _ = tokio::fs::remove_file(&f).await;
        }
    }
}

/// Reads how Discord's vote stands into the poll.
async fn sync_votes(deps: &Deps, p: &mut Poll) {
    let (Some(t), Some(id)) = (&deps.target, p.message.clone()) else {
        return;
    };
    if t.is_bot() && p.message_by_bot {
        let mut votes = BTreeMap::new();
        for (i, (choice, _)) in CHOICES.iter().enumerate() {
            match deps.client.voters(t, &id, i as u32 + 1).await {
                Ok(v) => {
                    for who in v {
                        votes.insert(who, (*choice).to_owned());
                    }
                }
                Err(e) => {
                    tracing::warn!("update poll: can't read the votes: {e}");
                    return;
                }
            }
        }
        p.discord_votes = votes;
    } else {
        match deps.client.counts(t, &id).await {
            Ok(c) if c.readable => {
                p.counts_unreadable = false;
                p.discord_counts = c
                    .answers
                    .iter()
                    .filter_map(|(a, n)| {
                        CHOICES
                            .get((*a as usize).checked_sub(1)?)
                            .map(|c| (c.0.to_owned(), *n))
                    })
                    .filter(|(_, n)| *n > 0)
                    .collect();
            }
            Ok(_) => p.counts_unreadable = true,
            Err(e) => tracing::warn!("update poll: can't read the votes: {e}"),
        }
    }
}

/// One tick: reads Discord's votes, advances the poll and does what that says.
pub async fn run(deps: &Deps, poll: &mut Option<Poll>, inp: &Inputs<'_>) {
    if let Some(p) = poll.as_mut().filter(|p| p.is_open()) {
        sync_votes(deps, p).await;
    }
    let fx = advance(poll, inp);
    for e in fx {
        match e {
            Effect::PostPoll => {}
            Effect::PostUrgent => {
                if let (Some(t), Some(p)) = (&deps.target, poll.as_mut()) {
                    match deps.client.post_text(t, &urgent_content(p)).await {
                        Ok(m) => {
                            p.message = Some(m.message_id).filter(|m| !m.is_empty());
                            p.message_by_bot = t.is_bot();
                        }
                        Err(e) => tracing::warn!("update poll: can't announce the urgent fix: {e}"),
                    }
                }
            }
            Effect::Close => {
                if let (Some(t), Some(p)) = (&deps.target, poll.as_ref()) {
                    if let (Some(id), Some(d)) = (&p.message, &p.decided) {
                        if t.is_bot() && p.message_by_bot && d.by != "urgent" {
                            if let Err(e) = deps.client.expire(t, id).await {
                                tracing::warn!("update poll: can't close the poll: {e}");
                            }
                        }
                        if d.by != "urgent" {
                            if let Err(e) = deps
                                .client
                                .edit_message(t, id, &decided_content(p, d))
                                .await
                            {
                                tracing::warn!("update poll: can't edit the message: {e}");
                            }
                        }
                    }
                }
            }
            Effect::DeployAt(at) => write_deploy_at(&deps.dir, at).await,
            Effect::Finished(p) => {
                write_deploy_at(&deps.dir, None).await;
                if let (Some(t), Some(id)) = (&deps.target, &p.message) {
                    let said = if p.decided.is_some() {
                        "**The Tachyon update is installed.**"
                    } else {
                        "**The Tachyon update went in.**"
                    };
                    let _ = deps
                        .client
                        .edit_message(t, id, &format!("{said}\n{}", change_lines(&p.changes)))
                        .await;
                    if t.is_bot() && p.message_by_bot && p.decided.is_none() {
                        let _ = deps.client.expire(t, id).await;
                    }
                }
            }
        }
    }
    // post (or try again) while the vote is open
    if let (Some(t), Some(p)) = (&deps.target, poll.as_mut()) {
        if p.is_open()
            && p.message.is_none()
            && p.post_tries < MAX_POST_TRIES
            && inp.now < p.closes_at
        {
            p.post_tries += 1;
            let answers: Vec<String> = CHOICES.iter().map(|c| c.1.to_owned()).collect();
            match deps
                .client
                .post_poll(
                    t,
                    &poll_content(p, inp.cfg.tz(), inp.now),
                    "When should the Tachyon update go in?",
                    &answers,
                    1,
                )
                .await
            {
                Ok(m) => {
                    p.message = Some(m.message_id);
                    p.message_by_bot = t.is_bot();
                    p.post_error = None;
                }
                Err(e) => {
                    tracing::warn!("update poll: can't post it: {e}");
                    p.post_error = Some(e);
                }
            }
        }
    }
}

// ---- who is watching ----------------------------------------------------------------------

/// Accounts that don't count as people watching: the health check and the look-only diagnostics
/// account.
pub async fn non_viewer_users(pool: &sqlx::PgPool) -> Vec<i64> {
    sqlx::query_scalar(
        "SELECT id FROM users WHERE name = $1 OR permissions @> '{\"diagnostics\": true}'::jsonb",
    )
    .bind(crate::canary::CANARY_USER)
    .fetch_all(pool)
    .await
    .unwrap_or_default()
}

/// One entry per stream in progress: the account, or `None` when it is not known whose it is.
pub async fn watchers(st: &ApiState) -> Vec<Option<i64>> {
    let skip = non_viewer_users(st.catalog.pool()).await;
    st.live_sessions()
        .iter()
        .filter(|s| s.get("client").and_then(Value::as_str) != Some(crate::canary::CANARY_CLIENT))
        .map(|s| {
            s.get("userId")
                .and_then(Value::as_str)
                .and_then(|u| u.parse::<i64>().ok())
                .filter(|u| *u > 0)
        })
        .filter(|u| !u.is_some_and(|u| skip.contains(&u)))
        .collect()
}

static LAST_WATCHING: AtomicI64 = AtomicI64::new(0);
/// How long after the last stream "somebody is watching" still holds (the old script's three
/// minutes).
const QUIET_SECS: i64 = 180;

/// `GET /update/watching` (this machine only, see the server's router): is anyone watching, or
/// was someone a moment ago? Also says when the vote decided the update goes in.
pub async fn watching_json(st: &ApiState) -> Value {
    let now = Utc::now().timestamp();
    let n = watchers(st).await.len();
    if n > 0 {
        LAST_WATCHING.store(now, Ordering::Relaxed);
    }
    let last = LAST_WATCHING.load(Ordering::Relaxed);
    json!({
        "watching": n > 0 || (last > 0 && now - last < QUIET_SECS),
        "streams": n,
        "quietSecs": if n > 0 { 0 } else if last > 0 { now - last } else { i64::MAX },
    })
}

async fn links(pool: &sqlx::PgPool) -> BTreeMap<String, i64> {
    sqlx::query_as::<_, (String, i64)>("SELECT discord_id, user_id FROM discord_links")
        .fetch_all(pool)
        .await
        .unwrap_or_default()
        .into_iter()
        .collect()
}

// ---- the running service ------------------------------------------------------------------

static GUARD: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn dir() -> PathBuf {
    PathBuf::from(".")
}

fn running() -> &'static str {
    option_env!("TACHYON_COMMIT").unwrap_or("")
}

async fn load_poll(pool: &sqlx::PgPool) -> Option<Poll> {
    let v: Option<Value> = sqlx::query_scalar("SELECT value FROM settings WHERE key = $1")
        .bind(STATE_KEY)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    v.and_then(|v| serde_json::from_value(v).ok())
}

async fn save_poll(pool: &sqlx::PgPool, p: &Option<Poll>) -> Result<(), ApiError> {
    match p {
        Some(p) => put_value(pool, STATE_KEY, serde_json::to_value(p).unwrap_or_default()).await,
        None => {
            sqlx::query("DELETE FROM settings WHERE key = $1")
                .bind(STATE_KEY)
                .execute(pool)
                .await?;
            Ok(())
        }
    }
}

async fn deps(st: &ApiState, cfg: &Config) -> Deps {
    let hook = crate::notify::config(st.catalog.pool())
        .await
        .map(|c| c.discord.url)
        .unwrap_or_default();
    Deps {
        client: Client::default(),
        target: target(cfg, &hook),
        dir: dir(),
    }
}

async fn tick(st: &ApiState) {
    let _g = GUARD.lock().await;
    let pool = st.catalog.pool();
    let cfg = config(pool).await;
    let staged = read_staged(&dir()).await;
    let mut poll = load_poll(pool).await;
    let before = poll.clone();
    if poll.is_none() && staged.is_none() {
        return;
    }
    let d = deps(st, &cfg).await;
    let w = watchers(st).await;
    let l = links(pool).await;
    let inp = Inputs {
        now: Utc::now().timestamp(),
        running: running(),
        staged: staged.as_ref(),
        watchers: &w,
        links: &l,
        cfg: &cfg,
    };
    run(&d, &mut poll, &inp).await;
    if poll != before {
        if let Err(e) = save_poll(pool, &poll).await {
            tracing::warn!("update poll: can't save its state: {}", e.message);
        }
    }
}

/// Looks at the waiting update every 20 seconds.
pub fn spawn(st: ApiState) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(20)).await;
            tick(&st).await;
        }
    });
}

/// `update` for `/server/notice`.
pub async fn notice_update(st: &ApiState) -> Option<Value> {
    let pool = st.catalog.pool();
    let p = load_poll(pool).await?;
    let cfg = config(pool).await;
    let l = links(pool).await;
    notice_view(&p, &tally(&p, &l), cfg.tz(), Utc::now().timestamp())
}

// ---- routes -------------------------------------------------------------------------------

pub(crate) fn router() -> Router<ApiState> {
    Router::new()
        .route("/update/poll", get(my_poll))
        .route("/update/vote", post(cast_vote))
        .route("/update/watching", get(local_watching))
}

/// Whether a request really comes from a program on this machine, not from a reverse proxy or
/// tunnel running here that forwards for someone on the internet (those always say whom for).
fn direct_local(peer: &std::net::SocketAddr, headers: &axum::http::HeaderMap) -> bool {
    peer.ip().is_loopback()
        && ![
            "x-forwarded-for",
            "x-real-ip",
            "forwarded",
            "cf-connecting-ip",
            "true-client-ip",
            "x-forwarded-host",
            "cf-ray",
        ]
        .iter()
        .any(|h| headers.contains_key(*h))
}

/// `GET /update/watching`, for this machine only (the deploy script asks it whether to wait):
/// `{ watching, streams, quietSecs }`. Anyone else gets 404.
async fn local_watching(
    State(st): State<ApiState>,
    peer: Option<axum::extract::ConnectInfo<std::net::SocketAddr>>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Value>, ApiError> {
    match peer {
        Some(axum::extract::ConnectInfo(p)) if direct_local(&p, &headers) => {
            Ok(Json(watching_json(&st).await))
        }
        _ => Err(ApiError::not_found("no such route")),
    }
}

pub(crate) fn admin_router() -> Router<ApiState> {
    Router::new()
        .route("/update-poll", get(admin_info))
        .route("/update-poll/config", put(admin_config))
        .route("/update-poll/install-now", post(install_now))
        .route("/update-poll/postpone", post(postpone))
        .route("/update-poll/discord/guilds", get(guilds))
        .route("/update-poll/discord/channels", get(channels))
        .route("/update-poll/discord/test", post(test_bot))
        .route("/users/discord", get(discord_ids))
        .route(
            "/users/:id/discord",
            put(set_discord_id).delete(clear_discord_id),
        )
}

async fn my_vote_json(st: &ApiState, user: i64) -> Value {
    let pool = st.catalog.pool();
    let p = load_poll(pool).await;
    let cfg = config(pool).await;
    let l = links(pool).await;
    let now = Utc::now().timestamp();
    let update = p
        .as_ref()
        .and_then(|p| notice_view(p, &tally(p, &l), cfg.tz(), now));
    let mine = p.as_ref().and_then(|p| p.app_votes.get(&user)).cloned();
    json!({ "update": update, "myVote": mine })
}

/// `GET /update/poll`: the vote and what this account voted for.
async fn my_poll(State(st): State<ApiState>, a: Authed) -> Json<Value> {
    Json(my_vote_json(&st, a.user).await)
}

#[derive(Deserialize)]
struct VoteBody {
    choice: String,
}

/// `POST /update/vote` `{ choice }`: one vote per account, changeable until the vote closes.
async fn cast_vote(
    State(st): State<ApiState>,
    a: Authed,
    Json(b): Json<VoteBody>,
) -> Result<Json<Value>, ApiError> {
    let _g = GUARD.lock().await;
    let pool = st.catalog.pool();
    let mut p = load_poll(pool).await;
    vote(&mut p, a.user, &b.choice, Utc::now().timestamp()).map_err(|e| match e {
        VoteError::NoPoll => ApiError::not_found("there is no update to vote on"),
        VoteError::Closed => ApiError::conflict("the vote has closed"),
        VoteError::UnknownChoice => ApiError::bad_request("that is not one of the choices"),
    })?;
    save_poll(pool, &p).await?;
    drop(_g);
    Ok(Json(my_vote_json(&st, a.user).await))
}

async fn admin_info(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let pool = st.catalog.pool();
    let cfg = config(pool).await;
    let d = deps(&st, &cfg).await;
    let staged = read_staged(&dir()).await;
    let waiting = staged
        .as_ref()
        .filter(|s| !same_commit(&s.commit, running()));
    let p = load_poll(pool).await;
    let l = links(pool).await;
    let now = Utc::now().timestamp();
    let poll = p.as_ref().map(|p| {
        let t = tally(p, &l);
        json!({
            "open": p.is_open(),
            "urgent": p.urgent,
            "createdAt": p.created_at,
            "closesAt": p.closes_at,
            "deadline": p.deadline,
            "choices": choices_json(p, &t, cfg.tz(), p.decided.as_ref().map(|d| d.at).unwrap_or(now)),
            "votes": t.total(),
            "appVotes": p.app_votes.len(),
            "decided": p.decided,
            "postedToDiscord": p.message.is_some(),
            "postError": p.post_error,
            "countsUnreadable": p.counts_unreadable,
        })
    });
    Ok(Json(json!({
        "config": cfg.public(mode_of(&d.target)),
        "waiting": waiting.map(|s| json!({ "commit": s.commit, "stagedAt": s.staged_at, "changes": s.changes, "urgent": s.urgent })),
        "poll": poll,
        "installAt": p.as_ref().and_then(|p| p.decided.as_ref()).map(|d| d.install_at),
    })))
}

async fn admin_config(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Json(b): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let _g = GUARD.lock().await;
    let pool = st.catalog.pool();
    let c = merged(&config(pool).await, &b)?;
    put_value(
        pool,
        CONFIG_KEY,
        serde_json::to_value(&c).unwrap_or_default(),
    )
    .await?;
    let d = deps(&st, &c).await;
    Ok(Json(c.public(mode_of(&d.target))))
}

/// Applies an admin's decision to what is waiting.
async fn admin_move(st: &ApiState, hours: Option<i64>) -> Result<Json<Value>, ApiError> {
    let _g = GUARD.lock().await;
    let pool = st.catalog.pool();
    let staged = read_staged(&dir())
        .await
        .filter(|s| !same_commit(&s.commit, running()))
        .ok_or_else(|| ApiError::not_found("no update is waiting"))?;
    let cfg = config(pool).await;
    let mut p = load_poll(pool).await;
    let now = Utc::now().timestamp();
    let at = match hours {
        None => now,
        Some(h) => {
            p.as_ref()
                .and_then(|p| p.decided.as_ref())
                .map(|d| d.install_at.max(now))
                .unwrap_or(now)
                + h * 3600
        }
    };
    let fx = admin_decide(&mut p, &staged, running(), now, at);
    let d = deps(st, &cfg).await;
    for e in fx {
        match e {
            Effect::DeployAt(a) => write_deploy_at(&d.dir, a).await,
            Effect::Close => {
                if let (Some(t), Some(pp)) = (&d.target, p.as_ref()) {
                    if let (Some(id), Some(dd)) = (&pp.message, &pp.decided) {
                        if t.is_bot() && pp.message_by_bot {
                            let _ = d.client.expire(t, id).await;
                        }
                        let _ = d.client.edit_message(t, id, &decided_content(pp, dd)).await;
                    }
                }
            }
            _ => {}
        }
    }
    save_poll(pool, &p).await?;
    Ok(Json(
        json!({ "installAt": p.as_ref().and_then(|p| p.decided.as_ref()).map(|d| d.install_at) }),
    ))
}

/// `POST /admin/update-poll/install-now`.
async fn install_now(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    admin_move(&st, None).await
}

/// `POST /admin/update-poll/postpone`: an hour later than planned (never past 24 hours after it
/// was staged).
async fn postpone(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    admin_move(&st, Some(1)).await
}

async fn bot_token(st: &ApiState) -> Result<(Config, String), ApiError> {
    let cfg = config(st.catalog.pool()).await;
    if cfg.bot.token.is_empty() {
        return Err(ApiError::bad_request("add the bot token first and save it"));
    }
    let t = cfg.bot.token.clone();
    Ok((cfg, t))
}

fn pairs(v: Vec<(String, String)>) -> Value {
    json!({ "items": v.into_iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>() })
}

async fn guilds(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let (_, t) = bot_token(&st).await?;
    match Client::default().guilds(&t).await {
        Ok(v) => Ok(Json(pairs(v))),
        Err(e) => Ok(Json(json!({ "items": [], "error": e }))),
    }
}

#[derive(Deserialize)]
struct GuildQ {
    guild: String,
}

async fn channels(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    Query(q): Query<GuildQ>,
) -> Result<Json<Value>, ApiError> {
    if !q.guild.chars().all(|c| c.is_ascii_digit()) || q.guild.is_empty() {
        return Err(ApiError::bad_request("guild is a Discord server id"));
    }
    let (_, t) = bot_token(&st).await?;
    match Client::default().channels(&t, &q.guild).await {
        Ok(v) => Ok(Json(pairs(v))),
        Err(e) => Ok(Json(json!({ "items": [], "error": e }))),
    }
}

/// `POST /admin/update-poll/discord/test`: does the bot work, and what does it still need?
/// `{ ok, error?, missing: [names] }`
async fn test_bot(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let (cfg, t) = bot_token(&st).await?;
    if cfg.bot.guild_id.is_empty() || cfg.bot.channel_id.is_empty() {
        return Ok(Json(
            json!({ "ok": false, "error": "pick a server and a channel first", "missing": [] }),
        ));
    }
    Ok(Json(
        match Client::default()
            .missing_permissions(&t, &cfg.bot.guild_id, &cfg.bot.channel_id)
            .await
        {
            Ok(m) if m.is_empty() => json!({ "ok": true, "missing": [] }),
            Ok(m) => {
                json!({ "ok": false, "error": format!("the bot is missing: {}", m.join(", ")), "missing": m })
            }
            Err(e) => json!({ "ok": false, "error": e, "missing": [] }),
        },
    ))
}

/// `GET /admin/users/discord`: `{ "<user id>": "<discord id>" }`
async fn discord_ids(State(st): State<ApiState>, _a: AdminAuthed) -> Result<Json<Value>, ApiError> {
    let rows: Vec<(i64, String)> = sqlx::query_as("SELECT user_id, discord_id FROM discord_links")
        .fetch_all(st.catalog.pool())
        .await?;
    Ok(Json(
        json!({ "links": rows.into_iter().map(|(u, d)| (u.to_string(), d)).collect::<BTreeMap<_, _>>() }),
    ))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdBody {
    discord_id: String,
}

/// `PUT /admin/users/:id/discord` `{ discordId }`: links the person's Discord account, so their
/// votes there match them exactly.
async fn set_discord_id(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    UrlPath(id): UrlPath<i64>,
    Json(b): Json<IdBody>,
) -> Result<StatusCode, ApiError> {
    let did = b.discord_id.trim();
    if did.is_empty() || did.len() > 32 || !did.chars().all(|c| c.is_ascii_digit()) {
        return Err(ApiError::bad_request("a Discord user id is digits only"));
    }
    let pool = st.catalog.pool();
    let exists: Option<i64> = sqlx::query_scalar("SELECT id FROM users WHERE id = $1")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    exists.ok_or_else(|| ApiError::not_found("no such user"))?;
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM discord_links WHERE discord_id = $1 OR user_id = $2")
        .bind(did)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO discord_links (user_id, discord_id) VALUES ($1, $2)")
        .bind(id)
        .bind(did)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn clear_discord_id(
    State(st): State<ApiState>,
    _a: AdminAuthed,
    UrlPath(id): UrlPath<i64>,
) -> Result<StatusCode, ApiError> {
    sqlx::query("DELETE FROM discord_links WHERE user_id = $1")
        .bind(id)
        .execute(st.catalog.pool())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests;
