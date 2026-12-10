//! The deterministic day planner: a port of Syndicate's `planner.py`.
//!
//! A channel template (slots, pools, blocks, strips, tentpoles, marathons) plus a classified
//! catalog snapshot plus rotation state become one broadcast day, back to back with no dead
//! air. The broadcast day starts at `day_start` (05:00). The same inputs always give the same
//! day: randomness is seeded from channel number, date and the configured seed.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Datelike, Duration, NaiveDate, Timelike};
use rand::rngs::StdRng;
use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use sha2::{Digest, Sha256};

use crate::classify::{allowed_level, norm_title, rating_level, G, R};
use crate::model::*;

#[derive(Debug, Clone, PartialEq)]
pub enum PlanError {
    UnknownPool(String),
    NoTemplate(String),
    BadTime(String),
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanError::UnknownPool(p) => write!(f, "unknown pool '{p}'"),
            PlanError::NoTemplate(c) => write!(f, "channel {c} has no template for that day"),
            PlanError::BadTime(t) => write!(f, "bad slot time '{t}'"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cand {
    Show(usize),
    Movie(usize),
}

fn rng_for(seed: &str) -> StdRng {
    let h = Sha256::digest(seed.as_bytes());
    let mut b = [0u8; 8];
    b.copy_from_slice(&h[..8]);
    StdRng::seed_from_u64(u64::from_le_bytes(b))
}

fn weighted<'a, T>(rng: &mut StdRng, opts: &'a [T], weights: &[f64]) -> Option<&'a T> {
    let total: f64 = weights.iter().sum();
    if opts.is_empty() {
        return None;
    }
    if total <= 0.0 {
        return opts.first();
    }
    let mut r = rng.gen::<f64>() * total;
    for (o, w) in opts.iter().zip(weights) {
        if r < *w {
            return Some(o);
        }
        r -= w;
    }
    opts.last()
}

#[derive(Clone)]
pub struct Planner<'a> {
    pub cat: &'a Catalog,
    pub s: Settings,
    zone: Zone,
    day_start: chrono::NaiveTime,
    pool_cache: HashMap<(i32, String), Vec<Cand>>,
    ch_shows: HashMap<i32, Vec<usize>>,
    /// What every (non single-show) channel is airing, so channels don't all run one show at once.
    airing: BTreeMap<NaiveDate, Vec<(i64, i64, String, i32)>>,
    day_use: HashMap<(Option<NaiveDate>, String), u32>,
    aired: HashSet<i64>,
}

/// Mutable bookkeeping for the day being built.
struct Day {
    items: Vec<Item>,
    t: i64,
    day_s: i64,
    day_e: i64,
    align: i64,
    max_pad: i64,
    slot: String,
}

impl Day {
    fn add_flex(&mut self, ms: i64, why: &str) {
        if ms <= 0 {
            return;
        }
        match self.items.last_mut() {
            Some(l) if l.kind == ItemKind::Gap => l.duration_ms += ms,
            _ => self.items.push(Item {
                kind: ItemKind::Gap,
                title_id: 0,
                start_ms: self.t,
                duration_ms: ms,
                title: String::new(),
                label: String::new(),
                level: G,
                episode: false,
                why: why.to_owned(),
                slot: self.slot.clone(),
                remote: None,
            }),
        }
        self.t += ms;
    }

    fn align_after(&mut self, dur_ms: i64) {
        if self.align == 0 {
            return;
        }
        let step = (if dur_ms < 16 * MIN && self.align > 15 {
            15
        } else {
            self.align
        }) * MIN;
        let rel = (self.t - self.day_s).rem_euclid(step);
        if rel != 0 {
            let gap = step - rel;
            if gap <= self.max_pad && self.t + gap <= self.day_e {
                self.add_flex(gap, "break");
            }
        }
    }
}

impl<'a> Planner<'a> {
    pub fn new(cat: &'a Catalog, s: Settings) -> Self {
        let zone = s.zone();
        let day_start = s.day_start_time();
        Self {
            cat,
            s,
            zone,
            day_start,
            pool_cache: HashMap::new(),
            ch_shows: HashMap::new(),
            airing: BTreeMap::new(),
            day_use: HashMap::new(),
            aired: HashSet::new(),
        }
    }

    pub fn zone(&self) -> Zone {
        self.zone
    }

