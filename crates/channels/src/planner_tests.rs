use std::collections::{HashMap, HashSet};

use chrono::NaiveDate;

use crate::model::*;
use crate::planner::Planner;
use crate::testkit::*;

fn d(day: u32) -> NaiveDate {
    // 2026-12-07 is a Monday
    NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
}

fn pools() -> std::collections::BTreeMap<String, Pool> {
    let mut p = std::collections::BTreeMap::new();
    p.insert("sitcom".into(), pool_kinds(&["sitcom"]));
    p.insert(
        "kids".into(),
        Pool {
            kinds: vec!["kids".into(), "cartoon".into()],
            max_rating: Some("PG".into()),
            ..Default::default()
        },
    );
    p.insert("crime".into(), pool_kinds(&["crime", "procedural"]));
    p.insert(
        "drama".into(),
        Pool {
            kinds: vec!["drama".into()],
            ..Default::default()
        },
    );
    p.insert("anim".into(), pool_kinds(&["prime_animation"]));
    p.insert(
        "movies".into(),
        Pool {
            movies: true,
            ..Default::default()
        },
    );
    p.insert(
        "any".into(),
        Pool {
            kinds: vec![
                "sitcom".into(),
                "drama".into(),
                "crime".into(),
                "kids".into(),
                "prime_animation".into(),
            ],
            ..Default::default()
        },
    );
    p
}

fn base_template() -> Template {
    Template {
        fallback: Some(PoolRef::One("any".into())),
        pools: pools(),
        daily: Some(vec![
            slot("05:00", "kids", (2, 3)),
            slot("09:00", "sitcom", (2, 3)),
            slot("12:00", "movies", (1, 1)),
            slot("14:00", "crime", (1, 2)),
            slot("18:00", "sitcom", (2, 2)),
            slot("20:30", "drama", (1, 2)),
            slot("23:00", "sitcom", (2, 4)),
            slot("02:00", "crime", (1, 2)),
        ]),
        ..Default::default()
    }
}

fn run_days(ch: &ChannelSpec, n: u32, st: &mut State, cat: &Catalog, s: &Settings) -> Vec<DayPlan> {
    let mut p = Planner::new(cat, s.clone());
    let mut out: Vec<DayPlan> = vec![];
    for i in 0..n {
        let prev = out.last().map(|x| x.end_ms);
        out.push(p.plan_day(ch, st, d(7 + i), prev).unwrap());
    }
    out
}

#[test]
fn deterministic() {
    let s = fixed_settings();
    let cat = sample_catalog(&s);
    let ch = spec(701, "subscription", base_template());
    let a = run_days(&ch, 2, &mut State::default(), &cat, &s);
    let b = run_days(&ch, 2, &mut State::default(), &cat, &s);
    assert_eq!(a, b);
    assert!(!a[0].items.is_empty());
}

#[test]
fn no_dead_air_and_days_chain() {
    let s = fixed_settings();
    let cat = sample_catalog(&s);
    let ch = spec(701, "subscription", base_template());
    let plans = run_days(&ch, 4, &mut State::default(), &cat, &s);
    let zone = s.zone();
    let (start0, _) = zone.day_bounds(d(7), s.day_start_time());
    assert_eq!(plans[0].start_ms, start0);
    for p in &plans {
        let mut t = p.start_ms;
        for it in &p.items {
            assert_eq!(it.start_ms, t, "gap before {}", it.title);
            t = it.end_ms();
        }
        assert_eq!(t, p.end_ms);
        let (_, e) = zone.day_bounds(p.date, s.day_start_time());
        // a day ends within a few minutes of 05:00 (the last slot may run over)
        assert!(
            (p.end_ms - e).abs() <= 45 * MIN,
            "end drift {}",
            (p.end_ms - e) / MIN
        );
        assert!(
            p.items.iter().all(|i| i.kind == ItemKind::Content),
            "no gaps without align"
        );
    }
    for w in plans.windows(2) {
        assert_eq!(w[1].start_ms, w[0].end_ms);
    }
}

#[test]
fn random_shows_do_not_repeat_until_exhausted_across_days() {
    let s = fixed_settings();
    let cat = sample_catalog(&s);
    let mut t = base_template();
    t.daily = Some(vec![slot("05:00", "sitcom", (2, 3))]);
    let ch = spec(701, "none", t);
    let mut st = State::default();
    let plans = run_days(&ch, 3, &mut st, &cat, &s);
    let mut count: HashMap<i64, u32> = HashMap::new();
    for p in &plans {
        for i in &p.items {
            *count.entry(i.title_id).or_default() += 1;
        }
    }
    // five sitcoms x 60 eps = 300 episodes; three days of 24h of 22-min episodes is ~196 episodes
    assert!(count.len() > 150, "{} distinct", count.len());
    let by_show: HashMap<String, u32> = {
        let mut m = HashMap::new();
        for p in &plans {
            for i in &p.items {
                *m.entry(i.title.clone()).or_default() += 1;
            }
        }
        m
    };
    assert!(
        by_show.values().all(|n| *n <= 60 + 1),
        "no show wraps within its deck: {by_show:?}"
    );
    assert!(
        count.values().all(|n| *n == 1),
        "an episode repeated before the deck was done"
    );
}

