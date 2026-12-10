//! AI channels: the configured LLM turns a free-text brief into a channel template in the same
//! format Syndicate uses (slots, pools, blocks, strips, tentpoles). The answer is then
//! validated and repaired deterministically (unknown shows dropped, classification enforced,
//! gaps filled) so the planner always gets something it can run.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use async_trait::async_trait;
use chrono::NaiveDate;
use serde::Serialize;
use serde_json::{json, Value};

use crate::classify::{norm_title, rating_level, KINDS, PG};
use crate::model::*;
use crate::planner::Planner;

/// The language model, as the channels see it (the API implements it over the configured provider).
#[async_trait]
pub trait Llm: Send + Sync {
    async fn complete(&self, system: &str, user: &str, max_tokens: u32) -> Result<String, String>;
}

/// One prompt and its answer, for the audit log.
#[derive(Debug, Clone, Serialize)]
pub struct Exchange {
    pub prompt: String,
    pub response: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Draft {
    pub name: String,
    pub classification: String,
    pub template: Template,
    /// What the repair step changed or dropped.
    pub notes: Vec<String>,
    pub exchanges: Vec<Exchange>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    pub number: i32,
    pub name: String,
    pub brief: String,
    pub classification: String,
    pub template: Template,
    pub notes: Vec<String>,
}

#[derive(Debug)]
pub struct AiFailure {
    pub message: String,
    pub exchanges: Vec<Exchange>,
}

impl std::fmt::Display for AiFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

// ------------------------------------------------------------------ the prompt

/// A compact view of the library for the prompt: kinds with counts and a few names, then shows
/// (title, kinds, rating, episodes), then movie genres. Capped so the prompt stays small.
pub fn catalog_summary(cat: &Catalog, max_shows: usize) -> String {
    let mut by_kind: BTreeMap<&str, Vec<&Show>> = BTreeMap::new();
    for s in cat.shows.iter().filter(|s| !s.c.disabled) {
        for k in &s.c.kinds {
            by_kind.entry(k.as_str()).or_default().push(s);
        }
    }
    let mut out = String::from("KINDS (count: top shows)\n");
    for (k, mut v) in by_kind {
        v.sort_by_key(|s| std::cmp::Reverse(s.episodes.len()));
        let names: Vec<&str> = v.iter().take(6).map(|s| s.title.as_str()).collect();
        out.push_str(&format!("{k} ({}): {}\n", v.len(), names.join(", ")));
    }
    let mut shows: Vec<&Show> = cat.shows.iter().filter(|s| !s.c.disabled).collect();
    shows.sort_by_key(|s| std::cmp::Reverse(s.episodes.len()));
    out.push_str("SHOWS (title | kinds | rating | episodes)\n");
    for s in shows.iter().take(max_shows) {
        let kinds: Vec<&str> = s.c.kinds.iter().map(String::as_str).collect();
        out.push_str(&format!(
            "{} | {} | {} | {}\n",
            s.title,
            kinds.join("/"),
            crate::classify::level_name(s.level()),
            s.episodes.len()
        ));
    }
    let mut g: BTreeMap<String, usize> = BTreeMap::new();
    for m in &cat.movies {
        for x in &m.genres {
            *g.entry(x.clone()).or_default() += 1;
        }
    }
    let genres: Vec<String> = g.iter().map(|(k, v)| format!("{k} {v}")).collect();
    out.push_str(&format!(
        "MOVIES: {} total; genres: {}\n",
        cat.movies.len(),
        genres.join(", ")
    ));
    out
}

const FORMAT: &str = r#"A channel template is JSON:
{"name": "Channel name", "classification": "fta|subscription|kids|none",
 "template": {
  "fallback": "pool_name",
  "pools": { "pool_name": {"kinds": ["sitcom"], "exclude_kinds": [], "shows": [], "exclude_shows": [], "genres": [], "max_rating": "PG", "prefer": ["Show Title"], "prefer_boost": 4.0},
             "movie_pool": {"movies": true, "genres": ["Comedy"], "max_rating": "PG", "max_minutes": 130} },
  "daily": [ {"at": "05:00", "pool": "pool_name", "block": [1, 3], "strip": false, "tentpole": false, "marathon": false} ],
  "weekday": [], "weekend": [] }}
Rules: times are HH:MM in a broadcast day that starts at 05:00 (00:30 means the early hours after that evening). Use "daily", or "weekday" plus "weekend". Slots must cover the whole day from 05:00. "block" is how many episodes of one show play back to back (1 to 4). "strip" keeps one show in the slot all week, "tentpole" puts the strongest show in the slot, "marathon" lets one show fill the slot. "pool" may be one name or a list. kinds come from this list only: "#;

fn system_prompt() -> String {
    format!("You are a TV network programmer. You build channel schedules from a library. Reply with ONLY a JSON object, no prose, no code fences.\n{FORMAT}{}.\nUse only shows listed in the library. Prefer \"kinds\" and \"prefer\" over naming many shows.", KINDS.join(", "))
}

pub fn channel_prompt(
    brief: &str,
    classification: Option<&str>,
    summary: &str,
) -> (String, String) {
    let class = classification
        .map(|c| format!("Classification must be \"{c}\".\n"))
        .unwrap_or_default();
    (
        system_prompt(),
        format!("Brief: {brief}\n{class}\nLIBRARY\n{summary}"),
    )
}

pub fn lineup_prompt(n: usize, summary: &str, existing: &[String]) -> (String, String) {
    let sys = format!("{}\nFor a lineup, reply with {{\"channels\": [ <channel template>, ... ]}} with exactly the requested number of distinct channels, each with its own name, a one-sentence \"brief\", and a full template.", system_prompt());
    let have = if existing.is_empty() {
        String::new()
    } else {
        format!(
            "Channels that already exist (do not repeat): {}\n",
            existing.join(", ")
        )
    };
    (
        sys,
        format!("Propose {n} channels that suit this library.\n{have}\nLIBRARY\n{summary}"),
    )
}

/// The first JSON object in a model answer (tolerates code fences and chatter).
pub fn extract_json(text: &str) -> Option<Value> {
    let t = text.trim();
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return Some(v);
    }
    let a = t.find('{')?;
    let b = t.rfind('}')?;
    serde_json::from_str(t.get(a..=b)?).ok()
}

