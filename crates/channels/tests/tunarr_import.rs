mod common;

use std::collections::HashMap;

use chrono::{Duration, Utc};
use serde_json::Value;
use tachyon_channels::import_tunarr::*;
use tachyon_channels::{store, upcoming, run_once, RunOptions};

fn fixture() -> FixtureTunarr {
    let v: HashMap<String, Value> = serde_json::from_str(include_str!("fixtures/tunarr.json")).unwrap();
    FixtureTunarr(v)
}

#[tokio::test]
async fn parses_both_programming_shapes() {
    let f = fixture();
    let a = parse_programming(f.0.get("/api/channels/chan-a/programming").unwrap());
    assert_eq!(a.len(), 9);
    assert!(matches!(a[2], Entry::Flex(60000)));
    assert!(matches!(a[7], Entry::Redirect(_)));
    let Entry::Prog(p) = &a[0] else { panic!() };
    assert_eq!((p.kind.as_str(), p.show.as_deref(), p.season, p.episode, p.rating_key.as_deref()), ("episode", Some("Frasier"), Some(1), Some(1), Some("pk-Frasier-1")));
    let Entry::Prog(m) = &a[3] else { panic!() };
    assert_eq!((m.kind.as_str(), m.year, m.tmdb, m.imdb.as_deref()), ("movie", Some(1999), Some(603), Some("tt0133093")));
    let b = parse_programming(f.0.get("/api/channels/chan-b/programming").unwrap());
    let Entry::Prog(o) = &b[0] else { panic!() };
    assert_eq!((o.show.as_deref(), o.season, o.episode, o.rating_key.as_deref()), (Some("Friends"), Some(1), Some(1), Some("pk-Friends-1")));
}

