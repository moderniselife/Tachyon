//! Account link, server list, catalog import and playback plumbing against a mock plex.tv and a mock
//! friend's server, on a real Postgres (`TACHYON_TEST_DATABASE_URL`; skipped with a note when unset).

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::json;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_catalog::*;
use tachyon_plexfriends::testkit::*;
use tachyon_plexfriends::*;

static N: AtomicU32 = AtomicU32::new(0);

struct Db {
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
}

impl Db {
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
            "tachyon_plexfriends_{}_{}",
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
        Some(Self { cat, admin, name })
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
}

fn episode(rk: u32, title: &str, show: &str, season: i32, index: i32) -> MockEpisode {
    let mut item = movie(rk, title, 2004, 0);
    item.guids.clear();
    item.part_key = format!("/library/parts/{rk}/1700000000/{title}.mkv");
    MockEpisode {
        item,
        show_key: show.into(),
        season,
        index,
    }
}

fn friend_library() -> MockLibrary {
    // 120 movies: #1 is "Heat" (which the owner has), the rest only the friend has
    let mut movies = vec![movie(1, "Heat", 1995, 949)];
    movies.extend((2..=120).map(|n| movie(n, &format!("Movie {n}"), 2000, 2000 + n as i64)));
    let mut lost = movie(500, "Lost", 2004, 0);
    lost.guids = vec!["tvdb://777".into()];
    lost.part_key.clear();
    let mut other = movie(600, "Friend Show", 2010, 0);
    other.guids = vec!["tvdb://888".into()];
    other.part_key.clear();
    MockLibrary {
        movies,
        shows: vec![lost, other],
        episodes: vec![
            episode(501, "Pilot", "500", 1, 1),
            episode(502, "Second", "500", 1, 2),
            episode(601, "Start", "600", 1, 1),
        ],
    }
}

async fn linked(db: &Db, mock: &MockPlex) -> std::sync::Arc<PlexFriends> {
    let f = PlexFriends::new(db.cat.pool().clone(), Some(mock.tv_bases()))
        .await
        .unwrap();
    assert_eq!(f.link_token(ACCOUNT_TOKEN).await.unwrap(), "joe");
    f
}

async fn seed_local(db: &Db) -> (TitleId, TitleId) {
    let c = &db.cat;
    let disk = c
        .upsert_source("disk", SourceKind::Local, &json!({"root": "/tmp/x"}))
        .await
        .unwrap();
    let movies = c
        .upsert_library("Movies", LibraryKind::Movies, &json!({}))
        .await
        .unwrap();
    let shows = c
        .upsert_library("Shows", LibraryKind::Shows, &json!({}))
        .await
        .unwrap();
    let heat = c
        .upsert_movie(&NewTitle {
            library_id: Some(movies),
            year: Some(1995),
            tmdb_id: Some(949),
            ..NewTitle::new("Heat")
        })
        .await
        .unwrap();
    let f = c
        .upsert_file(
            disk,
            "Heat.1995.1080p.mkv",
            4_000_000_000,
            None,
            None,
            &json!({"resolution": 1080}),
        )
        .await
        .unwrap();
    c.attach_file_to_title(f, heat).await.unwrap();
    let lost = c
        .upsert_show(&NewTitle {
            library_id: Some(shows),
            year: Some(2004),
            tvdb_id: Some(777),
            ..NewTitle::new("Lost")
        })
        .await
        .unwrap();
    let s1 = c.upsert_season(lost, 1, &NewTitle::new("")).await.unwrap();
    let e1 = c
        .upsert_episode(s1, 1, &NewTitle::new("Pilot"))
        .await
        .unwrap();
    let f = c
        .upsert_file(
            disk,
            "Lost.S01E01.mkv",
            1_000_000_000,
            None,
            None,
            &json!({"resolution": 1080}),
        )
        .await
        .unwrap();
    c.attach_file_to_title(f, e1).await.unwrap();
    (heat, e1)
}