// ------------------------------------------------------------------ repair

fn clean_name(s: &str) -> String {
    let n: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let n = n.trim_matches('_').to_lowercase();
    n.chars().take(40).collect()
}

fn str_list(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.trim().to_owned()))
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(s)) if !s.is_empty() => vec![s.clone()],
        _ => vec![],
    }
}

fn norm_hm(s: &str) -> Option<String> {
    let t = parse_hm(s)?;
    Some(t.format("%H:%M").to_string())
}

/// Minutes since the broadcast day start (05:00), so 00:30 sorts after 23:00.
fn day_pos(at: &str, day_start: &str) -> i64 {
    let (a, d) = (parse_hm(at), parse_hm(day_start));
    match (a, d) {
        (Some(a), Some(d)) => {
            let m = (a - d).num_minutes();
            if m < 0 {
                m + 1440
            } else {
                m
            }
        }
        _ => 0,
    }
}

struct Repair<'a> {
    settings: &'a Settings,
    class: String,
    notes: Vec<String>,
    show_titles: HashSet<String>,
    movie_genres: BTreeSet<String>,
}

impl<'a> Repair<'a> {
    fn new(cat: &'a Catalog, settings: &'a Settings, class: &str) -> Self {
        let show_titles = cat
            .shows
            .iter()
            .filter(|s| !s.c.disabled)
            .map(|s| norm_title(&s.title))
            .collect();
        let movie_genres = cat
            .movies
            .iter()
            .flat_map(|m| m.genres.iter().map(|g| g.to_lowercase()))
            .collect();
        Repair {
            settings,
            class: class.to_owned(),
            notes: vec![],
            show_titles,
            movie_genres,
        }
    }

    fn known_titles(&mut self, list: Vec<String>, what: &str) -> Vec<String> {
        let mut out = vec![];
        for t in list {
            if self.show_titles.contains(&norm_title(&t)) {
                out.push(t);
            } else {
                self.notes
                    .push(format!("dropped unknown show '{t}' from {what}"));
            }
        }
        out
    }

    fn rating(&mut self, v: Option<&Value>, what: &str) -> Option<String> {
        let r = v.and_then(|x| x.as_str())?;
        const OK: [&str; 11] = [
            "G", "PG", "M", "MA15+", "R18+", "TV-Y", "TV-G", "TV-PG", "TV-14", "TV-MA", "R",
        ];
        if OK.iter().any(|o| o.eq_ignore_ascii_case(r)) {
            Some(r.to_owned())
        } else {
            self.notes
                .push(format!("dropped unknown rating '{r}' from {what}"));
            None
        }
    }

