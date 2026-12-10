mod common;

use std::collections::HashMap;

use chrono::{Duration, Utc};
use serde_json::Value;
use tachyon_channels::import_tunarr::*;
use tachyon_channels::{run_once, store, upcoming, RunOptions};

fn fixture() -> FixtureTunarr {
    let v: HashMap<String, Value> =
        serde_json::from_str(include_str!("fixtures/tunarr.json")).unwrap();
    FixtureTunarr(v)
}

const HOME: &str = "dd193e60-3419-49dd-83df-09c58db033ac";

async fn show_row(db: &common::Db, name: &str, tmdb: Option<i64>) -> i64 {
    sqlx::query_scalar("INSERT INTO titles (kind, name, sort_name, tmdb_id) VALUES ('show', $1, $1, $2) RETURNING id").bind(name).bind(tmdb).fetch_one(&db.pool).await.unwrap()
}

/// An episode with an available file. `tmdb`/`key` are the episode's own ids.
async fn episode_row(
    db: &common::Db,
    show: i64,
    season: i32,
    ep: i32,
    tmdb: Option<i64>,
    key: Option<&str>,
    minutes: i64,
) -> i64 {
    let se: i64 = match sqlx::query_scalar("SELECT id FROM titles WHERE kind = 'season' AND parent_id = $1 AND season_number = $2").bind(show).bind(season).fetch_optional(&db.pool).await.unwrap() {
        Some(i) => i,
        None => sqlx::query_scalar("INSERT INTO titles (kind, parent_id, name, sort_name, season_number) VALUES ('season', $1, 'S', 'S', $2) RETURNING id").bind(show).bind(season).fetch_one(&db.pool).await.unwrap(),
    };
    let meta = key
        .map(|k| serde_json::json!({ "plexKey": k }))
        .unwrap_or_else(|| serde_json::json!({}));
    let id: i64 = sqlx::query_scalar("INSERT INTO titles (kind, parent_id, name, sort_name, episode_number, season_number, tmdb_id, metadata) VALUES ('episode', $1, 'E', 'E', $2, $3, $4, $5) RETURNING id").bind(se).bind(ep).bind(season).bind(tmdb).bind(meta).fetch_one(&db.pool).await.unwrap();
    sqlx::query("INSERT INTO files (source_id, title_id, path, size, duration_ms) SELECT id, $1, $2, 1, $3 FROM sources LIMIT 1").bind(id).bind(format!("/e/{id}.mkv")).bind(minutes * 60_000).execute(&db.pool).await.unwrap();
    id
}

#[tokio::test]
async fn parses_the_real_programming_shape() {
    let f = fixture();
    let chans = f.0.get("/api/channels").unwrap().as_array().unwrap();
    let id = chans[0]["id"].as_str().unwrap();
    let e = parse_programming(f.0.get(&format!("/api/channels/{id}/programming")).unwrap());
    assert_eq!(e.len(), 41);
    let Entry::Prog(p) = &e[0] else { panic!() };
    assert_eq!(
        (
            p.kind.as_str(),
            p.title.as_str(),
            p.show.as_deref(),
            p.season,
            p.episode,
            p.year,
            p.duration_ms
        ),
        (
            "episode",
            "Lee Benson",
            Some("King Gary"),
            Some(1),
            Some(1),
            Some(2020),
            1_800_000
        )
    );
    assert_eq!(
        (
            p.rating_key.as_deref(),
            p.plex_guid.as_deref(),
            p.tmdb,
            p.show_tmdb,
            p.show_tvdb,
            p.show_imdb.as_deref(),
            p.source_id.as_deref()
        ),
        (
            Some("311038"),
            Some("plex://episode/5d9c1a3ee98e47001ebd03cb"),
            Some(1650871),
            Some(85190),
            Some(356587),
            Some("tt9548664"),
            Some(HOME)
        )
    );
    assert!(matches!(e[5], Entry::Flex(60_000)));
    assert!(matches!(&e[11], Entry::Redirect(c) if c == "other-chan"));
    let Entry::Prog(m) = e.last().unwrap() else {
        panic!()
    };
    assert_eq!(
        (
            m.kind.as_str(),
            m.title.as_str(),
            m.year,
            m.tmdb,
            m.show.as_deref()
        ),
        ("movie", "The Matrix", Some(1999), Some(603), None)
    );
    let flex_only = parse_programming(f.0.get("/api/channels/flex-only-chan/programming").unwrap());
    assert_eq!(
        flex_only,
        vec![Entry::Flex(3_600_000), Entry::Flex(1_800_000)]
    );
}

