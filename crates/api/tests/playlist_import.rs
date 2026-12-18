//! Playlist import against a real Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a note when
//! unset or unreachable): the queue and daily limit, songs joining the playlist in order, sync.

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::{auth::Tokens, router, ApiState, MediaHooks};
use tachyon_catalog::*;
use tower::ServiceExt;

static N: AtomicU32 = AtomicU32::new(0);

struct Hooks;
impl MediaHooks for Hooks {
    fn is_ready(&self, _source: &str, _path: &str) -> bool {
        false
    }
}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: String,
}

impl T {
    async fn new() -> Option<Self> {
        let url = match std::env::var("TACHYON_TEST_DATABASE_URL") {
            Ok(u) if !u.is_empty() => u,
            _ => {
                eprintln!("SKIP: TACHYON_TEST_DATABASE_URL not set");
                return None;
            }
        };
        let opts = PgConnectOptions::from_str(&url).unwrap();
        let admin = match PgPoolOptions::new()
            .max_connections(2)
            .connect_with(opts.clone())
            .await
        {
            Ok(p) => p,
            Err(e) => {
                eprintln!("SKIP: {e}");
                return None;
            }
        };
        let name = format!(
            "tachyon_plimport_{}_{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        );
        sqlx::query(&format!("CREATE DATABASE {name}"))
            .execute(&admin)
            .await
            .unwrap();
        let pool = PgPoolOptions::new()
            .max_connections(8)
            .connect_with(opts.database(&name))
            .await
            .unwrap();
        let cat = Catalog::from_pool(pool);
        cat.migrate().await.unwrap();
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks),
        );
        let mut t = Self {
            app: Router::new().nest("/api/v1", router(state)),
            cat,
            admin,
            name,
            token: String::new(),
        };
        let (_, v) = t
            .call(
                "POST",
                "/auth/setup",
                Some(json!({"username": "joe", "password": "correct horse"})),
            )
            .await;
        t.token = v["token"].as_str().unwrap().to_owned();
        Some(t)
    }

    async fn finish(self) {
        self.cat.pool().close().await;
        let _ = sqlx::query(&format!(
            "DROP DATABASE IF EXISTS {} WITH (FORCE)",
            self.name
        ))
        .execute(&self.admin)
        .await;
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if !self.token.is_empty() {
            req = req.header("authorization", format!("Bearer {}", self.token));
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            if bytes.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice(&bytes).unwrap_or(Value::Null)
            },
        )
    }
}

use tachyon_api::playlist_import::{advance, apply_source, SrcItem, SyncMode};

struct Ids {
    user: i64,
    profile: i64,
}

async fn ids(t: &T) -> Ids {
    let pool = t.cat.pool();
    Ids {
        user: sqlx::query_scalar("SELECT id FROM users ORDER BY id LIMIT 1")
            .fetch_one(pool)
            .await
            .unwrap(),
        profile: sqlx::query_scalar("SELECT id FROM profiles ORDER BY id LIMIT 1")
            .fetch_one(pool)
            .await
            .unwrap(),
    }
}

/// An import with its (empty) playlist, as the route creates it.
async fn new_import(t: &T, who: &Ids, source_id: &str, mode: &str) -> (i64, i64) {
    let pool = t.cat.pool();
    let playlist: i64 = sqlx::query_scalar(
        "INSERT INTO music_playlists (profile_id, name) VALUES ($1, 'Imported playlist') RETURNING id",
    )
    .bind(who.profile)
    .fetch_one(pool)
    .await
    .unwrap();
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO playlist_imports (user_id, profile_id, playlist_id, source, source_id, url, sync_mode, state)
         VALUES ($1, $2, $3, 'youtube', $4, 'https://www.youtube.com/playlist?list=x', $5, 'working') RETURNING id",
    )
    .bind(who.user)
    .bind(who.profile)
    .bind(playlist)
    .bind(source_id)
    .bind(mode)
    .fetch_one(pool)
    .await
    .unwrap();
    (id, playlist)
}