    /// Record a day's plan (new, or loaded from storage) for the cross-channel rules.
    pub fn register(&mut self, ch: &ChannelSpec, plan: &DayPlan) {
        if ch.kind == "single-show" || ch.kind == "manual" || ch.template.show.is_some() {
            return;
        }
        for it in &plan.items {
            if it.kind == ItemKind::Content && it.episode {
                self.airing.entry(plan.date).or_default().push((
                    it.start_ms,
                    it.end_ms(),
                    it.title.clone(),
                    ch.number,
                ));
                *self
                    .day_use
                    .entry((Some(plan.date), it.title.clone()))
                    .or_default() += 1;
            }
        }
    }

    fn busy_titles(&self, date: NaiveDate, start: i64, end: i64, num: i32) -> HashSet<String> {
        let mut out = HashSet::new();
        for d in [date - Duration::days(1), date, date + Duration::days(1)] {
            for (s, e, title, n) in self.airing.get(&d).into_iter().flatten() {
                if *n != num && *s < end && *e > start {
                    out.insert(title.clone());
                }
            }
        }
        out
    }

    // ---------------------------------------------------------------- pools

    fn live_shows(&self) -> impl Iterator<Item = (usize, &Show)> {
        self.cat
            .shows
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.c.disabled)
    }

    pub fn pool_items(&mut self, ch: &ChannelSpec, r: &PoolRef) -> Result<Vec<Cand>, PlanError> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for n in r.names() {
            for c in self.pool_named(ch, n)? {
                if seen.insert(c) {
                    out.push(c);
                }
            }
        }
        Ok(out)
    }

    fn pool_named(&mut self, ch: &ChannelSpec, name: &str) -> Result<Vec<Cand>, PlanError> {
        let ck = (ch.number, name.to_owned());
        if let Some(v) = self.pool_cache.get(&ck) {
            return Ok(v.clone());
        }
        let res: Vec<Cand> = if let Some(rest) = name.strip_prefix("show:") {
            let wanted: HashSet<String> = rest.split('|').map(norm_title).collect();
            self.live_shows()
                .filter(|(_, s)| wanted.contains(&norm_title(&s.title)))
                .map(|(i, _)| Cand::Show(i))
                .collect()
        } else {
            let p = ch
                .template
                .pools
                .get(name)
                .ok_or_else(|| PlanError::UnknownPool(name.to_owned()))?;
            let max_lvl = p
                .max_rating
                .as_deref()
                .map(|r| rating_level(Some(r)))
                .unwrap_or(R);
            let min_lvl = p
                .min_rating
                .as_deref()
                .map(|r| rating_level(Some(r)))
                .unwrap_or(G);
            let genres: HashSet<String> = p.genres.iter().map(|g| g.to_lowercase()).collect();
            let ex_genres: HashSet<String> =
                p.exclude_genres.iter().map(|g| g.to_lowercase()).collect();
            if p.movies {
                let mut v = Vec::new();
                for (i, mv) in self.cat.movies.iter().enumerate() {
                    let g: HashSet<String> = mv.genres.iter().map(|x| x.to_lowercase()).collect();
                    if !genres.is_empty() && g.is_disjoint(&genres) {
                        continue;
                    }
                    if !g.is_disjoint(&ex_genres) || !(min_lvl <= mv.level && mv.level <= max_lvl) {
                        continue;
                    }
                    let mins = mv.duration_ms as f64 / MIN as f64;
                    if mins < p.min_minutes.unwrap_or(70.0) || mins > p.max_minutes.unwrap_or(200.0)
                    {
                        continue;
                    }
                    v.push(Cand::Movie(i));
                }
                v
            } else {
                let only: HashSet<String> = p.shows.iter().map(|t| norm_title(t)).collect();
                let kinds: HashSet<&String> = p.kinds.iter().collect();
                let ex_kinds: HashSet<&String> = p.exclude_kinds.iter().collect();
                let ex_shows: HashSet<String> =
                    p.exclude_shows.iter().map(|t| norm_title(t)).collect();
                let mut v = Vec::new();
                for (i, s) in self.live_shows() {
                    let nt = norm_title(&s.title);
                    if ex_shows.contains(&nt) {
                        continue;
                    }
                    if !only.is_empty() {
                        if !only.contains(&nt) {
                            continue;
                        }
                    } else {
                        let sk: HashSet<&String> = s.c.kinds.iter().collect();
                        if !kinds.is_empty() && sk.is_disjoint(&kinds) {
                            continue;
                        }
                        if !sk.is_disjoint(&ex_kinds) {
                            continue;
                        }
                        let g: HashSet<String> =
                            s.genres.iter().map(|x| x.to_lowercase()).collect();
                        if !genres.is_empty() && g.is_disjoint(&genres) {
                            continue;
                        }
                        if !g.is_disjoint(&ex_genres) {
                            continue;
                        }
                    }
                    if !(min_lvl <= s.level() && s.level() <= max_lvl) {
                        continue;
                    }
                    if s.episodes.len() < p.min_episodes.unwrap_or(1) {
                        continue;
                    }
                    v.push(Cand::Show(i));
                }
                v
            }
        };
        self.pool_cache.insert(ck, res.clone());
        Ok(res)
    }

    fn prefer_boost(&self, ch: &ChannelSpec, names: &PoolRef, show: &Show) -> f64 {
        let nt = norm_title(&show.title);
        for n in names.names() {
            if let Some(p) = ch.template.pools.get(n) {
                let prefs: Vec<String> = p.prefer.iter().map(|t| norm_title(t)).collect();
                if let Some(pos) = prefs.iter().position(|x| *x == nt) {
                    return p.prefer_boost.unwrap_or(4.0)
                        * (1.0 - 0.5 * pos as f64 / prefs.len().max(1) as f64);
                }
            }
        }
        1.0
    }

    /// Every show any of the channel's slots can draw from (used to find something that fits a gap).
    fn channel_shows(&mut self, ch: &ChannelSpec) -> Vec<usize> {
        if let Some(v) = self.ch_shows.get(&ch.number) {
            return v.clone();
        }
        let mut specs: Vec<PoolRef> = ch
            .template
            .all_slots()
            .filter_map(|s| s.pool.clone())
            .collect();
        if let Some(f) = &ch.template.fallback {
            specs.push(f.clone());
        }
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for spec in specs {
            for c in self.pool_items(ch, &spec).unwrap_or_default() {
                if let Cand::Show(i) = c {
                    if seen.insert(i) {
                        out.push(i);
                    }
                }
            }
        }
        self.ch_shows.insert(ch.number, out.clone());
        out
    }

    /// Does the channel have anything to air (Syndicate's `channel_ok`)?
    pub fn channel_ok(&mut self, ch: &ChannelSpec) -> bool {
        if !ch.enabled {
            return false;
        }
        let names = ch.template.pool_names();
        let mut filled = 0;
        let mut shows: HashSet<String> = HashSet::new();
        for n in &names {
            let items = self.pool_named(ch, n).unwrap_or_default();
            if !items.is_empty() {
                filled += 1;
            }
            for c in items {
                if let Cand::Show(i) = c {
                    shows.insert(self.cat.shows[i].title.clone());
                }
            }
        }
        let need = ch.template.require_all_pools;
        let all_filled = filled == names.len();
        if ch.kind == "single-show" || ch.template.show.is_some() {
            return if need { all_filled } else { filled > 0 };
        }
        // a movies-only channel needs no variety of shows; a network needs some, or it loops one show all day
        let movie_only = !names.is_empty()
            && names
                .iter()
                .all(|n| ch.template.pools.get(n).is_some_and(|p| p.movies));
        let floor = if movie_only {
            0
        } else {
            ch.template.min_shows.unwrap_or(self.s.min_shows)
        };
        shows.len() >= floor && (if need { all_filled } else { filled > 0 })
    }

    // ---------------------------------------------------------------- episodes

    fn next_episodes(
        &self,
        state: &mut State,
        ch_num: i32,
        si: usize,
        rng: &mut StdRng,
        mode: Option<&str>,
    ) -> Vec<Episode> {
        let show = &self.cat.shows[si];
        let eps = &show.episodes;
        if eps.is_empty() {
            return vec![];
        }
        if mode.unwrap_or(&show.c.mode) == "ordered" {
            let ck = format!("{ch_num}|{}", show.key);
            let mut i = state.cursors.get(&ck).copied().unwrap_or(0) % eps.len();
            let mut out = vec![eps[i].clone()];
            i += 1;
            while eps[i - 1].part && i < eps.len() && eps[i].part && out.len() < 3 {
                out.push(eps[i].clone());
                i += 1;
            }
            state.cursors.insert(ck, i % eps.len());
            return out;
        }
        let valid: HashSet<i64> = eps.iter().map(|e| e.id).collect();
        let mut q: Vec<i64> = state
            .queues
            .get(&show.key)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|x| valid.contains(x))
            .collect();
        if q.is_empty() {
            q = eps.iter().map(|e| e.id).collect();
            q.shuffle(rng);
            // a fresh deck deals today's already-aired episodes last
            let (fresh, seen): (Vec<i64>, Vec<i64>) =
                q.into_iter().partition(|x| !self.aired.contains(x));
            q = fresh;
            q.extend(seen);
        }
        let first = q.remove(0);
        let mut idx = eps.iter().position(|e| e.id == first).unwrap_or(0);
        let mut out = vec![eps[idx].clone()];
        if eps[idx].part {
            while idx > 0 && eps[idx - 1].part && eps[idx - 1].s == eps[idx].s && out.len() < 3 {
                idx -= 1;
                out.insert(0, eps[idx].clone());
            }
            let mut j = idx + out.len();
            while j < eps.len() && eps[j].part && eps[j].s == eps[idx].s && out.len() < 3 {
                out.push(eps[j].clone());
                j += 1;
            }
            let ids: HashSet<i64> = out.iter().map(|e| e.id).collect();
            q.retain(|x| !ids.contains(x));
        }
        state.queues.insert(show.key.clone(), q);
        out
    }

    /// Put episodes back that were drawn but didn't fit, so they air next time.
    fn unread(
        &self,
        state: &mut State,
        ch_num: i32,
        si: usize,
        eps: &[Episode],
        mode: Option<&str>,
    ) {
        let show = &self.cat.shows[si];
        if mode.unwrap_or(&show.c.mode) == "ordered" {
            let ck = format!("{ch_num}|{}", show.key);
            let cur = state.cursors.get(&ck).copied().unwrap_or(0) as i64;
            let n = show.episodes.len().max(1) as i64;
            state
                .cursors
                .insert(ck, (cur - eps.len() as i64).rem_euclid(n) as usize);
        } else {
            let q = state.queues.entry(show.key.clone()).or_default();
            let add: Vec<i64> = eps
                .iter()
                .map(|e| e.id)
                .filter(|id| !q.contains(id))
                .collect();
            q.splice(0..0, add);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn pick_show(
        &self,
        ch: &ChannelSpec,
        cands: &[usize],
        pool: &PoolRef,
        used: &HashMap<String, u32>,
        rng: &mut StdRng,
        exclude: Option<usize>,
        avoid: &HashSet<String>,
        date: Option<NaiveDate>,
    ) -> Option<usize> {
        let mut opts: Vec<usize> = cands
            .iter()
            .copied()
            .filter(|s| Some(*s) != exclude)
            .collect();
        if opts.is_empty() {
            opts = cands.to_vec();
        }
        let free: Vec<usize> = opts
            .iter()
            .copied()
            .filter(|s| !avoid.contains(&self.cat.shows[*s].title))
            .collect();
        if !free.is_empty() {
            opts = free;
        }
        if opts.is_empty() {
            return None;
        }
        let weights: Vec<f64> = opts
            .iter()
            .map(|&i| {
                let s = &self.cat.shows[i];
                let u = *used.get(&s.key).unwrap_or(&0) as f64;
                let du = *self.day_use.get(&(date, s.title.clone())).unwrap_or(&0) as f64;
                s.c.weight * self.prefer_boost(ch, pool, s) / (1.0 + 1.5 * u) / (1.0 + 0.15 * du)
            })
            .collect();
        weighted(rng, &opts, &weights).copied()
    }

    fn template_for<'t>(
        &self,
        ch: &'t ChannelSpec,
        date: NaiveDate,
    ) -> Result<&'t Vec<Slot>, PlanError> {
        let name = [
            "monday",
            "tuesday",
            "wednesday",
            "thursday",
            "friday",
            "saturday",
            "sunday",
        ][date.weekday().num_days_from_monday() as usize];
        let kind = if date.weekday().num_days_from_monday() >= 5 {
            "weekend"
        } else {
            "weekday"
        };
        for k in [name, kind, "daily"] {
            if let Some(s) = ch.template.slots_for_key(k) {
                if !s.is_empty() {
                    return Ok(s);
                }
            }
        }
        Err(PlanError::NoTemplate(ch.name.clone()))
    }

    fn level_at(&self, style: &str, ms: i64) -> u8 {
        let l = self.zone.from_ms(ms);
        allowed_level(
            style,
            l.time().hour() * 60 + l.time().minute(),
            l.date().weekday().num_days_from_monday(),
        )
    }

    fn movie_recent(&self, state: &State, id: i64, date: NaiveDate, days: i64) -> bool {
        match state
            .movie_last
            .get(&id)
            .and_then(|d| d.parse::<NaiveDate>().ok())
        {
            Some(last) => (date - last).num_days() < days,
            None => false,
        }
    }

    // ---------------------------------------------------------------- the day

    /// Plan one broadcast day. `start` is where the previous day actually finished: days run
    /// back to back with no dead air, so a day may begin (and end) a few minutes off 05:00.
    pub fn plan_day(
        &mut self,
        ch: &ChannelSpec,
        state: &mut State,
        date: NaiveDate,
        start: Option<i64>,
    ) -> Result<DayPlan, PlanError> {
        let mut rng = rng_for(&format!("{}|{}|{}", ch.number, date, self.s.seed));
        let style = ch.classification.clone();
        let (mut day_s, day_e) = self.zone.day_bounds(date, self.day_start);
        let nominal_s = day_s;
        if let Some(st) = start {
            if (st - day_s).abs() < 3 * 3600 * 1000 {
                day_s = st;
            }
        }
        let align = ch.template.align_minutes.unwrap_or(self.s.align_minutes);
        let max_pad = self.s.max_pad_minutes * MIN;

        let mut slots: Vec<(i64, Slot)> = Vec::new();
        for sl in self.template_for(ch, date)? {
            let at = parse_hm(&sl.at).ok_or_else(|| PlanError::BadTime(sl.at.clone()))?;
            let d = if at >= self.day_start {
                date
            } else {
                date + Duration::days(1)
            };
            slots.push((self.zone.to_ms(d.and_time(at)), sl.clone()));
        }
        slots.sort_by_key(|x| x.0);
        if slots.is_empty() || slots[0].0 != nominal_s {
            // wrap the last slot of the template round to the start of the day
            let first = slots.last().map(|x| x.1.clone()).unwrap_or(Slot {
                at: self.s.day_start.clone(),
                pool: ch.template.fallback.clone(),
                ..Default::default()
            });
            slots.insert(0, (nominal_s, first));
        }

        let mut day = Day {
            items: vec![],
            t: day_s,
            day_s,
            day_e,
            align,
            max_pad,
            slot: String::new(),
        };
        let mut aired_ids: HashSet<i64> = HashSet::new();
        self.aired = HashSet::new();
        let mut spent: HashSet<String> = HashSet::new();
        let mut used: HashMap<String, u32> = HashMap::new();
        let mut last_show: Option<usize> = None;
        let n_slots = slots.len();

        for i in 0..n_slots {
            let (s_ms, sl) = slots[i].clone();
            let e_ms = if i + 1 < n_slots {
                slots[i + 1].0
            } else {
                day_e
            };
            if day.t >= e_ms {
                continue;
            }
            day.slot = sl.at.clone();
            let last_slot = i + 1 == n_slots;
            if day.t < s_ms && align > 0 {
                day.add_flex(s_ms - day.t, "break");
            }
            let mut pool_names = sl.pool.clone().or_else(|| ch.template.fallback.clone());
            let mut cands = match &pool_names {
                Some(p) => self.pool_items(ch, p)?,
                None => vec![],
            };
            if cands.is_empty() {
                if let Some(f) = &ch.template.fallback {
                    pool_names = Some(f.clone());
                    cands = self.pool_items(ch, f)?;
                }
            }
            let Some(pool_names) = pool_names.filter(|_| !cands.is_empty()) else {
                day.add_flex(e_ms - day.t, "empty");
                continue;
            };
            let (bmin, bmax) = sl
                .block
                .clone()
                .unwrap_or(Block::Range(vec![1, 2]))
                .bounds();

            // ---- movies
            if matches!(cands[0], Cand::Movie(_)) {
                let movies: Vec<usize> = cands
                    .iter()
                    .filter_map(|c| {
                        if let Cand::Movie(i) = c {
                            Some(*i)
                        } else {
                            None
                        }
                    })
                    .collect();
                let mut guard = 0;
                while day.t < e_ms - 20 * MIN && guard < 20 {
                    guard += 1;
                    let lvl = self.level_at(&style, day.t);
                    let room = e_ms - day.t + 30 * MIN;
                    let ok: Vec<usize> = movies
                        .iter()
                        .copied()
                        .filter(|&m| {
                            let mv = &self.cat.movies[m];
                            mv.level <= lvl
                                && mv.duration_ms <= room
                                && !self.movie_recent(state, mv.id, date, self.s.movie_repeat_days)
                        })
                        .collect();
                    if ok.is_empty() {
                        break;
                    }
                    let mv = &self.cat.movies[ok[rng.gen_range(0..ok.len())]];
                    state.movie_last.insert(mv.id, date.to_string());
                    day.items.push(Item {
                        kind: ItemKind::Content,
                        title_id: mv.id,
                        start_ms: day.t,
                        duration_ms: mv.duration_ms,
                        title: mv.title.clone(),
                        label: mv.year.map(|y| y.to_string()).unwrap_or_default(),
                        level: mv.level,
                        episode: false,
                        why: String::new(),
                        slot: sl.at.clone(),
                        remote: None,
                    });
                    day.t += mv.duration_ms;
                    if align > 0 {
                        let rel = (day.t - day.day_s).rem_euclid(30 * MIN);
                        if rel != 0 && day.t + (30 * MIN - rel) <= day.day_e {
                            day.add_flex(30 * MIN - rel, "break");
                        }
                    }
                }
                continue;
            }

            // ---- shows
            let cand_shows: Vec<usize> = cands
                .iter()
                .filter_map(|c| {
                    if let Cand::Show(i) = c {
                        Some(*i)
                    } else {
                        None
                    }
                })
                .collect();
            let mut fixed: Option<usize> = None;
            if sl.marathon {
                let mut r = rng_for(&format!("{}|{}|{}|m", ch.number, date, sl.at));
                fixed = self.pick_show(
                    ch,
                    &cand_shows,
                    &pool_names,
                    &HashMap::new(),
                    &mut r,
                    None,
                    &HashSet::new(),
                    None,
                );
            } else if sl.strip && date.weekday().num_days_from_monday() < 5 {
                let w = date.iso_week();
                let mut r = rng_for(&format!(
                    "{}|{}-{}|{}|s",
                    ch.number,
                    w.year(),
                    w.week(),
                    sl.at
                ));
                fixed = self.pick_show(
                    ch,
                    &cand_shows,
                    &pool_names,
                    &HashMap::new(),
                    &mut r,
                    None,
                    &HashSet::new(),
                    None,
                );
            } else if sl.tentpole {
                let mut top: Vec<usize> = cand_shows.clone();
                top.sort_by(|a, b| {
                    let wa = self.cat.shows[*a].c.weight
                        * self.prefer_boost(ch, &pool_names, &self.cat.shows[*a]);
                    let wb = self.cat.shows[*b].c.weight
                        * self.prefer_boost(ch, &pool_names, &self.cat.shows[*b]);
                    wb.partial_cmp(&wa).unwrap_or(std::cmp::Ordering::Equal)
                });
                top.truncate(3);
                fixed = Some(top[rng.gen_range(0..top.len())]);
            }

            let over_ok = (if last_slot {
                30
            } else {
                self.s.max_overrun_minutes
            }) * MIN;
            let early_ok = if last_slot {
                0
            } else {
                self.s.max_early_minutes * MIN
            };
            let mut tried: HashSet<String> = HashSet::new();
            let mut guard = 0;
            while day.t < e_ms - early_ok && guard < 60 {
                guard += 1;
                let remaining = e_ms - day.t;
                let lvl = self.level_at(&style, day.t);
                let mut ok: Vec<usize> = cand_shows
                    .iter()
                    .copied()
                    .filter(|&s| self.cat.shows[s].level() <= lvl)
                    .collect();
                if ok.is_empty() && (style == "subscription" || style == "none") {
                    ok = cand_shows.clone(); // soft rule: relax rather than go dark
                }
                if ok.is_empty() {
                    let safe: Vec<usize> = match &ch.template.fallback {
                        Some(f) => self
                            .pool_items(ch, f)?
                            .into_iter()
                            .filter_map(|c| if let Cand::Show(i) = c { Some(i) } else { None })
                            .filter(|&s| self.cat.shows[s].level() <= lvl)
                            .collect(),
                        None => vec![],
                    };
                    if safe.is_empty() {
                        day.add_flex((e_ms - day.t).min(30 * MIN), "zone");
                        continue;
                    }
                    ok = safe;
                }
                // prefer shows whose episodes fit what's left of the slot; borrow from the channel's
                // other pools if the slot's own pool has nothing short enough
                let fits = |pool: &[usize],
                            tried: &HashSet<String>,
                            spent: &HashSet<String>|
                 -> Vec<usize> {
                    pool.iter()
                        .copied()
                        .filter(|&s| {
                            let sh = &self.cat.shows[s];
                            sh.avg_duration <= (remaining + over_ok) as f64
                                && !tried.contains(&sh.key)
                                && !spent.contains(&sh.key)
                        })
                        .collect()
                };
                let mut pick_from = fits(&ok, &tried, &spent);
                if pick_from.is_empty() {
                    let others: Vec<usize> = self
                        .channel_shows(ch)
                        .into_iter()
                        .filter(|&s| self.cat.shows[s].level() <= lvl)
                        .collect();
                    pick_from = fits(&others, &tried, &spent);
                }
                if pick_from.is_empty() {
                    if remaining <= 12 * MIN && !last_slot {
                        break; // next slot starts a little early
                    }
                    let a: Vec<usize> = ok
                        .iter()
                        .copied()
                        .filter(|&s| {
                            !tried.contains(&self.cat.shows[s].key)
                                && !spent.contains(&self.cat.shows[s].key)
                        })
                        .collect();
                    let b: Vec<usize> = ok
                        .iter()
                        .copied()
                        .filter(|&s| !spent.contains(&self.cat.shows[s].key))
                        .collect();
                    pick_from = if !a.is_empty() {
                        a
                    } else if !b.is_empty() {
                        b
                    } else {
                        ok.clone()
                    };
                }
                let show = match fixed {
                    Some(f) if self.cat.shows[f].level() <= lvl && pick_from.contains(&f) => {
                        Some(f)
                    }
                    _ => {
                        let avoid = if ch.template.show.is_some() || ch.kind == "single-show" {
                            HashSet::new()
                        } else {
                            self.busy_titles(date, day.t, day.t + 60 * MIN, ch.number)
                        };
                        self.pick_show(
                            ch,
                            &pick_from,
                            &pool_names,
                            &used,
                            &mut rng,
                            last_show,
                            &avoid,
                            Some(date),
                        )
                    }
                };
                let Some(show) = show else { break };
                let order = sl.order.as_deref().or(ch.template.order.as_deref());
                let n = rng.gen_range(bmin..=bmax.max(bmin));
                let mut aired = 0;
                for _ in 0..n {
                    if day.t >= e_ms - (if last_slot { 0 } else { early_ok / 2 }) {
                        break;
                    }
                    // hard zones (free-to-air, kids) also bind the later episodes of a block
                    if (style == "fta" || style == "kids")
                        && self.cat.shows[show].level() > self.level_at(&style, day.t)
                    {
                        break;
                    }
                    let eps = self.next_episodes(state, ch.number, show, &mut rng, order);
                    if eps.is_empty() {
                        break;
                    }
                    let total: i64 = eps.iter().map(|e| e.duration_ms).sum();
                    let key = self.cat.shows[show].key.clone();
                    if !spent.contains(&key) && eps.iter().any(|e| aired_ids.contains(&e.id)) {
                        self.unread(state, ch.number, show, &eps, order);
                        spent.insert(key);
                        break;
                    }
                    if day.t + total > e_ms + over_ok {
                        self.unread(state, ch.number, show, &eps, order);
                        break;
                    }
                    for e in &eps {
                        aired_ids.insert(e.id);
                        self.aired.insert(e.id);
                        day.items.push(Item {
                            kind: ItemKind::Content,
                            title_id: e.id,
                            start_ms: day.t,
                            duration_ms: e.duration_ms,
                            title: self.cat.shows[show].title.clone(),
                            label: format!("S{:02}E{:02} {}", e.s, e.e, e.title)
                                .trim()
                                .to_owned(),
                            level: self.cat.shows[show].level(),
                            episode: true,
                            why: String::new(),
                            slot: sl.at.clone(),
                            remote: None,
                        });
                        day.t += e.duration_ms;
                        day.align_after(e.duration_ms);
                    }
                    aired += 1;
                }
                if aired > 0 {
                    if sl.tentpole && Some(show) == fixed {
                        fixed = None; // the tentpole anchors the top of the slot only
                    }
                    *used.entry(self.cat.shows[show].key.clone()).or_default() += aired;
                    last_show = Some(show);
                    tried.clear();
                } else {
                    tried.insert(self.cat.shows[show].key.clone());
                    if Some(show) == fixed {
                        fixed = None;
                    }
                }
            }
        }

        if day.t < day_e {
            day.slot = String::new();
            day.add_flex(day_e - day.t, "close");
        }
        let plan = DayPlan {
            channel: ch.number,
            date,
            start_ms: day_s,
            end_ms: day.t,
            items: day.items,
        };
        self.register(ch, &plan);
        Ok(plan)
    }
}

