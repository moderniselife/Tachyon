//! Data types: the channel template (same format as Syndicate's `channels.toml`), the catalog
//! snapshot the planner works from, planned items and rotation state.

use std::collections::BTreeMap;

use chrono::{
    DateTime, Duration, FixedOffset, Local, LocalResult, NaiveDate, NaiveDateTime, NaiveTime,
    TimeZone, Utc,
};
use serde::{Deserialize, Serialize};

use crate::classify::{Classified, ShowOverride};

pub const MIN: i64 = 60_000;

// ------------------------------------------------------------------ template

/// One pool name or several (`pool = "a"` or `pool = ["a", "b"]`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PoolRef {
    One(String),
    Many(Vec<String>),
}

impl PoolRef {
    pub fn names(&self) -> Vec<&str> {
        match self {
            PoolRef::One(s) => vec![s.as_str()],
            PoolRef::Many(v) => v.iter().map(String::as_str).collect(),
        }
    }
}

/// `block = 2` or `block = [1, 3]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Block {
    Fixed(i64),
    Range(Vec<i64>),
}

impl Block {
    pub fn bounds(&self) -> (i64, i64) {
        match self {
            Block::Fixed(n) => (*n, *n),
            Block::Range(v) => match v.as_slice() {
                [] => (1, 2),
                [a] => (*a, *a),
                [a, b, ..] => (*a, (*b).max(*a)),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Slot {
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pool: Option<PoolRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<Block>,
    #[serde(default)]
    pub strip: bool,
    #[serde(default)]
    pub tentpole: bool,
    #[serde(default)]
    pub marathon: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<String>,
}

/// A content bucket. Shows are chosen by `kinds`/genres/ratings; movie pools set `movies`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Pool {
    #[serde(default)]
    pub kinds: Vec<String>,
    #[serde(default)]
    pub exclude_kinds: Vec<String>,
    #[serde(default)]
    pub shows: Vec<String>,
    #[serde(default)]
    pub exclude_shows: Vec<String>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub exclude_genres: Vec<String>,
    pub max_rating: Option<String>,
    pub min_rating: Option<String>,
    pub min_episodes: Option<usize>,
    #[serde(default)]
    pub movies: bool,
    pub min_minutes: Option<f64>,
    pub max_minutes: Option<f64>,
    #[serde(default)]
    pub prefer: Vec<String>,
    pub prefer_boost: Option<f64>,
}

pub const DAY_KEYS: [&str; 10] = [
    "daily",
    "weekday",
    "weekend",
    "saturday",
    "sunday",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
];

/// A channel's programming template: slots per day type plus the pools they draw from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Template {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<PoolRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align_minutes: Option<i64>,
    /// Single-show channel: one title or several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<PoolRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<Block>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<String>,
    #[serde(default)]
    pub require_all_pools: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_shows: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily: Option<Vec<Slot>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekday: Option<Vec<Slot>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weekend: Option<Vec<Slot>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saturday: Option<Vec<Slot>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sunday: Option<Vec<Slot>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monday: Option<Vec<Slot>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tuesday: Option<Vec<Slot>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wednesday: Option<Vec<Slot>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thursday: Option<Vec<Slot>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub friday: Option<Vec<Slot>>,
    #[serde(default)]
    pub pools: BTreeMap<String, Pool>,
}

impl Template {
    pub fn slots_for_key(&self, key: &str) -> Option<&Vec<Slot>> {
        match key {
            "daily" => self.daily.as_ref(),
            "weekday" => self.weekday.as_ref(),
            "weekend" => self.weekend.as_ref(),
            "saturday" => self.saturday.as_ref(),
            "sunday" => self.sunday.as_ref(),
            "monday" => self.monday.as_ref(),
            "tuesday" => self.tuesday.as_ref(),
            "wednesday" => self.wednesday.as_ref(),
            "thursday" => self.thursday.as_ref(),
            "friday" => self.friday.as_ref(),
            _ => None,
        }
    }

    pub fn slots_for_key_mut(&mut self, key: &str) -> Option<&mut Option<Vec<Slot>>> {
        Some(match key {
            "daily" => &mut self.daily,
            "weekday" => &mut self.weekday,
            "weekend" => &mut self.weekend,
            "saturday" => &mut self.saturday,
            "sunday" => &mut self.sunday,
            "monday" => &mut self.monday,
            "tuesday" => &mut self.tuesday,
            "wednesday" => &mut self.wednesday,
            "thursday" => &mut self.thursday,
            "friday" => &mut self.friday,
            _ => return None,
        })
    }

    pub fn all_slots(&self) -> impl Iterator<Item = &Slot> {
        DAY_KEYS
            .iter()
            .filter_map(|k| self.slots_for_key(k))
            .flatten()
    }

    /// A single-show template (`show = ...`) gets its one daily slot; idempotent.
    pub fn normalize(&mut self, day_start: &str) {
        if let Some(show) = &self.show {
            if DAY_KEYS
                .iter()
                .all(|k| self.slots_for_key(k).is_none_or(|s| s.is_empty()))
            {
                let titles = show.names().join("|");
                self.daily = Some(vec![Slot {
                    at: day_start.to_owned(),
                    pool: Some(PoolRef::One(format!("show:{titles}"))),
                    block: Some(self.block.clone().unwrap_or(Block::Range(vec![3, 6]))),
                    ..Default::default()
                }]);
                if self.style.is_none() {
                    self.style = Some("none".into());
                }
                self.require_all_pools = true;
            }
        }
    }

    /// Every pool name any slot or the fallback uses.
    pub fn pool_names(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut push = |r: &PoolRef| {
            for n in r.names() {
                if !out.iter().any(|x| x == n) {
                    out.push(n.to_owned());
                }
            }
        };
        for s in self.all_slots() {
            if let Some(p) = &s.pool {
                push(p);
            }
        }
        if let Some(f) = &self.fallback {
            push(f);
        }
        out
    }
}

/// Global planner settings (`[settings]` in Syndicate's config) and per-show overrides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub day_start: String,
    pub run_at: String,
    pub days_ahead: i64,
    pub align_minutes: i64,
    pub max_pad_minutes: i64,
    pub max_overrun_minutes: i64,
    pub max_early_minutes: i64,
    pub movie_repeat_days: i64,
    pub min_shows: usize,
    pub seed: String,
    /// "local" (the server's zone) or a fixed offset such as "+10:00".
    pub timezone: String,
    pub shows: BTreeMap<String, ShowOverride>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            day_start: "05:00".into(),
            run_at: "04:30".into(),
            days_ahead: 3,
            align_minutes: 0,
            max_pad_minutes: 10,
            max_overrun_minutes: 8,
            max_early_minutes: 6,
            movie_repeat_days: 21,
            min_shows: 4,
            seed: "syndicate".into(),
            timezone: "local".into(),
            shows: BTreeMap::new(),
        }
    }
}