#[test]
fn ordered_cursor_carries_across_days() {
    let s = fixed_settings();
    let cat = sample_catalog(&s);
    let mut t = base_template();
    t.daily = Some(vec![slot("05:00", "drama", (1, 1))]);
    t.pools.insert(
        "drama".into(),
        Pool {
            shows: vec!["Gritty".into()],
            ..Default::default()
        },
    );
    let ch = spec(702, "none", t);
    let mut st = State::default();
    let plans = run_days(&ch, 3, &mut st, &cat, &s);
    let ids: Vec<i64> = plans
        .iter()
        .flat_map(|p| p.items.iter().map(|i| i.title_id))
        .collect();
    let g = cat.shows.iter().find(|s| s.title == "Gritty").unwrap();
    let want: Vec<i64> = (0..ids.len())
        .map(|i| g.episodes[i % g.episodes.len()].id)
        .collect();
    assert_eq!(
        ids, want,
        "ordered play follows the show's order across day boundaries"
    );
    assert!(ids.len() > 30);
}

#[test]
fn two_parters_air_together_in_order() {
    let s = fixed_settings();
    let mut raw = raw_show("Serial Sitcom", &["Comedy"], "TV-PG", 40, 22.0, 5000);
    raw.episodes[10].title = "Big Story (Part 1)".into();
    raw.episodes[11].title = "Big Story (Part 2)".into();
    raw.episodes.truncate(40);
    let cat = Catalog::build(
        vec![raw, raw_show("Other", &["Comedy"], "TV-PG", 40, 22.0, 9000)],
        vec![],
        &s,
    );
    let mut t = base_template();
    t.daily = Some(vec![slot("05:00", "sitcom", (1, 1))]);
    t.min_shows = Some(1);
    let ch = spec(703, "none", t);
    let plans = run_days(&ch, 6, &mut State::default(), &cat, &s);
    let ids: Vec<i64> = plans
        .iter()
        .flat_map(|p| p.items.iter().map(|i| i.title_id))
        .collect();
    if let Some(p1) = ids.iter().position(|i| *i == 5010) {
        assert_eq!(ids.get(p1 + 1), Some(&5011), "part 2 follows part 1");
    }
    if let Some(p2) = ids.iter().position(|i| *i == 5011) {
        assert!(p2 > 0 && ids[p2 - 1] == 5010, "part 2 never without part 1");
    }
    assert!(ids.contains(&5010) || ids.contains(&5011) || ids.len() < 100);
}

#[test]
fn blocks_are_one_to_four_and_never_same_show_back_to_back() {
    let s = fixed_settings();
    let cat = sample_catalog(&s);
    let mut t = base_template();
    t.daily = Some(vec![slot("05:00", "sitcom", (1, 4))]);
    let ch = spec(704, "none", t);
    let plans = run_days(&ch, 2, &mut State::default(), &cat, &s);
    let mut run = 0;
    let mut prev = String::new();
    let mut runs = vec![];
    for i in plans.iter().flat_map(|p| p.items.iter()) {
        if i.title == prev {
            run += 1;
        } else {
            if run > 0 {
                runs.push(run);
            }
            run = 1;
            prev = i.title.clone();
        }
    }
    assert!(runs.iter().all(|r| (1..=4).contains(r)), "{runs:?}");
    assert!(runs.len() > 10);
}

#[test]
fn weekday_strip_keeps_one_show_all_week() {
    let s = fixed_settings();
    let cat = sample_catalog(&s);
    let mut t = base_template();
    let mut strip = slot("18:00", "sitcom", (1, 1));
    strip.strip = true;
    t.daily = Some(vec![
        slot("05:00", "kids", (1, 2)),
        slot("17:00", "crime", (1, 1)),
        strip,
    ]);
    let ch = spec(705, "none", t);
    let plans = run_days(&ch, 5, &mut State::default(), &cat, &s);
    let zone = s.zone();
    let mut shows = HashSet::new();
    for p in &plans {
        let at18 = zone.to_ms(p.date.and_hms_opt(18, 0, 0).unwrap());
        let it = p
            .items
            .iter()
            .find(|i| i.start_ms >= at18 && i.slot == "18:00")
            .expect("strip slot has content");
        shows.insert(it.title.clone());
    }
    assert_eq!(shows.len(), 1, "{shows:?}");
}