#[tokio::test]
async fn the_pin_flow_links_the_account_and_lists_friends_servers() {
    let Some(db) = Db::new().await else { return };
    let mock = MockPlex::spawn(friend_library()).await;
    let f = PlexFriends::new(db.cat.pool().clone(), Some(mock.tv_bases()))
        .await
        .unwrap();
    assert!(f.account().await.unwrap().is_none());
    let (pin, url) = f.start_pin().await.unwrap();
    assert_eq!(pin.code, "ABCD");
    assert!(
        url.starts_with("https://app.plex.tv/auth#?clientID=tachyon-") && url.contains("code=ABCD")
    );
    assert_eq!(f.poll_pin(pin.id).await.unwrap(), PinState::Pending);
    mock.approve_pin();
    assert_eq!(
        f.poll_pin(pin.id).await.unwrap(),
        PinState::Linked("joe".into())
    );
    assert_eq!(f.account().await.unwrap().unwrap().token, ACCOUNT_TOKEN);
    // plex.tv was told who is asking
    let tv = mock.requests_to("/tv");
    assert!(tv.iter().all(|r| r.product.as_deref() == Some("Tachyon")
        && r.client_id.as_deref() == Some(f.identity().client_id.as_str())));

    let servers = f.servers().await.unwrap();
    assert_eq!(
        servers
            .iter()
            .map(|s| (s.name.as_str(), s.owned, s.enabled))
            .collect::<Vec<_>>(),
        [("Sam's Plex", false, false), ("My own server", true, false)]
    );
    // your own server is not a friend's
    assert!(f.set_enabled("machine-mine", true).await.is_err());
    // a wrong token is refused
    assert!(f.link_token("nope").await.is_err());
    f.unlink().await.unwrap();
    assert!(f.account().await.unwrap().is_none());
    assert!(f
        .servers()
        .await
        .unwrap()
        .iter()
        .all(|s| s.access_token.is_empty() && !s.enabled));
    db.finish().await;
}