impl Settings {
    pub fn zone(&self) -> Zone {
        Zone::parse(&self.timezone)
    }
    pub fn day_start_time(&self) -> NaiveTime {
        parse_hm(&self.day_start)
            .unwrap_or_else(|| NaiveTime::from_hms_opt(5, 0, 0).expect("valid"))
    }
    pub fn override_for(&self, title: &str) -> Option<&ShowOverride> {
        let t = title.to_lowercase();
        self.shows
            .iter()
            .find(|(k, _)| k.to_lowercase() == t)
            .map(|(_, v)| v)
    }
}

pub fn parse_hm(s: &str) -> Option<NaiveTime> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    NaiveTime::from_hms_opt(h, m, 0)
}

// ------------------------------------------------------------------ time zone

/// Where "local time" is: the server's zone, or a fixed offset (tests, containers).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Zone {
    Local,
    Fixed(FixedOffset),
}

impl Zone {
    pub fn parse(s: &str) -> Zone {
        let t = s.trim();
        if t.is_empty() || t.eq_ignore_ascii_case("local") {
            return Zone::Local;
        }
        let sign = if t.starts_with('-') { -1 } else { 1 };
        let body = t.trim_start_matches(['+', '-']);
        let (h, m) = body.split_once(':').unwrap_or((body, "0"));
        match (h.parse::<i32>(), m.parse::<i32>()) {
            (Ok(h), Ok(m)) => FixedOffset::east_opt(sign * (h * 3600 + m * 60))
                .map(Zone::Fixed)
                .unwrap_or(Zone::Local),
            _ => Zone::Local,
        }
    }

    /// Epoch ms of a local wall-clock time (DST gaps move forward an hour).
    pub fn to_ms(&self, d: NaiveDateTime) -> i64 {
        let r = match self {
            Zone::Local => Local.from_local_datetime(&d).map(|x| x.with_timezone(&Utc)),
            Zone::Fixed(o) => o.from_local_datetime(&d).map(|x| x.with_timezone(&Utc)),
        };
        match r {
            LocalResult::Single(x) => x.timestamp_millis(),
            LocalResult::Ambiguous(a, _) => a.timestamp_millis(),
            LocalResult::None => self.to_ms(d + Duration::hours(1)),
        }
    }

    pub fn from_ms(&self, ms: i64) -> NaiveDateTime {
        let u = DateTime::<Utc>::from_timestamp_millis(ms).unwrap_or_default();
        match self {
            Zone::Local => u.with_timezone(&Local).naive_local(),
            Zone::Fixed(o) => u.with_timezone(o).naive_local(),
        }
    }