#[test]
fn tentpole_and_marathon() {
    let s = fixed_settings();
    let mut cat_raw = vec![];
    for (i, n) in ["Big Hit", "Big Two", "Big Three"].iter().enumerate() {
        cat_raw.push(raw_show(
            n,
            &["Comedy"],
            "TV-PG",
            400,
            22.0,
            1000 + i as i64 * 1000,
        ));
    }
    for (i, n) in ["A", "B", "C", "D", "E", "F"].iter().enumerate() {
        cat_raw.push(raw_show(
            n,
            &["Comedy"],
            "TV-PG",
            20,
            22.0,
            100_000 + i as i64 * 1000,
        ));
    }
    let cat = Catalog::build(cat_raw, vec![], &s);
    let mut t = base_template();
    let mut tent = slot("19:00", "sitcom", (1, 1));
    tent.tentpole = true;
    let mut mar = slot("10:00", "sitcom", (4, 6));
    mar.marathon = true;
    t.daily = Some(vec![
        slot("05:00", "sitcom", (1, 2)),
        mar,
        slot("15:00", "sitcom", (1, 2)),
        tent,
        slot("20:00", "sitcom", (1, 2)),
    ]);
    let ch = spec(706, "none", t);
    let plans = run_days(&ch, 3, &mut State::default(), &cat, &s);
    let zone = s.zone();
    for p in &plans {
        let at = |h| zone.to_ms(p.date.and_hms_opt(h, 0, 0).unwrap());
        let tp = p.items.iter().find(|i| i.slot == "19:00").unwrap();
        assert!(
            tp.title.starts_with("Big"),
            "tentpole goes to a top-weighted show: {}",
            tp.title
        );
        let m: HashSet<&str> = p
            .items
            .iter()
            .filter(|i| i.slot == "10:00" && i.start_ms >= at(10) && i.start_ms < at(15))
            .map(|i| i.title.as_str())
            .collect();
        assert_eq!(m.len(), 1, "marathon is one show: {m:?}");
        let n = p.items.iter().filter(|i| i.slot == "10:00").count();
        assert!(n >= 4, "{n}");
    }
}

#[test]
fn fta_classification_zones_hold() {
    let s = fixed_settings();
    let cat = sample_catalog(&s);
    let mut t = base_template();
    t.pools.insert(
        "mixed".into(),
        Pool {
            kinds: vec![
                "sitcom".into(),
                "drama".into(),
                "kids".into(),
                "adult_animation".into(),
                "crime".into(),
            ],
            ..Default::default()
        },
    );
    t.daily = Some(vec![slot("05:00", "mixed", (1, 2))]);
    t.fallback = Some(PoolRef::One("kids".into()));
    let ch = spec(796, "fta", t);
    let plans = run_days(&ch, 3, &mut State::default(), &cat, &s);
    let zone = s.zone();
    use chrono::{Datelike, Timelike};
    let mut late_ma = 0;
    for it in plans.iter().flat_map(|p| p.items.iter()) {
        let l = zone.from_ms(it.start_ms);
        let mins = l.time().hour() * 60 + l.time().minute();
        let allowed =
            crate::classify::allowed_level("fta", mins, l.date().weekday().num_days_from_monday());
        assert!(
            it.level <= allowed,
            "{} ({}) at {:?} exceeds {}",
            it.title,
            it.level,
            l,
            allowed
        );
        if it.level == crate::classify::MA {
            late_ma += 1;
        }
    }
    assert!(late_ma > 0, "MA content does air after 20:30");
}

#[test]
fn kids_channel_is_g_pg_only() {
    let s = fixed_settings();
    let cat = sample_catalog(&s);
    let mut t = base_template();
    t.pools.insert(
        "everything".into(),
        Pool {
            kinds: vec![
                "kids".into(),
                "crime".into(),
                "drama".into(),
                "sitcom".into(),
            ],
            ..Default::default()
        },
    );
    t.daily = Some(vec![
        slot("05:00", "everything", (1, 2)),
        slot("12:00", "movies", (1, 1)),
    ]);
    t.fallback = Some(PoolRef::One("kids".into()));
    let ch = spec(704, "kids", t);
    let plans = run_days(&ch, 2, &mut State::default(), &cat, &s);
    for it in plans
        .iter()
        .flat_map(|p| p.items.iter())
        .filter(|i| i.kind == ItemKind::Content)
    {
        assert!(
            it.level <= crate::classify::PG,
            "{} level {}",
            it.title,
            it.level
        );
    }
}