#[tokio::test]
async fn import_pages_politely_matches_by_guid_and_marks_friend_only_titles() {
    let Some(db) = Db::new().await else { return };
    let mock = MockPlex::spawn(friend_library()).await;
    let f = linked(&db, &mock).await;
    let (heat, lost_e1) = seed_local(&db).await;

    let s = f.set_enabled(MACHINE, true).await.unwrap();
    assert_eq!(s.online, Some(true));
    let libs = f.libraries(Some(MACHINE)).await.unwrap();
    assert_eq!(
        libs.iter()
            .map(|l| (l.section_key.as_str(), l.kind.as_str()))
            .collect::<Vec<_>>(),
        [("1", "movie"), ("2", "show")]
    );
    // nothing is imported until libraries are picked
    assert_eq!(f.import_server(MACHINE).await.unwrap().items, 0);
    f.set_library_enabled(MACHINE, "1", true).await.unwrap();
    f.set_library_enabled(MACHINE, "2", true).await.unwrap();

    let stats = f.import_server(MACHINE).await.unwrap();
    assert!(stats.full);
    // 120 movies in pages of 50: three requests, not 120
    let movie_pages: Vec<_> = mock.requests_to("/friend/library/sections/1/all");
    assert_eq!(movie_pages.len(), 3, "{movie_pages:?}");
    assert!(
        movie_pages[1].query.contains("X-Plex-Container-Start=50")
            && movie_pages[1].query.contains("X-Plex-Container-Size=50")
    );
    // everything the friend's server saw said who was asking, and carried only the server's token
    let seen = mock.requests_to("/friend");
    assert!(!seen.is_empty());
    for r in &seen {
        assert_eq!(r.product.as_deref(), Some("Tachyon"), "{r:?}");
        assert_eq!(
            r.client_id.as_deref(),
            Some(f.identity().client_id.as_str())
        );
        assert_eq!(r.device.as_deref(), Some("Tachyon (Sam's Plex)"));
        assert_eq!(r.token.as_deref(), Some(SERVER_TOKEN));
        assert!(
            !r.query.contains("Token"),
            "the token must not be in a query: {r:?}"
        );
    }

    // Heat: the friend's copy is another version of your title
    let v = tachyon_catalog::versions(db.cat.pool(), &[heat.0])
        .await
        .unwrap()
        .remove(&heat.0)
        .unwrap();
    assert_eq!(v.len(), 2);
    let friend = v.iter().find(|x| x.on_friend).unwrap();
    assert_eq!(friend.friend_server.as_deref(), Some("Sam's Plex"));
    assert_eq!(friend.source, source_name(MACHINE));
    assert_eq!(friend.tier, Some(1080));
    assert_eq!(
        tachyon_catalog::pick(&v, |_| true).unwrap().source,
        "disk",
        "yours first"
    );
    // Lost S01E01 attached to your episode; S01E02 is not added to your show
    let ev = tachyon_catalog::versions(db.cat.pool(), &[lost_e1.0])
        .await
        .unwrap()
        .remove(&lost_e1.0)
        .unwrap();
    assert!(ev.iter().any(|x| x.on_friend));
    let lost_eps: i64 = sqlx::query_scalar("SELECT count(*) FROM titles WHERE kind = 'episode' AND parent_id IN (SELECT id FROM titles WHERE kind = 'season' AND parent_id = (SELECT id FROM titles WHERE name = 'Lost'))").fetch_one(db.cat.pool()).await.unwrap();
    assert_eq!(lost_eps, 1);
    // friend-only titles live in "From friends", marked as friend-only
    let lib: i64 = sqlx::query_scalar("SELECT id FROM libraries WHERE name = 'From friends'")
        .fetch_one(db.cat.pool())
        .await
        .unwrap();
    let only: i64 = sqlx::query_scalar("SELECT count(*) FROM titles WHERE library_id = $1 AND kind = 'movie' AND metadata->>'friendOnly' = 'true'").bind(lib).fetch_one(db.cat.pool()).await.unwrap();
    assert_eq!(only, 119);
    let fs: (i64, i64) = sqlx::query_as("SELECT (SELECT count(*) FROM titles WHERE name = 'Friend Show' AND library_id = $1), (SELECT count(*) FROM titles WHERE kind = 'episode' AND name = 'Start')").bind(lib).fetch_one(db.cat.pool()).await.unwrap();
    assert_eq!(fs, (1, 1));
    assert_eq!(stats.attached, 2);
    assert_eq!(stats.created, 121);
    assert_eq!(f.server(MACHINE).await.unwrap().items_imported, 122);

    // the second pass is incremental: only what changed since, no new titles
    let before = mock.requests_to("/friend/library/sections/1/all").len();
    let again = f.import_server(MACHINE).await.unwrap();
    assert!(!again.full);
    assert_eq!(
        mock.requests_to("/friend/library/sections/1/all").len() - before,
        1
    );
    let titles: i64 = sqlx::query_scalar("SELECT count(*) FROM titles WHERE kind = 'movie'")
        .fetch_one(db.cat.pool())
        .await
        .unwrap();
    assert_eq!(titles, 120);

    // a full rescan is allowed again after a day; what the friend dropped goes away
    mock.state
        .library
        .lock()
        .unwrap()
        .movies
        .retain(|m| m.rating_key != "7");
    sqlx::query("UPDATE plex_libraries SET last_full_at = now() - interval '25 hours'")
        .execute(db.cat.pool())
        .await
        .unwrap();
    let full = f.import_server(MACHINE).await.unwrap();
    assert!(full.full);
    assert_eq!(full.removed, 1);
    let gone: i64 = sqlx::query_scalar("SELECT count(*) FROM titles WHERE name = 'Movie 7'")
        .fetch_one(db.cat.pool())
        .await
        .unwrap();
    assert_eq!(gone, 0);
    assert_eq!(f.server(MACHINE).await.unwrap().items_imported, 121);
    db.finish().await;
}