#[tokio::test]
async fn maps_channels_and_reports_friend_server_and_unmatched() {
    let Some(db) = common::Db::new().await else { return };
    let (_, frasier) = db.show("Frasier", &["Comedy"], "TV-PG", 5, 22).await;
    let (_, friends) = db.show("Friends", &["Comedy"], "TV-PG", 5, 22).await;
    let m = db.movie("Tmdb Movie", &["Action"], "R", 95).await;
    sqlx::query("UPDATE titles SET tmdb_id = 603, year = 1999 WHERE id = $1").bind(m).execute(&db.pool).await.unwrap();
    let plain = db.movie("Plain Movie", &["Comedy"], "PG", 100).await;

    let sum = import_tunarr(&db.pool, &fixture(), &TunarrOptions { base_url: String::new(), own_servers: vec!["Own Server".into()], allow_friend_servers: false }).await.unwrap();
    assert_eq!(sum.channels, 3);
    assert_eq!(sum.created, 3);
    // matched: p1 (plexKey), p2 (SxxExx; key unknown), p3 (tmdb), p4 (show norm "The Frasier"+SxxExx), p7 (title+year), friends 1 (plexKey), friends 4 (SxxExx)
    assert_eq!(sum.matched, 7, "{sum:?}");
    // friend: p5 (its ratingKey collides with ours, but the names differ) and chan-c's pilot
    assert_eq!(sum.friend_server, 2);
    // unmatched: p6 (own server, not in the library) + redirect + filler "Unknown Bumper"
    assert_eq!(sum.unmatched, 3, "{sum:?}");

    let chans = store::list_channels(&db.pool).await.unwrap();
    let a = chans.iter().find(|c| c.number == 5).unwrap();
    assert_eq!((a.kind.as_str(), a.origin.as_str(), a.logo.as_deref(), a.group_title.as_deref(), a.allow_friend_servers), ("manual", "tunarr", Some("http://tunarr/logo/a.png"), Some("Tunarr"), false));
    let lineup = tachyon_channels::model::lineup_of(&a.config);
    assert_eq!(lineup.len(), 6, "matched and friend items, not the redirect or unmatched ones");
    assert_eq!(lineup[0].title_id, Some(frasier[0]));
    assert_eq!(lineup[1].title_id, Some(frasier[1]));
    assert_eq!(lineup[2].title_id, Some(m));
    assert_eq!(lineup[3].title_id, Some(frasier[2]));
    let remote = lineup[4].remote.clone().unwrap();
    assert_eq!((remote.machine_identifier.as_str(), remote.rating_key.as_str(), remote.show.as_deref(), remote.season, remote.episode, remote.duration_ms, remote.rating.as_deref()), ("bob-machine", "pk-Frasier-1", Some("Bobs Show"), Some(1), Some(1), 1_800_000, Some("TV-14")));
    assert!(lineup[4].title_id.is_none());
    assert_eq!(lineup[5].title_id, Some(plain), "movie by title and year");
    // local durations win over Tunarr's
    assert_eq!(lineup[0].duration_ms, 22 * 60_000);
    let b = chans.iter().find(|c| c.number == 6).unwrap();
    let bl = tachyon_channels::model::lineup_of(&b.config);
    assert_eq!(bl.iter().filter_map(|i| i.title_id).collect::<Vec<_>>(), vec![friends[0], friends[3]]);

    // the report lists friend-server items apart from unmatched ones
    let (report,): (Value,) = sqlx::query_as("SELECT report FROM vchannel_import_runs WHERE id = $1").bind(sum.run_id).fetch_one(&db.pool).await.unwrap();
    let r = report.as_array().unwrap();
    let friend: Vec<_> = r.iter().filter(|x| x["status"] == "friend_server").collect();
    let unmatched: Vec<_> = r.iter().filter(|x| x["status"] == "unmatched").collect();
    assert_eq!(friend.len(), 2);
    assert_eq!(unmatched.len(), 3);
    assert!(friend.iter().all(|x| x["server"] == "Bob's Plex" && x["remote"]["machineIdentifier"] == "bob-machine"));
    assert!(unmatched.iter().any(|x| x["title"] == "Gone"));
    assert!(unmatched.iter().any(|x| x["note"].as_str().unwrap().contains("redirect")));

    let (lists,): (i64,) = sqlx::query_as("SELECT count(*) FROM vchannel_filler_items").fetch_one(&db.pool).await.unwrap();
    assert_eq!(lists, 1);

    // friend programmes are only scheduled when the channel allows them
    let now = Utc::now();
    run_once(&db.pool, now, &RunOptions { only: None, force_final: true }).await.unwrap();
    let up = upcoming(&db.pool, a.id, now, now + Duration::hours(6)).await;
    assert!(!up.is_empty() && up.iter().all(|x| x.remote.is_none()));
    store::update_channel(&db.pool, a.id, &store::ChannelPatch(serde_json::from_value(serde_json::json!({"allowFriendServers": true})).unwrap())).await.unwrap();
    sqlx::query("DELETE FROM vchannel_days").execute(&db.pool).await.unwrap();
    run_once(&db.pool, now, &RunOptions { only: None, force_final: true }).await.unwrap();
    let up = upcoming(&db.pool, a.id, now, now + Duration::hours(12)).await;
    assert!(up.iter().any(|x| x.remote.as_ref().is_some_and(|r| r.machine_identifier == "bob-machine" && r.rating_key == "pk-Frasier-1")));

    // re-import updates in place and does not duplicate
    let again = import_tunarr(&db.pool, &fixture(), &TunarrOptions { own_servers: vec!["Own Server".into()], ..Default::default() }).await.unwrap();
    assert_eq!((again.created, again.updated), (0, 3));
    let a2 = store::get_channel(&db.pool, a.id).await.unwrap();
    assert!(a2.allow_friend_servers, "re-import keeps the channel's own settings");
    db.finish().await;
}

#[tokio::test]
async fn unreachable_tunarr_fails_cleanly() {
    let Some(db) = common::Db::new().await else { return };
    let e = import_tunarr(&db.pool, &FixtureTunarr::default(), &TunarrOptions::default()).await;
    assert!(e.is_err());
    let (ok,): (Option<bool>,) = sqlx::query_as("SELECT ok FROM vchannel_import_runs ORDER BY id DESC LIMIT 1").fetch_one(&db.pool).await.unwrap();
    assert_eq!(ok, Some(false));
    db.finish().await;
}
