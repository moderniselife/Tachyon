mod common;

use tachyon_channels::import_syndicate::*;
use tachyon_channels::model::*;
use tachyon_channels::planner::Planner;
use tachyon_channels::store;
use tachyon_channels::testkit::*;

const FIXTURE: &str = include_str!("fixtures/syndicate-channels.toml");

#[test]
fn parses_the_real_config() {
    let imp = parse_syndicate(FIXTURE).unwrap();
    assert!(imp.channels.len() >= 30, "{} channels", imp.channels.len());
    assert!(imp.warnings.is_empty(), "{:?}", imp.warnings);
    assert_eq!(imp.settings.day_start, "05:00");
    assert_eq!(imp.settings.run_at, "04:30");
    assert_eq!(imp.settings.days_ahead, 3);
    assert_eq!(imp.settings.movie_repeat_days, 21);
    assert_eq!(
        imp.settings
            .shows
            .get("Neighbours")
            .and_then(|o| o.mode.as_deref()),
        Some("ordered")
    );
    assert_eq!(
        imp.settings.shows.get("Bluey").map(|o| o.add_kinds.clone()),
        Some(vec!["preschool".to_string()])
    );

    let prime = imp.channels.iter().find(|c| c.number == 796).unwrap();
    assert_eq!(prime.name, "Syndicate Prime");
    assert_eq!(prime.classification.as_deref(), Some("fta"));
    assert_eq!(prime.kind.as_deref(), Some("syndicate-template"));
    let t: Template = serde_json::from_value(prime.template.clone().unwrap()).unwrap();
    assert_eq!(t.weekday.as_ref().unwrap().len(), 16);
    assert!(t
        .weekday
        .as_ref()
        .unwrap()
        .iter()
        .any(|s| s.strip && s.at == "18:00"));
    assert!(t
        .weekday
        .as_ref()
        .unwrap()
        .iter()
        .any(|s| s.tentpole && s.at == "20:30"));
    assert!(t
        .weekend
        .as_ref()
        .unwrap()
        .iter()
        .any(|s| s.marathon && s.at == "14:00"));
    assert!(
        t.pools.contains_key("sitcom_classic")
            && t.pools.contains_key("movies_comedy")
            && t.pools.contains_key("general")
    );
    assert_eq!(t.pools["sitcom_classic"].prefer[0], "Frasier");
    assert_eq!(
        t.pools["movies_comedy"].exclude_genres,
        vec!["Animation".to_string()]
    );

    let movies = imp.channels.iter().find(|c| c.number == 750).unwrap();
    let t: Template = serde_json::from_value(movies.template.clone().unwrap()).unwrap();
    let multi = t
        .daily
        .as_ref()
        .unwrap()
        .iter()
        .find(|s| s.at == "21:30")
        .unwrap();
    assert_eq!(
        multi.pool.as_ref().unwrap().names(),
        vec!["movies_action", "movies_horror"]
    );

    let sp = imp.channels.iter().find(|c| c.number == 761).unwrap();
    assert_eq!(sp.kind.as_deref(), Some("single-show"));
    assert_eq!(sp.classification.as_deref(), Some("none"));
    assert_eq!(sp.config.as_ref().unwrap()["show"], "South Park");
    let bluey = imp.channels.iter().find(|c| c.number == 781).unwrap();
    let t: Template = serde_json::from_value(bluey.template.clone().unwrap()).unwrap();
    assert_eq!(
        t.daily.as_ref().unwrap()[0]
            .block
            .as_ref()
            .unwrap()
            .bounds(),
        (3, 6)
    );
    assert_eq!(
        imp.channels
            .iter()
            .find(|c| c.number == 763)
            .unwrap()
            .config
            .as_ref()
            .unwrap()["color"],
        "#f59f00"
    );
}