#[tokio::test]
async fn the_hidden_setting_only_attaches_to_titles_you_have() {
    let Some(db) = Db::new().await else { return };
    let mock = MockPlex::spawn(friend_library()).await;
    let f = linked(&db, &mock).await;
    seed_local(&db).await;
    let mut o = f.options().await.unwrap();
    o.friend_titles = FriendTitles::Hidden;
    settings::save_options(db.cat.pool(), &o).await.unwrap();
    f.set_enabled(MACHINE, true).await.unwrap();
    f.set_library_enabled(MACHINE, "1", true).await.unwrap();
    let st = f.import_server(MACHINE).await.unwrap();
    assert_eq!((st.attached, st.created, st.skipped), (1, 0, 119));
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM libraries WHERE name = 'From friends'")
        .fetch_one(db.cat.pool())
        .await
        .unwrap();
    assert_eq!(n, 0);
    db.finish().await;
}

#[tokio::test]
async fn files_read_through_the_friend_source_and_offline_is_reported() {
    let Some(db) = Db::new().await else { return };
    let mock = MockPlex::spawn(friend_library()).await;
    let f = linked(&db, &mock).await;
    seed_local(&db).await;
    f.set_enabled(MACHINE, true).await.unwrap();
    f.set_library_enabled(MACHINE, "1", true).await.unwrap();
    f.import_server(MACHINE).await.unwrap();

    let name = source_name(MACHINE);
    let src = f.source(&name).expect("live source");
    let path: String = sqlx::query_scalar("SELECT path FROM files WHERE path LIKE '1/%'")
        .fetch_one(db.cat.pool())
        .await
        .unwrap();
    assert_eq!(path, "1/1700000000/Heat.mkv");
    let bytes = src.read(&path, 100, 16).await.unwrap();
    assert_eq!(bytes.len(), 16);
    assert_eq!(bytes[0], 100u8);
    let last = mock.requests_to("/friend/library/parts/").pop().unwrap();
    assert_eq!(last.product.as_deref(), Some("Tachyon"));
    assert_eq!(last.token.as_deref(), Some(SERVER_TOKEN));
    assert!(!f.source_down(&name));

    // the friend's server goes away: a clear error, health down, and the version sorts last
    mock.set_online(false);
    let err = f.reachable(MACHINE).await.err().expect("offline");
    assert!(
        matches!(err, FriendError::Offline(ref n, _) if n == "Sam's Plex"),
        "{err}"
    );
    assert!(err.to_string().contains("Sam's Plex is not answering"));
    let health: String = sqlx::query_scalar("SELECT health FROM sources WHERE name = $1")
        .bind(&name)
        .fetch_one(db.cat.pool())
        .await
        .unwrap();
    assert_eq!(health, "down");
    assert_eq!(f.server(MACHINE).await.unwrap().online, Some(false));
    mock.set_online(true);
    f.check_all().await;
    assert_eq!(f.server(MACHINE).await.unwrap().online, Some(true));
    assert!(f.server(MACHINE).await.unwrap().latency_ms.is_some());
    db.finish().await;
}

