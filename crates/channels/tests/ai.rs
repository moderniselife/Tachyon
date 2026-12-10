use std::collections::HashSet;
use std::sync::Mutex;

use async_trait::async_trait;
use chrono::NaiveDate;
use serde_json::json;
use tachyon_channels::ai::*;
use tachyon_channels::model::*;
use tachyon_channels::planner::Planner;
use tachyon_channels::testkit::*;

struct Fake {
    answers: Mutex<Vec<Result<String, String>>>,
    seen: Mutex<Vec<(String, String)>>,
}

impl Fake {
    fn new(a: Vec<Result<String, String>>) -> Self {
        Fake {
            answers: Mutex::new(a),
            seen: Mutex::new(vec![]),
        }
    }
}

#[async_trait]
impl Llm for Fake {
    async fn complete(&self, system: &str, user: &str, _max: u32) -> Result<String, String> {
        self.seen
            .lock()
            .unwrap()
            .push((system.to_owned(), user.to_owned()));
        let mut a = self.answers.lock().unwrap();
        if a.is_empty() {
            return Err("no more answers".into());
        }
        a.remove(0)
    }
}

fn setup() -> (Catalog, Settings) {
    let s = fixed_settings();
    (sample_catalog(&s), s)
}

fn good() -> String {
    json!({
        "name": "Laugh Loop",
        "classification": "fta",
        "template": {
            "fallback": "sitcoms",
            "pools": {
                "sitcoms": {"kinds": ["sitcom"], "prefer": ["Frasier", "Not A Real Show"]},
                "kids": {"kinds": ["kids"], "max_rating": "PG"},
                "ghosts": {"kinds": ["anime"]},
                "Bad Name!": {"kinds": ["crime", "wizards"], "max_rating": "XXX"}
            },
            "daily": [
                {"at": "5:00", "pool": "kids", "block": [1, 9]},
                {"at": "25:99", "pool": "sitcoms"},
                {"at": "09:00", "pool": ["sitcoms", "ghosts"], "block": 3, "strip": true},
                {"at": "09:00", "pool": "sitcoms"},
                {"at": "19:30", "pool": "nope", "tentpole": true},
                {"at": "23:00", "pool": "sitcoms", "block": [2, 4]}
            ]
        }
    })
    .to_string()
}

#[tokio::test]
async fn generates_repairs_and_plans() {
    let (cat, s) = setup();
    let llm = Fake::new(vec![Ok(format!(
        "Sure! Here you go:\n```json\n{}\n```",
        good()
    ))]);
    let d = generate_channel(
        &llm,
        &cat,
        &s,
        "a comedy channel with sitcoms all day and cartoons at breakfast",
        None,
    )
    .await
    .unwrap();
    assert_eq!(d.name, "Laugh Loop");
    assert_eq!(d.classification, "fta");
    let t = &d.template;
    // unknown / empty pools gone, names cleaned
    assert!(t.pools.contains_key("sitcoms") && t.pools.contains_key("kids"));
    assert!(
        !t.pools.contains_key("ghosts"),
        "anime pool matches nothing here"
    );
    assert_eq!(
        t.pools["sitcoms"].prefer,
        vec!["Frasier".to_string()],
        "unknown show dropped"
    );
    let bad = &t.pools["bad_name"];
    assert_eq!(bad.kinds, vec!["crime".to_string()]);
    assert_eq!(bad.max_rating, None);
    let slots = t.daily.as_ref().unwrap();
    let ats: Vec<&str> = slots.iter().map(|x| x.at.as_str()).collect();
    assert!(!ats.contains(&"25:99"));
    assert_eq!(
        ats.iter().filter(|a| **a == "09:00").count(),
        1,
        "duplicates dropped"
    );
    assert_eq!(
        ats[0], "05:00",
        "time normalised and the day starts at 05:00"
    );
    assert_eq!(
        slots[0].block.as_ref().unwrap().bounds(),
        (1, 4),
        "block clamped to 1..4"
    );
    let at_9 = slots.iter().find(|x| x.at == "09:00").unwrap();
    assert!(
        at_9.strip && at_9.pool == Some(PoolRef::One("sitcoms".into())),
        "the empty pool left the list"
    );
    let at_1930 = slots.iter().find(|x| x.at == "19:30").unwrap();
    assert!(
        at_1930.pool.is_none() && at_1930.tentpole,
        "unknown pool dropped, falls back"
    );
    assert!(d.notes.iter().any(|n| n.contains("unknown show")));
    assert!(d.notes.iter().any(|n| n.contains("ghosts")));
    assert_eq!(d.exchanges.len(), 1);

    // the brief and a compact catalog summary went to the model
    let seen = llm.seen.lock().unwrap();
    assert!(seen[0].1.contains("comedy channel") && seen[0].1.contains("Frasier"));
    assert!(
        seen[0].1.len() < 6000,
        "prompt stays small: {}",
        seen[0].1.len()
    );
    assert!(seen[0].0.contains("strip") && seen[0].0.contains("tentpole"));

    // and it plans with the very same planner
    let plan = preview_template(
        &cat,
        &s,
        &d.template,
        &d.classification,
        NaiveDate::from_ymd_opt(2026, 12, 8).unwrap(),
    )
    .unwrap();
    assert!(plan.items.len() > 20);
    let mut t = plan.start_ms;
    for it in &plan.items {
        assert_eq!(it.start_ms, t);
        t = it.end_ms();
    }
}