    fn pool(&mut self, name: &str, v: &Value) -> Option<Pool> {
        let o = v.as_object()?;
        let kinds_ok = |s: &String| KINDS.contains(&s.as_str());
        let mut kinds = str_list(o.get("kinds"));
        let before = kinds.len();
        kinds.retain(kinds_ok);
        if kinds.len() != before {
            self.notes
                .push(format!("dropped unknown kinds from pool '{name}'"));
        }
        let mut ex_kinds = str_list(o.get("exclude_kinds"));
        ex_kinds.retain(kinds_ok);
        let movies = o.get("movies").and_then(|x| x.as_bool()).unwrap_or(false);
        let mut genres = str_list(o.get("genres"));
        if movies {
            genres.retain(|g| self.movie_genres.contains(&g.to_lowercase()));
        }
        let mut max_rating = self.rating(o.get("max_rating"), name);
        let min_rating = self.rating(o.get("min_rating"), name);
        // a kids channel never gets anything above PG, whatever the model asked for
        if self.class == "kids"
            && max_rating
                .as_deref()
                .map(|r| rating_level(Some(r)))
                .unwrap_or(9)
                > PG
        {
            max_rating = Some("PG".into());
            self.notes
                .push(format!("pool '{name}' limited to PG for a kids channel"));
        }
        let p = Pool {
            kinds,
            exclude_kinds: ex_kinds,
            shows: self.known_titles(str_list(o.get("shows")), &format!("pool '{name}'")),
            exclude_shows: str_list(o.get("exclude_shows")),
            genres,
            exclude_genres: str_list(o.get("exclude_genres")),
            max_rating,
            min_rating,
            min_episodes: o
                .get("min_episodes")
                .and_then(|x| x.as_u64())
                .map(|x| x as usize),
            movies,
            min_minutes: o
                .get("min_minutes")
                .and_then(|x| x.as_f64())
                .map(|x| x.clamp(20.0, 300.0)),
            max_minutes: o
                .get("max_minutes")
                .and_then(|x| x.as_f64())
                .map(|x| x.clamp(40.0, 300.0)),
            prefer: self.known_titles(str_list(o.get("prefer")), &format!("pool '{name}'")),
            prefer_boost: o
                .get("prefer_boost")
                .and_then(|x| x.as_f64())
                .map(|x| x.clamp(1.0, 10.0)),
        };
        let asked_shows = o
            .get("shows")
            .is_some_and(|x| x.as_array().is_some_and(|a| !a.is_empty()));
        if asked_shows && p.shows.is_empty() && p.kinds.is_empty() {
            // every named show was unknown: the pool would otherwise match everything
            self.notes.push(format!(
                "dropped pool '{name}': none of its shows are in the library"
            ));
            return None;
        }
        Some(p)
    }