#[tokio::test]
async fn a_transcode_is_proxied_without_the_address_or_token_and_stopped_on_release() {
    let Some(db) = Db::new().await else { return };
    let mock = MockPlex::spawn(friend_library()).await;
    let f = linked(&db, &mock).await;
    f.set_enabled(MACHINE, true).await.unwrap();
    f.reserve(MACHINE, "play-1").await.unwrap();
    let url = f
        .start_hls(
            MACHINE,
            "1",
            "play-1",
            &TranscodeParams {
                offset_ms: 65_000,
                max_kbps: Some(3000),
                max_height: Some(720),
                direct_play: false,
                direct_stream: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(url, "/api/v1/plex-remote/hls/play-1/master.m3u8");
    // the friend was asked for an HLS transcode of the item, from the offset, with our identity
    let started = mock.state.transcodes.lock().unwrap().pop().unwrap();
    assert!(
        started.contains("path=%2Flibrary%2Fmetadata%2F1")
            && started.contains("protocol=hls")
            && started.contains("offset=65"),
        "{started}"
    );
    let start_req = mock
        .requests_to("/friend/video/:/transcode/universal/start.m3u8")
        .pop()
        .unwrap();
    assert_eq!(start_req.product.as_deref(), Some("Tachyon"));
    assert_eq!(start_req.device.as_deref(), Some("Tachyon (Sam's Plex)"));
    assert_eq!(start_req.token.as_deref(), Some(SERVER_TOKEN));

    let HlsReply::Playlist(master) = f.hls_file("play-1", "master.m3u8", None).await.unwrap()
    else {
        panic!("playlist")
    };
    assert!(
        !master.contains(SERVER_TOKEN)
            && !master.contains("127.0.0.1")
            && !master.contains("Token")
    );
    let variant = master
        .lines()
        .find(|l| l.starts_with("/api/v1/plex-remote/hls/play-1/"))
        .unwrap();
    let HlsReply::Playlist(media) = f
        .hls_file("play-1", variant.rsplit('/').next().unwrap(), None)
        .await
        .unwrap()
    else {
        panic!("playlist")
    };
    assert!(!media.contains(SERVER_TOKEN));
    let seg = media.lines().find(|l| l.starts_with("/api/v1/")).unwrap();
    let HlsReply::Passthrough(res) = f
        .hls_file("play-1", seg.rsplit('/').next().unwrap(), None)
        .await
        .unwrap()
    else {
        panic!("bytes")
    };
    assert_eq!(res.bytes().await.unwrap().len(), 1880);
    // only the transcoder's own paths can be fetched through the proxy
    let evil = tachyon_plexfriends::hls::encode_target("/library/sections");
    assert!(f.hls_file("play-1", &evil, None).await.is_err());
    assert!(f.hls_file("nope", "master.m3u8", None).await.is_err());

    assert_eq!(
        f.playing_from("play-1").await.as_deref(),
        Some("Sam's Plex")
    );
    f.release("play-1").await;
    assert_eq!(mock.state.stopped.lock().unwrap().len(), 1);
    assert!(f.playing_from("play-1").await.is_none());
    db.finish().await;
}

#[tokio::test]
async fn at_most_n_streams_to_a_server() {
    let Some(db) = Db::new().await else { return };
    let mock = MockPlex::spawn(friend_library()).await;
    let f = linked(&db, &mock).await;
    f.set_enabled(MACHINE, true).await.unwrap();
    f.reserve(MACHINE, "a").await.unwrap();
    let _lease = f.lease(MACHINE, "channel:5").await.unwrap();
    let e = f.reserve(MACHINE, "c").await.unwrap_err();
    assert!(matches!(e, FriendError::Busy(_)));
    assert!(e
        .to_string()
        .contains("Sam's Plex is already streaming to 2"));
    let mut o = f.options().await.unwrap();
    o.max_streams = 3;
    settings::save_options(db.cat.pool(), &o).await.unwrap();
    f.reserve(MACHINE, "c").await.unwrap();
    db.finish().await;
}

#[tokio::test]
async fn a_channels_remote_item_resolves_to_a_file_through_the_source() {
    let Some(db) = Db::new().await else { return };
    let mock = MockPlex::spawn(friend_library()).await;
    let f = linked(&db, &mock).await;
    // not enabled: refused
    assert!(matches!(
        f.remote_media(MACHINE, "1").await.unwrap_err(),
        FriendError::NotEnabled(_)
    ));
    f.set_enabled(MACHINE, true).await.unwrap();
    let m = f.remote_media(MACHINE, "3").await.unwrap();
    assert_eq!(m.source, source_name(MACHINE));
    assert_eq!(m.path, "3/1700000000/Movie 3.mkv");
    assert_eq!(m.server_name, "Sam's Plex");
    let b = f
        .source(&m.source)
        .unwrap()
        .read(&m.path, 0, 8)
        .await
        .unwrap();
    assert_eq!(b.len(), 8);
    db.finish().await;
}