#[test]
fn subscription_holds_ma_until_2030() {
    let s = fixed_settings();
    let cat = sample_catalog(&s);
    let mut t = base_template();
    t.pools.insert(
        "mixed".into(),
        Pool {
            kinds: vec!["sitcom".into(), "drama".into()],
            ..Default::default()
        },
    );
    t.daily = Some(vec![slot("05:00", "mixed", (1, 2))]);
    let ch = spec(710, "subscription", t);
    let plans = run_days(&ch, 2, &mut State::default(), &cat, &s);
    let zone = s.zone();
    use chrono::Timelike;
    for it in plans.iter().flat_map(|p| p.items.iter()) {
        let l = zone.from_ms(it.start_ms);
        let m = l.time().hour() * 60 + l.time().minute();
        if (5 * 60..20 * 60 + 30).contains(&m) {
            assert!(it.level <= crate::classify::M, "{} at {:?}", it.title, l);
        }
    }
}

#[test]
fn episodes_fit_slots_with_small_overrun_only() {
    let s = fixed_settings();
    let cat = sample_catalog(&s);
    let ch = spec(701, "subscription", base_template());
    let plans = run_days(&ch, 3, &mut State::default(), &cat, &s);
    let zone = s.zone();
    for p in &plans {
        let slots: Vec<i64> = ch
            .template
            .daily
            .as_ref()
            .unwrap()
            .iter()
            .map(|sl| {
                let at = parse_hm(&sl.at).unwrap();
                let day = if at >= s.day_start_time() {
                    p.date
                } else {
                    p.date + chrono::Duration::days(1)
                };
                zone.to_ms(day.and_time(at))
            })
            .collect();
        // every slot boundary is hit within the early/overrun allowances (movies and last slot excepted)
        for b in slots.iter().skip(1) {
            let near = p.items.iter().any(|i| (i.start_ms - b).abs() <= 25 * MIN);
            assert!(near, "nothing starts near slot boundary");
        }
    }
}

#[test]
fn single_show_channel_random_and_only_if_content() {
    let s = fixed_settings();
    let cat = sample_catalog(&s);
    let t = Template {
        show: Some(PoolRef::One("South Park".into())),
        ..Default::default()
    };
    let ch = spec(761, "none", t);
    let mut p = Planner::new(&cat, s.clone());
    assert!(p.channel_ok(&ch));
    let plan = p.plan_day(&ch, &mut State::default(), d(7), None).unwrap();
    assert!(plan.items.iter().all(|i| i.title == "South Park"));
    assert!(plan.items.len() > 30);
    let t = Template {
        show: Some(PoolRef::One("Not In Library".into())),
        ..Default::default()
    };
    let ch2 = spec(762, "none", t);
    assert!(!p.channel_ok(&ch2));
    // a network needs variety
    let mut t = base_template();
    t.min_shows = Some(100);
    assert!(!p.channel_ok(&spec(1, "fta", t)));
    assert!(p.channel_ok(&spec(2, "fta", base_template())));
}

#[test]
fn alignment_inserts_gap_items() {
    let s = fixed_settings();
    let cat = sample_catalog(&s);
    let mut t = base_template();
    t.align_minutes = Some(30);
    t.daily = Some(vec![slot("05:00", "kids", (3, 3))]);
    let ch = spec(704, "kids", t);
    let plans = run_days(&ch, 1, &mut State::default(), &cat, &s);
    let gaps: Vec<_> = plans[0]
        .items
        .iter()
        .filter(|i| i.kind == ItemKind::Gap)
        .collect();
    assert!(!gaps.is_empty());
    for g in gaps {
        assert!(g.duration_ms <= s.max_pad_minutes * MIN + 1 || g.why == "close");
    }
}

#[test]
fn days_without_overlap_between_channels_prefer_different_shows() {
    let s = fixed_settings();
    let cat = sample_catalog(&s);
    let mut t = base_template();
    t.daily = Some(vec![slot("05:00", "sitcom", (1, 1))]);
    let a = spec(701, "none", t.clone());
    let b = spec(702, "none", t);
    let mut p = Planner::new(&cat, s.clone());
    let mut st = State::default();
    let pa = p.plan_day(&a, &mut st, d(7), None).unwrap();
    let pb = p.plan_day(&b, &mut st, d(7), None).unwrap();
    let overlap = pb
        .items
        .iter()
        .filter(|ib| {
            pa.items.iter().any(|ia| {
                ia.title == ib.title && ia.start_ms < ib.end_ms() && ia.end_ms() > ib.start_ms
            })
        })
        .count();
    assert!(
        overlap * 3 < pb.items.len(),
        "simulcast {overlap}/{}",
        pb.items.len()
    );
}

#[test]
fn unknown_pool_is_an_error() {
    let s = fixed_settings();
    let cat = sample_catalog(&s);
    let mut t = base_template();
    t.daily = Some(vec![slot("05:00", "nope", (1, 1))]);
    let ch = spec(1, "none", t);
    assert!(Planner::new(&cat, s)
        .plan_day(&ch, &mut State::default(), d(7), None)
        .is_err());
}
