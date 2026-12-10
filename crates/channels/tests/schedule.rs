mod common;

use chrono::{Duration, Utc};
use serde_json::json;
use tachyon_channels::*;

async fn seed(db: &common::Db) {
    for (i, n) in ["Frasier", "Friends", "Seinfeld", "Cheers", "Scrubs"]
        .iter()
        .enumerate()
    {
        db.show(n, &["Comedy"], "TV-PG", 40, 22).await;
        let _ = i;
    }
    db.show("Bluey", &["Animation", "Kids"], "TV-Y", 30, 8)
        .await;
}

fn template() -> serde_json::Value {
    json!({
        "fallback": "sitcom",
        "pools": { "sitcom": { "kinds": ["sitcom"] }, "kids": { "kinds": ["kids"], "max_rating": "PG" }, "missing": { "kinds": ["anime"] } },
        "daily": [ { "at": "05:00", "pool": "kids", "block": [2, 3] }, { "at": "09:00", "pool": "sitcom", "block": [2, 3] }, { "at": "18:00", "pool": "sitcom", "block": [2, 2], "strip": true } ]
    })
}

async fn settings_fixed(db: &common::Db) {
    store::save_settings(
        &db.pool,
        &model::Settings {
            timezone: "+10:00".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn plans_three_days_and_serves_programme_at_and_upcoming() {
    let Some(db) = common::Db::new().await else {
        return;
    };
    seed(&db).await;
    settings_fixed(&db).await;
    let ch = store::create_channel(&db.pool, serde_json::from_value(json!({"number": 701, "name": "Laugh", "classification": "fta", "template": template()})).unwrap()).await.unwrap();
    let none = store::create_channel(&db.pool, serde_json::from_value(json!({"number": 702, "name": "Anime", "template": {"daily": [{"at": "05:00", "pool": "missing"}], "pools": {"missing": {"kinds": ["anime"]}}}})).unwrap()).await.unwrap();
    let now = Utc::now();
    let rep = run_once(
        &db.pool,
        now,
        &RunOptions {
            only: None,
            force_final: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(rep.channels_planned, 1);
    assert!(rep.days_planned >= 3);
    assert!(!rep.provisional);
    assert!(store::get_channel(&db.pool, ch.id).await.unwrap().active);
    assert!(
        !store::get_channel(&db.pool, none.id).await.unwrap().active,
        "no content, no channel"
    );

    let a = programme_at(&db.pool, ch.id, now)
        .await
        .expect("something is airing now");
    assert!(a.title_id > 0 && a.file_id.is_none() && a.remote.is_none());
    assert!(a.starts_at <= now && a.ends_at > now);
    assert!(a.offset_ms >= 0 && a.offset_ms <= (a.ends_at - a.starts_at).num_milliseconds());
    let up = upcoming(&db.pool, ch.id, now, now + Duration::hours(6)).await;
    assert!(up.len() >= 5);
    assert!(up
        .windows(2)
        .all(|w| w[0].ends_at <= w[1].starts_at + Duration::milliseconds(1)));
    assert!(programme_at(&db.pool, ch.id, now + Duration::days(30))
        .await
        .is_none());
    let g = guide(&db.pool, ch.id, now, now + Duration::hours(3))
        .await
        .unwrap();
    assert!(g.iter().all(|e| !e.title.is_empty()));
    db.finish().await;
}

#[tokio::test]
async fn guide_is_stable_and_provisional_days_rebuild_when_the_library_changes() {
    let Some(db) = common::Db::new().await else {
        return;
    };
    seed(&db).await;
    settings_fixed(&db).await;
    let ch = store::create_channel(
        &db.pool,
        serde_json::from_value(json!({"number": 701, "name": "Laugh", "template": template()}))
            .unwrap(),
    )
    .await
    .unwrap();
    let now = Utc::now();
    run_once(&db.pool, now, &RunOptions::default())
        .await
        .unwrap();
    let snap = |db: &common::Db| {
        let pool = db.pool.clone();
        async move {
            sqlx::query_as::<_, (chrono::NaiveDate, i32, Option<i64>, bool)>("SELECT day, seq, title_id, provisional FROM vchannel_schedule WHERE channel_id = $1 ORDER BY day, seq").bind(ch.id).fetch_all(&pool).await.unwrap()
        }
    };
    let first = snap(&db).await;
    let settings = store::load_settings(&db.pool).await;
    let today = settings
        .zone()
        .broadcast_day(now, settings.day_start_time());
    let today_rows = |v: &Vec<(chrono::NaiveDate, i32, Option<i64>, bool)>| {
        v.iter()
            .filter(|r| r.0 == today)
            .cloned()
            .collect::<Vec<_>>()
    };
    // the first sighting of a library may be mid-scan: today is final, later days provisional
    assert!(today_rows(&first).iter().all(|r| !r.3));
    assert!(first.iter().filter(|r| r.0 > today).all(|r| r.3));

    let rep = run_once(
        &db.pool,
        now + Duration::minutes(31),
        &RunOptions::default(),
    )
    .await
    .unwrap();
    assert!(rep.provisional);
    assert_eq!(
        today_rows(&first),
        today_rows(&snap(&db).await),
        "today's schedule never changes"
    );

    // the library grows: future days are rebuilt (still provisional)
    db.show("Community", &["Comedy"], "TV-PG", 40, 22).await;
    let rep = run_once(
        &db.pool,
        now + Duration::minutes(62),
        &RunOptions::default(),
    )
    .await
    .unwrap();
    assert!(rep.provisional);
    let after = snap(&db).await;
    assert_eq!(today_rows(&first), today_rows(&after));
    assert!(after.iter().filter(|r| r.0 > today).all(|r| r.3));

    // quiet for an hour: the provisional days are finalised
    let rep = run_once(
        &db.pool,
        now + Duration::minutes(130),
        &RunOptions::default(),
    )
    .await
    .unwrap();
    assert!(!rep.provisional);
    let (days_prov,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM vchannel_days WHERE channel_id = $1 AND provisional")
            .bind(ch.id)
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!(days_prov, 0);
    let settled = snap(&db).await;
    assert_eq!(today_rows(&first), today_rows(&settled));

    // from then on the guide never moves, even when the library grows
    db.show("Parks", &["Comedy"], "TV-PG", 40, 22).await;
    run_once(
        &db.pool,
        now + Duration::minutes(160),
        &RunOptions::default(),
    )
    .await
    .unwrap();
    assert_eq!(settled, snap(&db).await, "final days are not rebuilt");
    db.finish().await;
}

#[tokio::test]
async fn replan_drops_future_days_and_keeps_today() {
    let Some(db) = common::Db::new().await else {
        return;
    };
    seed(&db).await;
    settings_fixed(&db).await;
    let ch = store::create_channel(
        &db.pool,
        serde_json::from_value(json!({"number": 701, "name": "Laugh", "template": template()}))
            .unwrap(),
    )
    .await
    .unwrap();
    let now = Utc::now();
    run_once(&db.pool, now, &RunOptions::default())
        .await
        .unwrap();
    let before: Vec<(i64,)> =
        sqlx::query_as("SELECT id FROM vchannel_schedule WHERE channel_id = $1 ORDER BY starts_at")
            .bind(ch.id)
            .fetch_all(&db.pool)
            .await
            .unwrap();
    // edit the template then replan
    let mut t = template();
    t["daily"] = json!([{ "at": "05:00", "pool": "kids", "block": [1, 1] }]);
    store::update_channel(
        &db.pool,
        ch.id,
        &store::ChannelPatch(serde_json::from_value(json!({"template": t})).unwrap()),
    )
    .await
    .unwrap();
    replan(&db.pool, None, now).await.unwrap();
    let after: Vec<(i64,)> =
        sqlx::query_as("SELECT id FROM vchannel_schedule WHERE channel_id = $1 ORDER BY starts_at")
            .bind(ch.id)
            .fetch_all(&db.pool)
            .await
            .unwrap();
    assert!(!after.is_empty());
    assert_ne!(before, after);
    // today's rows keep their ids
    assert!(before.iter().take(5).all(|b| after.contains(b)));
    db.finish().await;
}

#[tokio::test]
async fn manual_channel_keeps_friend_server_programmes_only_when_allowed() {
    let Some(db) = common::Db::new().await else {
        return;
    };
    let (_, eps) = db.show("Local Show", &["Comedy"], "TV-PG", 3, 22).await;
    settings_fixed(&db).await;
    let lineup = json!([
        {"titleId": eps[0], "durationMs": 22*60000, "title": "Local Show", "label": "S01E01 Ep 1"},
        {"remote": {"machineIdentifier": "friend1", "ratingKey": "555", "title": "Pilot", "show": "Friend Show", "season": 1, "episode": 1, "durationMs": 30*60000, "rating": "TV-14"}, "durationMs": 30*60000, "title": "Friend Show", "label": "S01E01 Pilot"},
    ]);
    let ch = store::create_channel(&db.pool, serde_json::from_value(json!({"number": 900, "name": "Imported", "kind": "manual", "config": {"lineup": lineup}})).unwrap()).await.unwrap();
    let now = Utc::now();
    run_once(&db.pool, now, &RunOptions::default())
        .await
        .unwrap();
    let up = upcoming(&db.pool, ch.id, now, now + Duration::hours(3)).await;
    assert!(
        !up.is_empty()
            && up
                .iter()
                .all(|a| a.remote.is_none() && a.title_id == eps[0])
    );

    store::update_channel(
        &db.pool,
        ch.id,
        &store::ChannelPatch(serde_json::from_value(json!({"allowFriendServers": true})).unwrap()),
    )
    .await
    .unwrap();
    replan(&db.pool, None, now).await.unwrap();
    sqlx::query("DELETE FROM vchannel_days WHERE channel_id = $1")
        .bind(ch.id)
        .execute(&db.pool)
        .await
        .unwrap();
    run_once(&db.pool, now, &RunOptions::default())
        .await
        .unwrap();
    let up = upcoming(&db.pool, ch.id, now, now + Duration::hours(3)).await;
    let r = up
        .iter()
        .find_map(|a| a.remote.clone())
        .expect("friend programme is scheduled");
    assert_eq!(r.machine_identifier, "friend1");
    assert_eq!(r.rating_key, "555");
    assert!(up
        .iter()
        .any(|a| a.remote.as_ref().is_some_and(|r| r.rating_key == "555") && a.title_id == 0));
    db.finish().await;
}

#[tokio::test]
async fn channel_crud_validates() {
    let Some(db) = common::Db::new().await else {
        return;
    };
    let mk =
        |v: serde_json::Value| store::create_channel(&db.pool, serde_json::from_value(v).unwrap());
    assert!(mk(json!({"number": 0, "name": "x"})).await.is_err());
    assert!(mk(json!({"number": 5, "name": "x", "kind": "weird"}))
        .await
        .is_err());
    assert!(mk(json!({"number": 5, "name": "x", "kind": "single-show"}))
        .await
        .is_err());
    let c = mk(
        json!({"number": 5, "name": "Solo", "kind": "single-show", "config": {"show": "Frasier"}}),
    )
    .await
    .unwrap();
    assert_eq!(c.classification, "none");
    assert!(matches!(
        mk(json!({"number": 5, "name": "dup"})).await,
        Err(store::ChannelError::Conflict(_))
    ));
    let u = store::update_channel(
        &db.pool,
        c.id,
        &store::ChannelPatch(
            serde_json::from_value(json!({"name": "Solo 2", "logo": "http://x/y.png"})).unwrap(),
        ),
    )
    .await
    .unwrap();
    assert_eq!(
        (u.name.as_str(), u.logo.as_deref()),
        ("Solo 2", Some("http://x/y.png"))
    );
    store::delete_channel(&db.pool, c.id).await.unwrap();
    assert!(matches!(
        store::get_channel(&db.pool, c.id).await,
        Err(store::ChannelError::NotFound)
    ));
    db.finish().await;
}