#[tokio::test]
async fn kids_classification_is_enforced_on_every_pool() {
    let (cat, s) = setup();
    let raw = json!({
        "name": "Tiny", "classification": "fta",
        "template": {"pools": {"a": {"kinds": ["kids", "crime"], "max_rating": "MA15+"}, "b": {"kinds": ["sitcom"]}}, "daily": [{"at": "05:00", "pool": ["a", "b"], "block": [1, 2]}]}
    });
    let llm = Fake::new(vec![Ok(raw.to_string())]);
    let d = generate_channel(&llm, &cat, &s, "for toddlers", Some("kids"))
        .await
        .unwrap();
    assert_eq!(
        d.classification, "kids",
        "the requested policy wins over the model's"
    );
    assert_eq!(d.template.pools["a"].max_rating.as_deref(), Some("PG"));
    assert!(d.template.pools["fallback"].max_rating.as_deref() == Some("PG"));
    let plan = preview_template(
        &cat,
        &s,
        &d.template,
        &d.classification,
        NaiveDate::from_ymd_opt(2026, 12, 8).unwrap(),
    )
    .unwrap();
    assert!(plan
        .items
        .iter()
        .filter(|i| i.kind == ItemKind::Content)
        .all(|i| i.level <= tachyon_channels::classify::PG));
}

#[tokio::test]
async fn gaps_are_filled_and_the_day_starts_on_time() {
    let (cat, s) = setup();
    let raw = json!({"template": {"pools": {"s": {"kinds": ["sitcom"]}}, "fallback": "s", "weekday": [{"at": "12:00", "pool": "s"}, {"at": "23:00", "pool": "s"}]}});
    let llm = Fake::new(vec![Ok(raw.to_string())]);
    let d = generate_channel(&llm, &cat, &s, "x", None).await.unwrap();
    let slots = d.template.weekday.as_ref().unwrap();
    assert_eq!(slots[0].at, "05:00");
    let pos = |a: &str| {
        (parse_hm(a).unwrap() - parse_hm("05:00").unwrap())
            .num_minutes()
            .rem_euclid(1440)
    };
    for w in slots.windows(2) {
        assert!(
            pos(&w[1].at) - pos(&w[0].at) <= 360,
            "gap between {} and {}",
            w[0].at,
            w[1].at
        );
    }
    assert!(pos("05:00") + 1440 - pos(&slots.last().unwrap().at) <= 1440);
    // no weekend template: the planner has none for weekends, and that is the model's choice;
    // a weekday plan works
    let monday = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
    assert!(preview_template(&cat, &s, &d.template, &d.classification, monday).is_ok());
}

#[tokio::test]
async fn retries_once_when_the_answer_is_not_usable() {
    let (cat, s) = setup();
    let llm = Fake::new(vec![
        Ok("I think a sitcom channel would be great!".into()),
        Ok(good()),
    ]);
    let d = generate_channel(&llm, &cat, &s, "sitcoms", None)
        .await
        .unwrap();
    assert_eq!(d.exchanges.len(), 2);
    let seen = llm.seen.lock().unwrap();
    assert!(seen[1].1.contains("rejected: the answer is not JSON"));
}