    fn slots(&mut self, key: &str, v: &Value, pools: &BTreeMap<String, Pool>) -> Vec<Slot> {
        let mut out: Vec<Slot> = vec![];
        let Some(a) = v.as_array() else { return out };
        for raw in a {
            let Some(at) = raw.get("at").and_then(|x| x.as_str()).and_then(norm_hm) else {
                self.notes
                    .push(format!("dropped a {key} slot with an invalid time"));
                continue;
            };
            if out.iter().any(|s| s.at == at) {
                self.notes
                    .push(format!("dropped a duplicate {key} slot at {at}"));
                continue;
            }
            let names: Vec<String> = match raw.get("pool") {
                Some(Value::String(s)) => vec![clean_name(s)],
                Some(Value::Array(l)) => l
                    .iter()
                    .filter_map(|x| x.as_str().map(clean_name))
                    .collect(),
                _ => vec![],
            };
            let kept: Vec<String> = names
                .iter()
                .filter(|n| pools.contains_key(*n) || n.starts_with("show:"))
                .cloned()
                .collect();
            if kept.len() != names.len() {
                self.notes
                    .push(format!("{key} {at}: dropped unknown or empty pools"));
            }
            let pool = match kept.len() {
                0 => None,
                1 => Some(PoolRef::One(kept[0].clone())),
                _ => Some(PoolRef::Many(kept)),
            };
            let marathon = raw
                .get("marathon")
                .and_then(|x| x.as_bool())
                .unwrap_or(false);
            let (lo, hi) = match raw.get("block") {
                Some(Value::Number(n)) => (n.as_i64().unwrap_or(1), n.as_i64().unwrap_or(1)),
                Some(Value::Array(b)) if !b.is_empty() => (
                    b[0].as_i64().unwrap_or(1),
                    b.get(1)
                        .and_then(|x| x.as_i64())
                        .unwrap_or_else(|| b[0].as_i64().unwrap_or(1)),
                ),
                _ => (1, 2),
            };
            let cap = if marathon { 6 } else { 4 };
            let lo = lo.clamp(1, cap);
            let hi = hi.clamp(lo, cap);
            let order = raw
                .get("order")
                .and_then(|x| x.as_str())
                .filter(|o| *o == "random" || *o == "ordered")
                .map(str::to_owned);
            out.push(Slot {
                at,
                pool,
                block: Some(Block::Range(vec![lo, hi])),
                strip: raw.get("strip").and_then(|x| x.as_bool()).unwrap_or(false),
                tentpole: raw
                    .get("tentpole")
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false),
                marathon,
                order,
            });
        }
        let ds = self.settings.day_start.clone();
        out.sort_by_key(|s| day_pos(&s.at, &ds));
        out
    }

    /// Cover the whole broadcast day: start at 05:00 and leave no gap over six hours.
    fn fill_gaps(&mut self, key: &str, slots: &mut Vec<Slot>, fallback: &PoolRef) {
        let ds = self.settings.day_start.clone();
        if slots.is_empty() {
            return;
        }
        if slots[0].at != ds {
            let mut first = slots.last().cloned().unwrap_or_default();
            first.at = ds.clone();
            first.strip = false;
            first.tentpole = false;
            first.marathon = false;
            self.notes.push(format!(
                "{key}: added a {ds} slot so the day starts on time"
            ));
            slots.insert(0, first);
        }
        let mut i = 0;
        while i < slots.len() {
            let here = day_pos(&slots[i].at, &ds);
            let next = if i + 1 < slots.len() {
                day_pos(&slots[i + 1].at, &ds)
            } else {
                1440
            };
            if next - here > 360 {
                let mid = here + 180;
                let t = parse_hm(&ds)
                    .map(|d| {
                        (d + chrono::Duration::minutes(mid))
                            .format("%H:%M")
                            .to_string()
                    })
                    .unwrap_or_default();
                let pool = slots[i].pool.clone().or_else(|| Some(fallback.clone()));
                slots.insert(
                    i + 1,
                    Slot {
                        at: t.clone(),
                        pool,
                        block: Some(Block::Range(vec![1, 2])),
                        ..Default::default()
                    },
                );
                self.notes
                    .push(format!("{key}: filled a long gap with a slot at {t}"));
            }
            i += 1;
        }
    }
}

fn spec_of(t: &Template, class: &str) -> ChannelSpec {
    ChannelSpec {
        id: 0,
        number: 0,
        name: "draft".into(),
        kind: if t.show.is_some() {
            "single-show".into()
        } else {
            "ai".into()
        },
        classification: class.to_owned(),
        template: t.clone(),
        enabled: true,
        config: json!({}),
        allow_friend_servers: false,
    }
}