#[test]
fn imported_templates_plan_against_a_library() {
    let imp = parse_syndicate(FIXTURE).unwrap();
    let settings = Settings {
        timezone: "+10:00".into(),
        shows: imp.settings.shows.clone(),
        ..Default::default()
    };
    let mut shows = vec![];
    let mut id = 1000;
    for (t, n, g, r, m) in [
        ("Frasier", 100, vec!["Comedy"], "TV-PG", 22.0),
        ("Friends", 100, vec!["Comedy"], "TV-14", 22.0),
        ("Seinfeld", 100, vec!["Comedy"], "TV-PG", 22.0),
        ("The Office", 100, vec!["Comedy"], "TV-14", 22.0),
        ("Cheers", 100, vec!["Comedy"], "TV-PG", 22.0),
        ("The Big Bang Theory", 100, vec!["Comedy"], "TV-PG", 22.0),
        ("Bluey", 60, vec!["Animation", "Kids"], "TV-Y", 8.0),
        (
            "SpongeBob SquarePants",
            100,
            vec!["Animation", "Kids"],
            "TV-Y7",
            11.0,
        ),
        ("NCIS", 300, vec!["Crime", "Drama"], "TV-14", 43.0),
        ("Survivor", 40, vec!["Reality"], "TV-PG", 43.0),
        (
            "The Simpsons",
            400,
            vec!["Animation", "Comedy", "Family"],
            "TV-PG",
            22.0,
        ),
        (
            "South Park",
            200,
            vec!["Animation", "Comedy"],
            "TV-MA",
            22.0,
        ),
        (
            "Family Guy",
            200,
            vec!["Animation", "Comedy"],
            "TV-14",
            22.0,
        ),
    ] {
        shows.push(raw_show(t, &g, r, n, m, id));
        id += 1000;
    }
    let movies = (0..8)
        .map(|i| {
            raw_movie(
                900_000 + i,
                &format!("Movie {i}"),
                if i % 2 == 0 { &["Comedy"] } else { &["Action"] },
                "PG",
                100,
            )
        })
        .collect();
    let cat = Catalog::build(shows, movies, &settings);
    let mut planner = Planner::new(&cat, settings.clone());
    let mut live = vec![];
    for n in &imp.channels {
        let spec = ChannelSpec {
            id: n.number as i64,
            number: n.number,
            name: n.name.clone(),
            kind: n.kind.clone().unwrap(),
            classification: n.classification.clone().unwrap(),
            template: serde_json::from_value(n.template.clone().unwrap()).unwrap(),
            enabled: true,
            config: n.config.clone().unwrap(),
            allow_friend_servers: false,
        };
        if planner.channel_ok(&spec) {
            live.push(spec);
        }
    }
    let nums: Vec<i32> = live.iter().map(|c| c.number).collect();
    assert!(
        nums.contains(&796)
            && nums.contains(&701)
            && nums.contains(&761)
            && nums.contains(&763)
            && nums.contains(&781),
        "{nums:?}"
    );
    assert!(
        nums.contains(&750),
        "movies-only channel has movies: {nums:?}"
    );
    assert!(
        !nums.contains(&702),
        "Case File needs four crime/drama/reality shows: {nums:?}"
    );
    assert!(!nums.contains(&740), "Toonami has no anime here: {nums:?}");
    let mut state = State::default();
    for ch in &live {
        let mut prev = None;
        for d in 0..2 {
            let date = chrono::NaiveDate::from_ymd_opt(2026, 12, 7 + d).unwrap();
            let p = planner.plan_day(ch, &mut state, date, prev).unwrap();
            assert!(!p.items.is_empty());
            let mut t = p.start_ms;
            for it in &p.items {
                assert_eq!(it.start_ms, t);
                t = it.end_ms();
            }
            prev = Some(p.end_ms);
        }
    }
}

#[tokio::test]
async fn imports_into_the_database_idempotently() {
    let Some(db) = common::Db::new().await else {
        return;
    };
    let a = import_syndicate(&db.pool, FIXTURE).await.unwrap();
    assert!(a.created >= 30 && a.updated == 0);
    let b = import_syndicate(&db.pool, FIXTURE).await.unwrap();
    assert_eq!(b.created, 0);
    assert_eq!(b.updated, a.created);
    let ch = store::list_channels(&db.pool).await.unwrap();
    assert_eq!(ch.len(), a.created);
    assert!(
        ch.iter().all(|c| !c.active),
        "nothing is active until the library has content"
    );
    let (report,): (serde_json::Value,) =
        sqlx::query_as("SELECT report FROM vchannel_import_runs WHERE id = $1")
            .bind(a.run_id)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!(
        report
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["status"] == "created")
            .count(),
        a.created
    );
    assert!(import_syndicate(&db.pool, "not [toml").await.is_err());
    let s = store::load_settings(&db.pool).await;
    assert!(s.shows.contains_key("Doctor Who"));
    db.finish().await;
}