fn src(n: usize) -> Vec<SrcItem> {
    (1..=n)
        .map(|i| SrcItem {
            id: format!("vid{i:05}"),
            title: format!("Band {i} - Song {i} (Official Video)"),
            channel: None,
        })
        .collect()
}

async fn counts(t: &T, import: i64) -> std::collections::BTreeMap<String, i64> {
    sqlx::query_as::<_, (String, i64)>(
        "SELECT status, count(*) FROM playlist_import_items WHERE import_id = $1 GROUP BY status",
    )
    .bind(import)
    .fetch_all(t.cat.pool())
    .await
    .unwrap()
    .into_iter()
    .collect()
}

/// Looked up on MusicBrainz, as the worker does it (no network in tests).
async fn found(t: &T, import: i64) {
    sqlx::query(
        "UPDATE playlist_import_items SET status = 'queued', mbid = 'mb-' || position WHERE import_id = $1 AND status = 'new'",
    )
    .bind(import)
    .execute(t.cat.pool())
    .await
    .unwrap();
}

/// A day goes by: what was requested stops counting against the limit.
async fn next_day(t: &T) {
    sqlx::query("UPDATE playlist_import_usage SET at = at - interval '25 hours'")
        .execute(t.cat.pool())
        .await
        .unwrap();
}

async fn library_song(t: &T, lib: i64, artist: &str, title: &str, file: i64) {
    let pool = t.cat.pool();
    let key = tachyon_media::names::match_key(artist);
    let ar: i64 = sqlx::query_scalar(
        "INSERT INTO music_artists (library_id, name, sort_name, match_key) VALUES ($1, $2, $3, $3)
         ON CONFLICT (library_id, match_key) DO UPDATE SET name = EXCLUDED.name RETURNING id",
    )
    .bind(lib)
    .bind(artist)
    .bind(&key)
    .fetch_one(pool)
    .await
    .unwrap();
    let al: i64 = sqlx::query_scalar(
        "INSERT INTO music_albums (library_id, artist_id, title, sort_title, match_key) VALUES ($1, $2, 'Album', 'album', 'album')
         ON CONFLICT (artist_id, match_key) DO UPDATE SET title = 'Album' RETURNING id",
    )
    .bind(lib)
    .bind(ar)
    .fetch_one(pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO music_tracks (file_id, library_id, album_id, artist_id, title) VALUES ($1, $2, $3, $4, $5)")
        .bind(file)
        .bind(lib)
        .bind(al)
        .bind(ar)
        .bind(title)
        .execute(pool)
        .await
        .unwrap();
}

async fn music_library(t: &T) -> i64 {
    t.cat
        .upsert_library("Music", LibraryKind::Music, &json!({}))
        .await
        .unwrap()
        .0
}

async fn playlist_files(t: &T, playlist: i64) -> Vec<i64> {
    sqlx::query_scalar(
        "SELECT file_id FROM music_playlist_items WHERE playlist_id = $1 ORDER BY position, id",
    )
    .bind(playlist)
    .fetch_all(t.cat.pool())
    .await
    .unwrap()
}

#[tokio::test]
async fn a_long_playlist_is_requested_a_day_at_a_time() {
    let Some(t) = T::new().await else { return };
    let who = ids(&t).await;
    let (id, _) = new_import(&t, &who, "PLlong0000001", "off").await;
    let (added, removed) = apply_source(t.cat.pool(), id, &src(800), SyncMode::Off)
        .await
        .unwrap();
    assert_eq!((added, removed), (800, 0));
    found(&t, id).await;
    // day 1: the default is 200
    advance(t.cat.pool(), id, Some(true)).await.unwrap();
    advance(t.cat.pool(), id, Some(true)).await.unwrap();
    let c = counts(&t, id).await;
    assert_eq!((c["requested"], c["queued"]), (200, 600), "{c:?}");
    let n: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM extra_requests WHERE kind = 'track' AND user_id = $1",
    )
    .bind(who.user)
    .fetch_one(t.cat.pool())
    .await
    .unwrap();
    assert_eq!(n, 200);
    // the first 200 in playlist order were the ones requested
    let first_queued: i32 = sqlx::query_scalar("SELECT min(position) FROM playlist_import_items WHERE import_id = $1 AND status = 'queued'")
        .bind(id)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(first_queued, 201);
    let (st, v) = t.call("GET", &format!("/music/imports/{id}"), None).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        v["progressText"],
        "0 of 800 ready, 200 requested, 600 waiting for tomorrow"
    );
    assert!(
        v["limitMessage"].as_str().unwrap().contains("next 3 days"),
        "{v}"
    );
    assert_eq!(v["limit"]["remaining"], 0);
    // days 2 to 4: the queue carries on without anyone doing anything
    for (day, queued) in [(2, 400), (3, 200), (4, 0)] {
        next_day(&t).await;
        advance(t.cat.pool(), id, Some(true)).await.unwrap();
        let c = counts(&t, id).await;
        assert_eq!(
            c.get("queued").copied().unwrap_or(0),
            queued,
            "day {day}: {c:?}"
        );
    }
    assert_eq!(counts(&t, id).await["requested"], 800);
    // deleting the import doesn't give the allowance back
    sqlx::query("DELETE FROM playlist_imports WHERE id = $1")
        .bind(id)
        .execute(t.cat.pool())
        .await
        .unwrap();
    let used: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM playlist_import_usage WHERE at > now() - interval '24 hours'",
    )
    .fetch_one(t.cat.pool())
    .await
    .unwrap();
    assert_eq!(used, 200);
    t.finish().await;
}