/// Validate and repair a model-made template. Returns the template and what was changed; an
/// error means nothing usable is left (no slots, or the library has nothing for the channel).
pub fn repair_template(
    raw: &Value,
    cat: &Catalog,
    settings: &Settings,
    class: &str,
) -> Result<(Template, Vec<String>), String> {
    let mut r = Repair::new(cat, settings, class);
    let obj = raw.get("template").unwrap_or(raw);
    let mut t = Template {
        style: Some(class.to_owned()),
        ..Default::default()
    };
    // pools (unknown names are kept only if they resolve to something)
    let mut pools: BTreeMap<String, Pool> = BTreeMap::new();
    if let Some(p) = obj.get("pools").and_then(|p| p.as_object()) {
        for (k, v) in p {
            let name = clean_name(k);
            if name.is_empty() {
                continue;
            }
            match r.pool(&name, v) {
                Some(pool) => {
                    pools.insert(name, pool);
                }
                None => r.notes.push(format!("dropped malformed pool '{k}'")),
            }
        }
    }
    t.pools = pools;
    // drop pools that match nothing in the library
    let probe = Planner::new(cat, settings.clone());
    let mut probe = probe;
    let names: Vec<String> = t.pools.keys().cloned().collect();
    for n in names {
        let spec = spec_of(&t, class);
        let empty = probe
            .pool_items(&spec, &PoolRef::One(n.clone()))
            .map(|v| v.is_empty())
            .unwrap_or(true);
        if empty {
            t.pools.remove(&n);
            r.notes.push(format!(
                "dropped pool '{n}': nothing in the library matches"
            ));
        }
        probe = Planner::new(cat, settings.clone());
    }
    // single show
    if let Some(titles) = obj.get("show") {
        let list = r.known_titles(str_list(Some(titles)), "show");
        if !list.is_empty() {
            t.show = Some(if list.len() == 1 {
                PoolRef::One(list[0].clone())
            } else {
                PoolRef::Many(list)
            });
        }
    }
    // fallback
    let fb = obj.get("fallback").and_then(|f| match f {
        Value::String(s) => Some(vec![clean_name(s)]),
        Value::Array(a) => Some(
            a.iter()
                .filter_map(|x| x.as_str().map(clean_name))
                .collect(),
        ),
        _ => None,
    });
    let mut fallback = fb
        .map(|v| {
            v.into_iter()
                .filter(|n| t.pools.contains_key(n))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if t.show.is_none() {
        if t.pools.is_empty() {
            // nothing the model asked for exists in this library: do not invent a different channel
            return Err("the library has nothing that fits this channel".into());
        }
        if fallback.is_empty() {
            // a broad pool made of every kind the channel's own pools use
            let kinds: BTreeSet<String> = t
                .pools
                .values()
                .filter(|p| !p.movies)
                .flat_map(|p| p.kinds.iter().cloned())
                .collect();
            let movie_only = kinds.is_empty();
            let max = if class == "kids" {
                Some("PG".to_owned())
            } else {
                None
            };
            let pool = if movie_only {
                t.pools
                    .values()
                    .find(|p| p.movies)
                    .cloned()
                    .unwrap_or_default()
            } else {
                Pool {
                    kinds: kinds.into_iter().collect(),
                    max_rating: max,
                    ..Default::default()
                }
            };
            t.pools.insert("fallback".into(), pool);
            fallback = vec!["fallback".into()];
            r.notes.push("added a fallback pool".into());
        }
    }
    let fb_ref = if fallback.is_empty() {
        None
    } else if fallback.len() == 1 {
        Some(PoolRef::One(fallback[0].clone()))
    } else {
        Some(PoolRef::Many(fallback))
    };
    t.fallback = fb_ref.clone();
    let fb_ref = fb_ref.unwrap_or_else(|| PoolRef::One(String::new()));

    // slots
    let mut any = false;
    for key in DAY_KEYS {
        if let Some(v) = obj.get(key) {
            let mut slots = r.slots(key, v, &t.pools);
            if slots.is_empty() {
                continue;
            }
            r.fill_gaps(key, &mut slots, &fb_ref);
            if let Some(dst) = t.slots_for_key_mut(key) {
                *dst = Some(slots);
                any = true;
            }
        }
    }
    if t.show.is_some() && !any {
        t.normalize(&settings.day_start);
        any = true;
    }
    if !any {
        // nothing usable from the model: one slot on the fallback so the channel still runs
        t.daily = Some(vec![Slot {
            at: settings.day_start.clone(),
            pool: Some(fb_ref.clone()),
            block: Some(Block::Range(vec![2, 3])),
            ..Default::default()
        }]);
        r.notes
            .push("no usable slots: scheduled the fallback pool all day".into());
    }
    t.min_shows = obj
        .get("min_shows")
        .and_then(|x| x.as_u64())
        .map(|x| (x as usize).min(4));
    let mut probe = Planner::new(cat, settings.clone());
    if !probe.channel_ok(&spec_of(&t, class)) {
        return Err("the library has nothing that fits this channel".into());
    }
    Ok((t, r.notes))
}

fn class_of(raw: &Value, forced: Option<&str>) -> String {
    let c = forced
        .map(str::to_owned)
        .or_else(|| {
            raw.get("classification")
                .and_then(|v| v.as_str())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "subscription".into());
    if ["fta", "subscription", "kids", "none"].contains(&c.as_str()) {
        c
    } else {
        "subscription".into()
    }
}

/// Draft one channel from a brief. Retries once, telling the model what was wrong.
pub async fn generate_channel(
    llm: &dyn Llm,
    cat: &Catalog,
    settings: &Settings,
    brief: &str,
    classification: Option<&str>,
) -> Result<Draft, AiFailure> {
    let summary = catalog_summary(cat, 120);
    let (system, user) = channel_prompt(brief, classification, &summary);
    let mut exchanges = vec![];
    let mut complaint: Option<String> = None;
    for _ in 0..2 {
        let prompt = match &complaint {
            Some(c) => format!("{user}\n\nYour previous answer was rejected: {c}. Answer again with only the corrected JSON."),
            None => user.clone(),
        };
        match llm.complete(&system, &prompt, 3000).await {
            Err(e) => {
                exchanges.push(Exchange {
                    prompt,
                    response: None,
                    error: Some(e.clone()),
                });
                return Err(AiFailure {
                    message: e,
                    exchanges,
                });
            }
            Ok(text) => {
                exchanges.push(Exchange {
                    prompt,
                    response: Some(text.clone()),
                    error: None,
                });
                let Some(v) = extract_json(&text) else {
                    complaint = Some("the answer is not JSON".into());
                    continue;
                };
                let class = class_of(&v, classification);
                match repair_template(&v, cat, settings, &class) {
                    Ok((template, notes)) => {
                        let name = v
                            .get("name")
                            .and_then(|n| n.as_str())
                            .filter(|n| !n.trim().is_empty())
                            .map(|n| n.trim().to_owned())
                            .unwrap_or_else(|| brief.chars().take(40).collect());
                        return Ok(Draft {
                            name,
                            classification: class,
                            template,
                            notes,
                            exchanges,
                        });
                    }
                    Err(e) => complaint = Some(e),
                }
            }
        }
    }
    Err(AiFailure {
        message: complaint.unwrap_or_else(|| "no usable answer".into()),
        exchanges,
    })
}

/// Propose `n` channels for the library. Channels the repair step cannot make work are left out.
pub async fn suggest_lineup(
    llm: &dyn Llm,
    cat: &Catalog,
    settings: &Settings,
    n: usize,
    taken: &HashSet<i32>,
    first_number: i32,
    existing_names: &[String],
) -> Result<(Vec<Suggestion>, Vec<Exchange>), AiFailure> {
    let n = n.clamp(1, 20);
    let summary = catalog_summary(cat, 120);
    let (system, user) = lineup_prompt(n, &summary, existing_names);
    let text = match llm.complete(&system, &user, 6000).await {
        Ok(t) => t,
        Err(e) => {
            return Err(AiFailure {
                message: e.clone(),
                exchanges: vec![Exchange {
                    prompt: user,
                    response: None,
                    error: Some(e),
                }],
            })
        }
    };
    let ex = vec![Exchange {
        prompt: user,
        response: Some(text.clone()),
        error: None,
    }];
    let Some(v) = extract_json(&text) else {
        return Err(AiFailure {
            message: "the answer is not JSON".into(),
            exchanges: ex,
        });
    };
    let list = v
        .get("channels")
        .and_then(|c| c.as_array())
        .cloned()
        .or_else(|| v.as_array().cloned())
        .unwrap_or_default();
    let mut out = vec![];
    let mut number = first_number.max(1);
    let mut used_names: HashSet<String> = existing_names.iter().map(|n| n.to_lowercase()).collect();
    for raw in list {
        if out.len() >= n {
            break;
        }
        let name = raw
            .get("name")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_owned();
        if name.is_empty() || !used_names.insert(name.to_lowercase()) {
            continue;
        }
        let class = class_of(&raw, None);
        let Ok((template, notes)) = repair_template(&raw, cat, settings, &class) else {
            continue;
        };
        while taken.contains(&number) || out.iter().any(|s: &Suggestion| s.number == number) {
            number += 1;
        }
        out.push(Suggestion {
            number,
            name,
            brief: raw
                .get("brief")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_owned(),
            classification: class,
            template,
            notes,
        });
    }
    if out.is_empty() {
        return Err(AiFailure {
            message: "no usable channels in the answer".into(),
            exchanges: ex,
        });
    }
    Ok((out, ex))
}

/// Plan one day of a draft without saving anything (the preview next to a draft).
pub fn preview_template(
    cat: &Catalog,
    settings: &Settings,
    template: &Template,
    class: &str,
    date: NaiveDate,
) -> Result<DayPlan, String> {
    let spec = spec_of(template, class);
    let mut st = State::default();
    Planner::new(cat, settings.clone())
        .plan_day(&spec, &mut st, date, None)
        .map_err(|e| e.to_string())
}