/// Plan one day with a fresh planner: `plan_day(channel, catalog snapshot, state, date)`.
pub fn plan_day(
    ch: &ChannelSpec,
    catalog: &Catalog,
    settings: &Settings,
    state: &mut State,
    date: NaiveDate,
) -> Result<Vec<Item>, PlanError> {
    Ok(Planner::new(catalog, settings.clone())
        .plan_day(ch, state, date, None)?
        .items)
}

impl std::error::Error for PlanError {}

/// Unroll a manual channel's looping lineup into a broadcast day. Programmes that are only on a
/// friend's Plex server are skipped unless the channel has `allow_friend_servers` on.
pub fn plan_manual(
    ch: &ChannelSpec,
    state: &mut State,
    date: NaiveDate,
    start: Option<i64>,
    s: &Settings,
) -> DayPlan {
    let zone = s.zone();
    let (mut day_s, day_e) = zone.day_bounds(date, s.day_start_time());
    if let Some(st) = start {
        if (st - day_s).abs() < 3 * 3600 * 1000 {
            day_s = st;
        }
    }
    let keep_times = ch
        .config
        .get("keepTimes")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    // Imported lineups keep every item's place and length (flex, missing and friend-only items air as gaps).
    let playable =
        |i: &LineupItem| i.title_id.is_some() || (i.remote.is_some() && ch.allow_friend_servers);
    let lineup: Vec<LineupItem> = lineup_of(&ch.config)
        .into_iter()
        .filter(|i| i.duration_ms > 0 && (keep_times || playable(i)))
        .collect();
    let mut items = Vec::new();
    let mut t = day_s;
    let gap = |t: i64, d: i64, why: &str, title: &str, label: &str| Item {
        kind: ItemKind::Gap,
        title_id: 0,
        start_ms: t,
        duration_ms: d,
        title: title.to_owned(),
        label: label.to_owned(),
        level: G,
        episode: false,
        why: why.to_owned(),
        slot: String::new(),
        remote: None,
    };
    if lineup.is_empty() || !lineup.iter().any(playable) {
        items.push(gap(t, day_e - t, "empty", "", ""));
        t = day_e;
    } else {
        let ck = format!("{}|manual", ch.number);
        let total: i64 = lineup.iter().map(|i| i.duration_ms).sum();
        let mut i = state.cursors.get(&ck).copied().unwrap_or(0) % lineup.len();
        // Follow Tunarr's clock: the lineup cycles from its start time.
        if let Some(anchor) = ch
            .config
            .get("startMs")
            .and_then(|v| v.as_i64())
            .filter(|_| keep_times)
        {
            let pos = (day_s - anchor).rem_euclid(total);
            let mut cum = 0;
            let mut found = (0, 0);
            for (k, it) in lineup.iter().enumerate() {
                if cum >= pos {
                    found = (k, cum);
                    break;
                }
                cum += it.duration_ms;
                found = (0, total); // wrapped: the next cycle's first item
            }
            i = found.0;
            if found.1 > pos {
                items.push(gap(t, found.1 - pos, "break", "", ""));
                t += found.1 - pos;
            }
        }
        while t < day_e {
            let it = &lineup[i];
            if it.title_id.is_some() || (it.remote.is_some() && ch.allow_friend_servers) {
                let remote = it.remote.clone().filter(|_| it.title_id.is_none());
                items.push(Item {
                    kind: ItemKind::Content,
                    title_id: it.title_id.unwrap_or(0),
                    start_ms: t,
                    duration_ms: it.duration_ms,
                    title: it.title.clone(),
                    label: it.label.clone(),
                    level: G,
                    episode: it.label.starts_with('S'),
                    why: String::new(),
                    slot: String::new(),
                    remote,
                });
            } else {
                items.push(gap(
                    t,
                    it.duration_ms,
                    if it.flex { "flex" } else { "missing" },
                    &it.title,
                    &it.label,
                ));
            }
            t += it.duration_ms;
            i = (i + 1) % lineup.len();
        }
        state.cursors.insert(ck, i);
    }
    DayPlan {
        channel: ch.number,
        date,
        start_ms: day_s,
        end_ms: t,
        items,
    }
}