#[tokio::test]
async fn maps_the_lineup_in_order_with_flex_friend_and_missing_items() {
    let Some(db) = common::Db::new().await else {
        return;
    };
    let gary = show_row(&db, "King Gary", Some(85190)).await;
    let e1 = episode_row(&db, gary, 1, 1, Some(1650871), None, 30).await; // episode tmdb
    let e2 = episode_row(&db, gary, 1, 2, None, None, 30).await; // show tmdb + SxxExx
    let ray = show_row(&db, "Everybody Loves Raymond", None).await;
    let r1 = episode_row(&db, ray, 8, 1, None, None, 22).await; // show title + SxxExx
    let other = show_row(&db, "Something Else", None).await;
    let r2 = episode_row(&db, other, 1, 1, None, Some("357304"), 22).await; // plex ratingKey, own server
    let m = db.movie("The Matrix", &["Action"], "R", 136).await;
    sqlx::query("UPDATE titles SET tmdb_id = 603, year = 1999 WHERE id = $1")
        .bind(m)
        .execute(&db.pool)
        .await
        .unwrap();

    let opts = TunarrOptions {
        own_servers: vec!["Home Plex".into()],
        ..Default::default()
    };
    let sum = import_tunarr(&db.pool, &fixture(), &opts).await.unwrap();
    assert_eq!((sum.channels, sum.created, sum.flex), (3, 3, 3), "{sum:?}");
    assert_eq!(
        (
            sum.matched,
            sum.friend_server,
            sum.unmatched,
            sum.programmes
        ),
        (5, 2, 33, 40),
        "{sum:?}"
    );

    let chans = store::list_channels(&db.pool).await.unwrap();
    let a = chans.iter().find(|c| c.number == 701).unwrap();
    assert_eq!(
        (
            a.kind.as_str(),
            a.origin.as_str(),
            a.group_title.as_deref(),
            a.allow_friend_servers
        ),
        ("manual", "tunarr", Some("Syndicate"), false)
    );
    assert_eq!(
        a.logo, None,
        "without an art store the Tunarr address is not kept"
    );
    let lineup = tachyon_channels::model::lineup_of(&a.config);
    assert_eq!(lineup.len(), 41, "every lineup item keeps its place");
    assert_eq!(lineup[0].title_id, Some(e1));
    assert_eq!(lineup[1].title_id, Some(e2));
    assert_eq!(lineup[2].title_id, Some(r1));
    assert_eq!(lineup[3].title_id, Some(r2));
    assert_eq!(lineup[0].title, "King Gary");
    assert_eq!(lineup[0].label, "S01E01 Lee Benson");
    assert!(
        lineup[4].missing && lineup[4].title_id.is_none(),
        "Robert's Wedding is not in the library"
    );
    assert!(lineup[5].flex && lineup[5].duration_ms == 60_000);
    assert!(lineup[11].flex, "redirect keeps its length as a gap");
    assert_eq!(lineup[11].duration_ms, 1_800_000);
    assert_eq!(lineup.last().unwrap().title_id, Some(m));

    let remote = lineup.iter().find_map(|i| i.remote.clone()).unwrap();
    assert_eq!(
        (
            remote.machine_identifier.as_str(),
            remote.rating_key.as_str(),
            remote.show.as_deref(),
            remote.season,
            remote.episode
        ),
        (
            "bob-machine",
            "3092",
            Some("8 Simple Rules... for Dating My Teenage Daughter"),
            Some(2),
            Some(16)
        )
    );
    assert_eq!(a.config["startMs"], 1796753040000i64);
    let flex_only = chans.iter().find(|c| c.number == 790).unwrap();
    assert_eq!(
        tachyon_channels::model::lineup_of(&flex_only.config)
            .iter()
            .filter(|i| i.flex)
            .count(),
        2
    );

    let (report,): (Value,) =
        sqlx::query_as("SELECT report FROM vchannel_import_runs WHERE id = $1")
            .bind(sum.run_id)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    let r = report.as_array().unwrap();
    let by = |st: &str| r.iter().filter(|x| x["status"] == st).count();
    assert_eq!(
        (by("matched"), by("friend_server"), by("unmatched")),
        (5, 2, 33)
    );
    let how: Vec<&str> = r
        .iter()
        .filter(|x| x["status"] == "matched")
        .map(|x| x["by"].as_str().unwrap())
        .collect();
    assert_eq!(
        how,
        vec![
            "EpisodeTmdb",
            "ShowIds",
            "ShowEpisode",
            "PlexKey",
            "ExternalId"
        ]
    );
    assert!(r
        .iter()
        .filter(|x| x["status"] == "friend_server")
        .all(|x| x["server"] == "Bob's Plex" && x["remote"]["machineIdentifier"] == "bob-machine"));
    assert!(r
        .iter()
        .any(|x| x["note"].as_str().is_some_and(|n| n.contains("redirect"))));

    // the schedule follows Tunarr's clock: unmatched items and flex air as gaps with their length
    let now = Utc::now();
    run_once(
        &db.pool,
        now,
        &RunOptions {
            only: None,
            force_final: true,
        },
    )
    .await
    .unwrap();
    let up = upcoming(
        &db.pool,
        a.id,
        now - Duration::hours(2),
        now + Duration::hours(24),
    )
    .await;
    assert!(up.iter().any(|x| x.title_id != 0)); // gaps (missing and flex items) are not airings, but keep their time
    let total: i64 = lineup.iter().map(|i| i.duration_ms).sum();
    let anchor = 1796753040000i64;
    for x in &up {
        let rel = (x.starts_at.timestamp_millis() - anchor).rem_euclid(total);
        let mut cum = 0;
        let on_boundary = lineup.iter().any(|i| {
            let hit = cum == rel;
            cum += i.duration_ms;
            hit
        });
        assert!(
            on_boundary || x.starts_at <= now - Duration::hours(1),
            "airing at {} is not on Tunarr's grid",
            x.starts_at
        );
    }

    // friend programmes air only when the channel allows them
    store::update_channel(
        &db.pool,
        a.id,
        &store::ChannelPatch(
            serde_json::from_value(serde_json::json!({"allowFriendServers": true})).unwrap(),
        ),
    )
    .await
    .unwrap();

    // re-import updates in place and keeps the channel's settings
    let again = import_tunarr(&db.pool, &fixture(), &opts).await.unwrap();
    assert_eq!((again.created, again.updated), (0, 3));
    assert!(
        store::get_channel(&db.pool, a.id)
            .await
            .unwrap()
            .allow_friend_servers
    );
    db.finish().await;
}