#[tokio::test]
async fn a_person_s_own_limit_beats_the_server_s() {
    let Some(t) = T::new().await else { return };
    let who = ids(&t).await;
    let (id, _) = new_import(&t, &who, "PLown00000001", "off").await;
    apply_source(t.cat.pool(), id, &src(700), SyncMode::Off)
        .await
        .unwrap();
    found(&t, id).await;
    // the admin raises the server's default, then sets this person's own
    let (st, v) = t
        .call(
            "PUT",
            "/admin/playlist-import",
            Some(json!({"dailyLimit": 100, "maxTracks": 3000, "syncHours": 3})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        (
            v["dailyLimit"].as_i64(),
            v["maxTracks"].as_i64(),
            v["syncHours"].as_i64()
        ),
        (Some(100), Some(3000), Some(3))
    );
    advance(t.cat.pool(), id, Some(true)).await.unwrap();
    assert_eq!(counts(&t, id).await["requested"], 100);
    let (st, _) = t
        .call(
            "PUT",
            &format!("/admin/users/{}/playlist-import-limit", who.user),
            Some(json!({"limit": 250})),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let (_, users) = t.call("GET", "/admin/users", None).await;
    assert_eq!(users["users"][0]["playlistImportLimit"], 250, "{users}");
    // 250 in all today: 150 more
    advance(t.cat.pool(), id, Some(true)).await.unwrap();
    assert_eq!(counts(&t, id).await["requested"], 250);
    let (_, v) = t.call("GET", "/music/imports", None).await;
    assert_eq!(
        (
            v["limit"]["daily"].as_i64(),
            v["limit"]["used"].as_i64(),
            v["limit"]["remaining"].as_i64()
        ),
        (Some(250), Some(250), Some(0)),
        "{v}"
    );
    // back to the server's default
    let (st, _) = t
        .call(
            "PUT",
            &format!("/admin/users/{}/playlist-import-limit", who.user),
            Some(json!({"limit": null})),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    let (_, v) = t.call("GET", "/music/imports", None).await;
    assert_eq!(v["limit"]["daily"], 100);
    t.finish().await;
}

#[tokio::test]
async fn songs_join_the_playlist_in_the_source_order_as_they_arrive() {
    let Some(t) = T::new().await else { return };
    let who = ids(&t).await;
    let lib = music_library(&t).await;
    library_song(&t, lib, "Radiohead", "Creep", 101).await;
    library_song(&t, lib, "Portishead", "Glory Box (Remastered 2009)", 103).await;
    let (id, pl) = new_import(&t, &who, "PLorder0000001", "off").await;
    let items = vec![
        SrcItem {
            id: "vid00000001".into(),
            title: "Radiohead - Creep (Official Video)".into(),
            channel: None,
        },
        SrcItem {
            id: "vid00000002".into(),
            title: "Massive Attack - Teardrop [Lyrics]".into(),
            channel: None,
        },
        SrcItem {
            id: "vid00000003".into(),
            title: "Glory Box".into(),
            channel: Some("Portishead - Topic".into()),
        },
        SrcItem {
            id: "vid00000004".into(),
            title: "[Private video]".into(),
            channel: None,
        },
    ];
    apply_source(t.cat.pool(), id, &items, SyncMode::Off)
        .await
        .unwrap();
    advance(t.cat.pool(), id, None).await.unwrap();
    // the two the library has are in; the third waits; the private video says why
    assert_eq!(playlist_files(&t, pl).await, vec![101, 103]);
    let c = counts(&t, id).await;
    assert_eq!((c["ready"], c["new"], c["not_found"]), (2, 1, 1), "{c:?}");
    let reason: String =
        sqlx::query_scalar("SELECT reason FROM playlist_import_items WHERE status = 'not_found'")
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert!(reason.contains("private or deleted"), "{reason}");
    // it is looked up, requested, then arrives: no manual step, it lands between the others
    found(&t, id).await;
    advance(t.cat.pool(), id, Some(true)).await.unwrap();
    assert_eq!(counts(&t, id).await["requested"], 1);
    library_song(&t, lib, "Massive Attack", "Teardrop", 102).await;
    advance(t.cat.pool(), id, Some(true)).await.unwrap();
    assert_eq!(playlist_files(&t, pl).await, vec![101, 102, 103]);
    let (st, d) = t.call("GET", &format!("/music/playlists/{pl}"), None).await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(d["importId"], id.to_string());
    assert_eq!(d["waiting"], 0);
    let state: String = sqlx::query_scalar("SELECT state FROM playlist_imports WHERE id = $1")
        .bind(id)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(state, "done");
    // a song the person took out of the playlist doesn't come back
    sqlx::query("DELETE FROM music_playlist_items WHERE playlist_id = $1 AND file_id = 102")
        .bind(pl)
        .execute(t.cat.pool())
        .await
        .unwrap();
    advance(t.cat.pool(), id, Some(true)).await.unwrap();
    assert_eq!(playlist_files(&t, pl).await, vec![101, 103]);
    t.finish().await;
}

#[tokio::test]
async fn syncing_adds_new_songs_and_only_in_mirror_mode_removes() {
    let Some(t) = T::new().await else { return };
    let who = ids(&t).await;
    let lib = music_library(&t).await;
    for (i, f) in [(1, 201), (2, 202), (3, 203), (4, 204)] {
        library_song(&t, lib, &format!("Band {i}"), &format!("Song {i}"), f).await;
    }
    let (id, pl) = new_import(&t, &who, "PLsync0000001", "add").await;
    apply_source(t.cat.pool(), id, &src(3), SyncMode::Add)
        .await
        .unwrap();
    advance(t.cat.pool(), id, None).await.unwrap();
    assert_eq!(playlist_files(&t, pl).await, vec![201, 202, 203]);
    // the source gains a song in the middle and loses one: "add" only adds
    let mut next = src(4);
    next.remove(1);
    let (added, removed) = apply_source(t.cat.pool(), id, &next, SyncMode::Add)
        .await
        .unwrap();
    assert_eq!((added, removed), (1, 0));
    advance(t.cat.pool(), id, None).await.unwrap();
    assert_eq!(playlist_files(&t, pl).await, vec![201, 202, 203, 204]);
    // "mirror" removes it, from the playlist only
    let (added, removed) = apply_source(t.cat.pool(), id, &next, SyncMode::Mirror)
        .await
        .unwrap();
    assert_eq!((added, removed), (0, 1));
    assert_eq!(playlist_files(&t, pl).await, vec![201, 203, 204]);
    let tracks: i64 = sqlx::query_scalar("SELECT count(*) FROM music_tracks")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(tracks, 4, "the library keeps every file");
    assert_eq!(counts(&t, id).await["ready"], 3);
    // a read that came back empty removes nothing
    let (added, removed) = apply_source(t.cat.pool(), id, &[], SyncMode::Mirror)
        .await
        .unwrap();
    assert_eq!((added, removed), (0, 0));
    assert_eq!(playlist_files(&t, pl).await, vec![201, 203, 204]);
    t.finish().await;
}

#[tokio::test]
async fn declined_and_given_up_requests_show_on_their_songs() {
    let Some(t) = T::new().await else { return };
    let who = ids(&t).await;
    let (id, _) = new_import(&t, &who, "PLdecl0000001", "off").await;
    apply_source(t.cat.pool(), id, &src(3), SyncMode::Off)
        .await
        .unwrap();
    found(&t, id).await;
    advance(t.cat.pool(), id, Some(false)).await.unwrap();
    // not auto-approved: they wait for an admin
    let r: Option<String> =
        sqlx::query_scalar("SELECT reason FROM playlist_import_items WHERE position = 1")
            .fetch_one(t.cat.pool())
            .await
            .unwrap();
    assert_eq!(r.as_deref(), Some("Waiting for an admin to approve it."));
    sqlx::query("UPDATE extra_requests SET status = 'declined' WHERE ext_id = 'mb-1'")
        .execute(t.cat.pool())
        .await
        .unwrap();
    sqlx::query("UPDATE extra_requests SET status = 'failed', attempts = 8 WHERE ext_id = 'mb-2'")
        .execute(t.cat.pool())
        .await
        .unwrap();
    advance(t.cat.pool(), id, Some(false)).await.unwrap();
    let c = counts(&t, id).await;
    assert_eq!(
        (c["declined"], c["failed"], c["requested"]),
        (1, 1, 1),
        "{c:?}"
    );
    let (_, v) = t.call("GET", &format!("/music/imports/{id}"), None).await;
    assert_eq!(v["unmatched"].as_array().unwrap().len(), 2, "{v}");
    assert_eq!(v["progress"]["notFound"], 2);
    // removing the import keeps the playlist
    let (st, _) = t
        .call("DELETE", &format!("/music/imports/{id}"), None)
        .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, _) = t
        .call(
            "PUT",
            &format!("/music/imports/{id}"),
            Some(json!({"syncMode": "add"})),
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    t.finish().await;
}

#[tokio::test]
async fn the_sync_choice_can_be_changed() {
    let Some(t) = T::new().await else { return };
    let who = ids(&t).await;
    let (id, _) = new_import(&t, &who, "PLmode0000001", "off").await;
    let (st, v) = t
        .call(
            "PUT",
            &format!("/music/imports/{id}"),
            Some(json!({"syncMode": "mirror"})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["syncMode"], "mirror");
    let (st, _) = t
        .call(
            "PUT",
            &format!("/music/imports/{id}"),
            Some(json!({"syncMode": "bogus"})),
        )
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (_, l) = t.call("GET", "/music/imports", None).await;
    assert_eq!(l["imports"].as_array().unwrap().len(), 1, "{l}");
    t.finish().await;
}