    /// The broadcast day `now` falls in (before `day_start` it is still yesterday's).
    pub fn broadcast_day(&self, now: DateTime<Utc>, day_start: NaiveTime) -> NaiveDate {
        let l = self.from_ms(now.timestamp_millis());
        if l.time() < day_start {
            l.date() - Duration::days(1)
        } else {
            l.date()
        }
    }

    pub fn day_bounds(&self, date: NaiveDate, day_start: NaiveTime) -> (i64, i64) {
        (
            self.to_ms(date.and_time(day_start)),
            self.to_ms((date + Duration::days(1)).and_time(day_start)),
        )
    }
}

// ------------------------------------------------------------------ catalog

#[derive(Debug, Clone, PartialEq)]
pub struct Episode {
    /// Episode title id.
    pub id: i64,
    pub s: i32,
    pub e: i32,
    pub title: String,
    pub duration_ms: i64,
    pub part: bool,
}

#[derive(Debug, Clone)]
pub struct Show {
    pub key: String,
    pub title: String,
    pub year: Option<i32>,
    pub genres: Vec<String>,
    pub rating: Option<String>,
    pub episodes: Vec<Episode>,
    pub avg_duration: f64,
    pub c: Classified,
}

impl Show {
    pub fn level(&self) -> u8 {
        self.c.level
    }
}

#[derive(Debug, Clone)]
pub struct Movie {
    pub id: i64,
    pub title: String,
    pub year: Option<i32>,
    pub genres: Vec<String>,
    pub rating: Option<String>,
    pub level: u8,
    pub duration_ms: i64,
}

/// An immutable, classified snapshot of the library.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub shows: Vec<Show>,
    pub movies: Vec<Movie>,
}

// ------------------------------------------------------------------ plan output

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemKind {
    Content,
    /// Time with nothing scheduled: filler, or the offline slate.
    Gap,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    pub kind: ItemKind,
    /// Episode or movie title id (0 for gaps).
    pub title_id: i64,
    pub start_ms: i64,
    pub duration_ms: i64,
    pub title: String,
    /// "S01E02 Name" or the movie year.
    pub label: String,
    pub level: u8,
    pub episode: bool,
    /// Why a gap exists: break, flex, empty, zone, close.
    pub why: String,
    /// The slot (`at`) that produced it.
    pub slot: String,
    /// A programme on a friend's Plex server (title_id is 0); only manual/imported lineups.
    pub remote: Option<RemoteRef>,
}

impl Item {
    pub fn end_ms(&self) -> i64 {
        self.start_ms + self.duration_ms
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DayPlan {
    pub channel: i32,
    pub date: NaiveDate,
    pub start_ms: i64,
    pub end_ms: i64,
    pub items: Vec<Item>,
}

/// Rotation state: shuffle queues (shared by every channel), ordered cursors (per channel and
/// show) and when each movie last aired.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct State {
    #[serde(default)]
    pub queues: BTreeMap<String, Vec<i64>>,
    #[serde(default)]
    pub cursors: BTreeMap<String, usize>,
    #[serde(default)]
    pub movie_last: BTreeMap<i64, String>,
}

/// A programme that lives on a friend's Plex server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct RemoteRef {
    #[serde(rename = "machineIdentifier")]
    pub machine_identifier: String,
    #[serde(rename = "ratingKey")]
    pub rating_key: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode: Option<i32>,
    #[serde(rename = "durationMs", default)]
    pub duration_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<String>,
}

/// The channel as the planner needs it.
#[derive(Debug, Clone)]
pub struct ChannelSpec {
    pub id: i64,
    pub number: i32,
    pub name: String,
    pub kind: String,
    pub classification: String,
    pub template: Template,
    pub enabled: bool,
    /// Manual/imported channels: `{"lineup": [...]}`; AI channels keep their brief here too.
    pub config: serde_json::Value,
    pub allow_friend_servers: bool,
}

/// One programme of a manual (imported) channel's looping lineup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct LineupItem {
    #[serde(rename = "titleId", default, skip_serializing_if = "Option::is_none")]
    pub title_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<RemoteRef>,
    #[serde(rename = "durationMs")]
    pub duration_ms: i64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub label: String,
    /// Tunarr flex: airs as a gap (the slate or filler) for `duration_ms`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub flex: bool,
    /// Imported programme that is not in the library: keeps its place and length as a gap.
    #[serde(default, skip_serializing_if = "is_false")]
    pub missing: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// The lineup of a manual channel (`config.lineup`).
pub fn lineup_of(config: &serde_json::Value) -> Vec<LineupItem> {
    config
        .get("lineup")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}