/// `TUNARR_FIXTURES=/path cargo test -p tachyon-channels --test tunarr_import -- --ignored --nocapture`:
/// match rates for the full real fixture against a synthetic library.
#[tokio::test]
#[ignore]
async fn full_fixture_match_rates() {
    let Some(db) = common::Db::new().await else {
        return;
    };
    let dir =
        std::env::var("TUNARR_FIXTURES").unwrap_or_else(|_| "/home/claude/tunarr-fixtures".into());
    let chans: Value =
        serde_json::from_slice(&std::fs::read(format!("{dir}/tunchannels.json")).unwrap()).unwrap();
    let t701: Value =
        serde_json::from_slice(&std::fs::read(format!("{dir}/tun701.json")).unwrap()).unwrap();
    let id701 = chans
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["number"] == 701)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut map = HashMap::new();
    map.insert(
        "/api/channels".to_owned(),
        serde_json::json!([chans
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["number"] == 701)
            .unwrap()]),
    );
    map.insert(format!("/api/channels/{id701}/programming"), t701.clone());
    let api = FixtureTunarr(map);

    // a synthetic library: 3 of 5 shows, with episodes found by each key in turn (every other episode missing)
    let mut shows: HashMap<i64, i64> = HashMap::new();
    let (mut n_in, mut n_total) = (0, 0);
    let mut seen = std::collections::HashSet::new();
    for (i, e) in parse_programming(&t701).iter().enumerate() {
        let Entry::Prog(p) = e else { continue };
        if p.source_id.as_deref() != Some(HOME) {
            continue;
        }
        n_total += 1;
        let tm = p.show_tmdb.unwrap();
        if tm % 5 >= 3 || i % 7 == 0 {
            continue;
        }
        if !seen.insert((tm, p.season, p.episode)) {
            continue;
        }
        n_in += 1;
        let sid = match shows.get(&tm) {
            Some(s) => *s,
            None => {
                let s = show_row(
                    &db,
                    p.show.as_deref().unwrap(),
                    if tm % 2 == 0 { Some(tm) } else { None },
                )
                .await;
                shows.insert(tm, s);
                s
            }
        };
        let (tmdb, key) = match i % 3 {
            0 => (p.tmdb, None),
            1 => (None, p.rating_key.as_deref()),
            _ => (None, None),
        };
        episode_row(
            &db,
            sid,
            p.season.unwrap(),
            p.episode.unwrap(),
            tmdb,
            key,
            30,
        )
        .await;
    }
    let sum = import_tunarr(
        &db.pool,
        &api,
        &TunarrOptions {
            own_servers: vec![HOME.into()],
            ..Default::default()
        },
    )
    .await
    .unwrap();
    println!("synthetic library holds {n_in} of {n_total} own-server programmes");
    println!("full fixture: {sum:?}");
    println!(
        "match rate {:.1}% ({} of {}); friend {}; unmatched {}",
        100.0 * sum.matched as f64 / sum.programmes as f64,
        sum.matched,
        sum.programmes,
        sum.friend_server,
        sum.unmatched
    );
    db.finish().await;
}

#[tokio::test]
async fn unreachable_tunarr_fails_cleanly() {
    let Some(db) = common::Db::new().await else {
        return;
    };
    let e = import_tunarr(
        &db.pool,
        &FixtureTunarr::default(),
        &TunarrOptions::default(),
    )
    .await;
    assert!(e.is_err());
    let (ok,): (Option<bool>,) =
        sqlx::query_as("SELECT ok FROM vchannel_import_runs ORDER BY id DESC LIMIT 1")
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!(ok, Some(false));
    db.finish().await;
}