#[tokio::test]
async fn gives_up_cleanly_and_reports_provider_errors() {
    let (cat, s) = setup();
    let llm = Fake::new(vec![Ok("nope".into()), Ok("{\"template\": {\"pools\": {\"x\": {\"kinds\": [\"anime\"]}}, \"daily\": [{\"at\": \"05:00\", \"pool\": \"x\"}]}}".into())]);
    let e = generate_channel(&llm, &cat, &s, "anime all day", None)
        .await
        .unwrap_err();
    assert!(e.message.contains("nothing that fits"), "{e}");
    assert_eq!(e.exchanges.len(), 2);
    let llm = Fake::new(vec![Err("provider down".into())]);
    let e = generate_channel(&llm, &cat, &s, "x", None)
        .await
        .unwrap_err();
    assert_eq!(e.message, "provider down");
    assert_eq!(e.exchanges.len(), 1);
    assert_eq!(e.exchanges[0].error.as_deref(), Some("provider down"));
}

#[tokio::test]
async fn single_show_brief() {
    let (cat, s) = setup();
    let raw =
        json!({"name": "All Frasier", "classification": "none", "template": {"show": "Frasier"}});
    let llm = Fake::new(vec![Ok(raw.to_string())]);
    let d = generate_channel(&llm, &cat, &s, "just Frasier", None)
        .await
        .unwrap();
    assert_eq!(d.template.show, Some(PoolRef::One("Frasier".into())));
    let plan = preview_template(
        &cat,
        &s,
        &d.template,
        &d.classification,
        NaiveDate::from_ymd_opt(2026, 12, 8).unwrap(),
    )
    .unwrap();
    assert!(plan.items.iter().all(|i| i.title == "Frasier"));
    let raw = json!({"template": {"show": "Not Real"}});
    let llm = Fake::new(vec![Ok(raw.to_string()), Ok(raw.to_string())]);
    assert!(generate_channel(&llm, &cat, &s, "x", None).await.is_err());
}

#[tokio::test]
async fn lineup_suggestions_get_free_numbers_and_unusable_ones_are_dropped() {
    let (cat, mut s) = setup();
    s.min_shows = 2;
    let ch = |name: &str, kind: &str| json!({"name": name, "brief": format!("{name} brief"), "classification": "subscription", "template": {"pools": {"p": {"kinds": [kind]}}, "fallback": "p", "daily": [{"at": "05:00", "pool": "p", "block": [2, 3]}]}});
    let answer = json!({"channels": [ch("Sitcom Central", "sitcom"), ch("Anime Hour", "anime"), ch("Cartoon Club", "kids"), ch("Sitcom Central", "sitcom"), ch("Crime Time", "crime")]});
    let llm = Fake::new(vec![Ok(answer.to_string())]);
    let taken: HashSet<i32> = [800, 802].into_iter().collect();
    let (list, ex) = suggest_lineup(&llm, &cat, &s, 5, &taken, 800, &["Existing".to_string()])
        .await
        .unwrap();
    let names: Vec<&str> = list.iter().map(|x| x.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["Sitcom Central", "Cartoon Club", "Crime Time"],
        "anime has no content, the duplicate is skipped"
    );
    let nums: Vec<i32> = list.iter().map(|x| x.number).collect();
    assert_eq!(nums, vec![801, 803, 804]);
    assert_eq!(ex.len(), 1);
    assert!(llm.seen.lock().unwrap()[0].1.contains("Existing"));
    // every suggestion is runnable
    let mut p = Planner::new(&cat, s.clone());
    for sug in &list {
        let spec = ChannelSpec {
            id: 0,
            number: sug.number,
            name: sug.name.clone(),
            kind: "ai".into(),
            classification: sug.classification.clone(),
            template: sug.template.clone(),
            enabled: true,
            config: json!({}),
            allow_friend_servers: false,
        };
        assert!(p.channel_ok(&spec));
    }
    let llm = Fake::new(vec![Ok("[]".into())]);
    assert!(suggest_lineup(&llm, &cat, &s, 3, &taken, 800, &[])
        .await
        .is_err());
}

#[test]
fn summary_is_compact() {
    let (cat, _) = setup();
    let sum = catalog_summary(&cat, 5);
    assert!(sum.contains("sitcom (") && sum.contains("MOVIES: 4 total"));
    assert!(sum.lines().filter(|l| l.contains(" | ")).count() <= 6);
    assert!(extract_json("noise {\"a\": 1} trailing").is_some());
    assert!(extract_json("no json").is_none());
}
