//! End-to-end tests of the Jellyfin routes against a real Postgres (`TACHYON_TEST_DATABASE_URL`,
//! skipped with a note when unset or unreachable), driven through `case_insensitive(router)`
//! exactly as the server mounts it.

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::extract::Path as AxPath;
use axum::http::{header, HeaderMap, Request, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::auth::{hash_password, Tokens};
use tachyon_api::MediaHooks;
use tachyon_catalog::*;
use tachyon_jellyfin_server::error::JfError;
use tachyon_jellyfin_server::{case_insensitive, ids, router, CaseInsensitive, JfState};
use tachyon_metadata::ArtStore;
use tower::ServiceExt;

static N: AtomicU32 = AtomicU32::new(0);
const PASSWORD: &str = "correct horse";

struct Hooks;
/// Whether the source named `livedown` is down right now (its circuit breaker, as far as the
/// hooks know; the stored health in the catalog lags by up to a minute).
static LIVE_DOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
impl MediaHooks for Hooks {
    fn is_ready(&self, _source: &str, _path: &str) -> bool {
        false
    }
    fn source_down(&self, name: &str) -> bool {
        name == "livedown" && LIVE_DOWN.load(Ordering::SeqCst)
    }
}

/// Stands in for the server's `/stream/{source}/{path}`: 1000 patterned bytes with real Range semantics.
async fn fake_stream(
    AxPath((source, path)): AxPath<(String, String)>,
    headers: HeaderMap,
) -> Response {
    assert_eq!(
        source, "webdav",
        "source name reaches the stream handler decoded"
    );
    assert!(path.contains(".mkv") || path.contains(".mp4"), "{path}");
    let body: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
    let size = body.len() as u64;
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("bytes="));
    let (status, start, end) = match range {
        Some(r) => {
            let (a, b) = r.split_once('-').unwrap();
            let (s, e) = if a.is_empty() {
                (size - b.parse::<u64>().unwrap(), size - 1)
            } else {
                (
                    a.parse::<u64>().unwrap(),
                    if b.is_empty() {
                        size - 1
                    } else {
                        b.parse::<u64>().unwrap().min(size - 1)
                    },
                )
            };
            if s >= size || s > e {
                return (
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    [(header::CONTENT_RANGE, format!("bytes */{size}"))],
                )
                    .into_response();
            }
            (StatusCode::PARTIAL_CONTENT, s, e)
        }
        None => (StatusCode::OK, 0, size - 1),
    };
    let mut res = Response::builder()
        .status(status)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(
            header::CONTENT_TYPE,
            if path.ends_with(".mkv") {
                "video/x-matroska"
            } else {
                "video/mp4"
            },
        )
        .header(header::CONTENT_LENGTH, end - start + 1);
    if status == StatusCode::PARTIAL_CONTENT {
        res = res.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
    }
    res.body(Body::from(body[start as usize..=end as usize].to_vec()))
        .unwrap()
}

struct Seed {
    shows_lib: i64,
    movies_lib: i64,
    show: i64,
    seasons: Vec<i64>,
    /// `episodes[season][episode]`
    episodes: Vec<Vec<i64>>,
    movie: i64,
    ghost: i64,
}

struct T {
    app: CaseInsensitive,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: Option<String>,
    art: ArtStore,
    state: JfState,
    _art_dir: tempfile::TempDir,
}

struct Res {
    status: StatusCode,
    headers: HeaderMap,
    bytes: Vec<u8>,
}

impl Res {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes)
            .unwrap_or_else(|e| panic!("not json ({e}): {}", String::from_utf8_lossy(&self.bytes)))
    }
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
            "tachyon_jf_{}_{}",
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
        let art_dir = tempfile::tempdir().unwrap();
        let art = ArtStore::new(art_dir.path()).unwrap();
        let state = JfState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks),
            ids::server_id(b"test-key"),
            "tachyon".into(),
        )
        .with_art(art.clone())
        .with_stream(Router::new().route("/stream/:source/*path", get(fake_stream)));
        let app = case_insensitive(
            Router::new()
                .merge(router(state.clone()))
                .fallback(|| async { JfError::not_found("no such route") }),
        );
        Some(Self {
            app,
            cat,
            admin,
            name,
            token: None,
            art,
            state,
            _art_dir: art_dir,
        })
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

    async fn send(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> Res {
        let mut req = Request::builder().method(method).uri(path);
        for (k, v) in headers {
            req = req.header(*k, *v);
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = self.app.clone().oneshot(req).await.unwrap();
        let (parts, body) = res.into_parts();
        Res {
            status: parts.status,
            headers: parts.headers,
            bytes: body.collect().await.unwrap().to_bytes().to_vec(),
        }
    }

    /// A request carrying the session token in the `MediaBrowser` header.
    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> Res {
        let auth = match &self.token {
            Some(t) => format!(
                r#"MediaBrowser Client="Test", Device="Rig", DeviceId="D1", Version="1.0", Token="{t}""#
            ),
            None => r#"MediaBrowser Client="Test", Device="Rig", DeviceId="D1", Version="1.0""#
                .to_owned(),
        };
        self.send(method, path, &[("authorization", &auth)], body)
            .await
    }

    async fn get(&self, path: &str) -> Value {
        let r = self.call("GET", path, None).await;
        assert_eq!(
            r.status,
            StatusCode::OK,
            "GET {path}: {}",
            String::from_utf8_lossy(&r.bytes)
        );
        r.json()
    }

    async fn login(&mut self) -> Value {
        let r = self
            .call(
                "POST",
                "/Users/AuthenticateByName",
                Some(json!({"Username": "joe", "Pw": PASSWORD})),
            )
            .await;
        assert_eq!(
            r.status,
            StatusCode::OK,
            "{}",
            String::from_utf8_lossy(&r.bytes)
        );
        let v = r.json();
        self.token = Some(v["AccessToken"].as_str().unwrap().to_owned());
        v
    }

    async fn user(&self) {
        let id = self
            .cat
            .create_user(
                "joe",
                &hash_password(PASSWORD).unwrap(),
                &json!({"admin": true}),
            )
            .await
            .unwrap();
        self.cat.upsert_profile(id, "joe").await.unwrap();
    }

    /// A show with 2 seasons x 3 episodes, a movie with a file (and streams), and a movie without.
    async fn seed(&self) -> Seed {
        let c = &self.cat;
        let src = c
            .upsert_source("webdav", SourceKind::Http, &json!({}))
            .await
            .unwrap();
        let shows = c
            .upsert_library("Shows", LibraryKind::Shows, &json!({}))
            .await
            .unwrap();
        let movies = c
            .upsert_library("Movies", LibraryKind::Movies, &json!({}))
            .await
            .unwrap();
        let show = c
            .upsert_show(&NewTitle {
                library_id: Some(shows),
                year: Some(2005),
                overview: Some("Paper company.".into()),
                metadata: Some(json!({"status": "Ended", "genres": ["Comedy"]})),
                ..NewTitle::new("The Office")
            })
            .await
            .unwrap();
        let (mut seasons, mut episodes) = (vec![], vec![]);
        for s in 1..=2 {
            let season = c
                .upsert_season(show, s, &NewTitle::new(format!("Season {s}")))
                .await
                .unwrap();
            seasons.push(season.0);
            let mut eps = vec![];
            for e in 1..=3 {
                let ep = c
                    .upsert_episode(season, e, &NewTitle::new(format!("Episode {s}.{e}")))
                    .await
                    .unwrap();
                eps.push(ep.0);
                let path = format!("shows/The Office/Season {s}/The.Office.S0{s}E0{e}.mkv");
                let f = c
                    .upsert_file(src, &path, 1_000_000 * e as i64, None, None, &json!({}))
                    .await
                    .unwrap();
                c.attach_file_to_title(f, ep).await.unwrap();
                sqlx::query("UPDATE files SET duration_ms = 1320000 WHERE id = $1")
                    .bind(f.0)
                    .execute(c.pool())
                    .await
                    .unwrap();
            }
            episodes.push(eps);
        }
        let movie = c
            .upsert_movie(&NewTitle {
                library_id: Some(movies),
                year: Some(1999),
                overview: Some("Neo.".into()),
                metadata: Some(json!({"genres": ["Action"], "rating": 8.2})),
                ..NewTitle::new("The Matrix")
            })
            .await
            .unwrap();
        let f = c
            .upsert_file(
                src,
                "movies/The Matrix (1999).mp4",
                // a believable size for 2h16 of 1080p (about 1.5 Mbit/s): a few MB would look
                // truncated to the suspect-copy check
                1_500_000_000,
                None,
                None,
                &json!({}),
            )
            .await
            .unwrap();
        c.attach_file_to_title(f, movie).await.unwrap();
        sqlx::query("UPDATE files SET duration_ms = 8160000, container = 'mp4' WHERE id = $1")
            .bind(f.0)
            .execute(c.pool())
            .await
            .unwrap();
        for (idx, kind, codec, lang, ch, h, def) in [
            (0, "video", "h264", None, None, Some(1080), true),
            (1, "audio", "ac3", Some("eng"), Some(6), None, true),
            (2, "subtitle", "subrip", Some("eng"), None, None, false),
        ] {
            sqlx::query("INSERT INTO streams (file_id, idx, kind, codec, language, channels, width, height, is_default) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)")
                .bind(f.0).bind(idx).bind(kind).bind(codec).bind(lang).bind(ch).bind(h.map(|h: i32| h * 16 / 9)).bind(h).bind(def)
                .execute(c.pool()).await.unwrap();
        }
        let ghost = c
            .upsert_movie(&NewTitle {
                library_id: Some(movies),
                ..NewTitle::new("Ghost Film")
            })
            .await
            .unwrap();
        Seed {
            shows_lib: shows.0,
            movies_lib: movies.0,
            show: show.0,
            seasons,
            episodes,
            movie: movie.0,
            ghost: ghost.0,
        }
    }
}

macro_rules! t {
    () => {
        match T::new().await {
            Some(t) => t,
            None => return,
        }
    };
}

fn g(id: i64) -> String {
    ids::title(id).to_string()
}

fn names(v: &Value) -> Vec<String> {
    v["Items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["Name"].as_str().unwrap().to_owned())
        .collect()
}

fn assert_keys(v: &Value, keys: &[&str], what: &str) {
    for k in keys {
        assert!(
            v.get(*k).is_some_and(|x| !x.is_null()),
            "{what}: missing or null `{k}` in {v}"
        );
    }
}

/// Jellyfin writes with WhenWritingNull: an explicit `null` anywhere is a bug.
fn assert_no_nulls(v: &Value, path: &str) {
    match v {
        Value::Null => panic!("null at {path}"),
        Value::Object(m) => m
            .iter()
            .for_each(|(k, v)| assert_no_nulls(v, &format!("{path}.{k}"))),
        Value::Array(a) => a
            .iter()
            .enumerate()
            .for_each(|(i, v)| assert_no_nulls(v, &format!("{path}[{i}]"))),
        _ => {}
    }
}

fn assert_date(s: &str) {
    assert!(
        s.len() == 28 && s.ends_with('Z') && s.as_bytes()[10] == b'T' && s.as_bytes()[19] == b'.',
        "bad date {s}"
    );
}

const POLICY_KEYS: &[&str] = &[
    "IsAdministrator",
    "IsHidden",
    "EnableCollectionManagement",
    "EnableSubtitleManagement",
    "EnableLyricManagement",
    "IsDisabled",
    "EnableUserPreferenceAccess",
    "EnableRemoteControlOfOtherUsers",
    "EnableSharedDeviceControl",
    "EnableRemoteAccess",
    "EnableLiveTvManagement",
    "EnableLiveTvAccess",
    "EnableMediaPlayback",
    "EnableAudioPlaybackTranscoding",
    "EnableVideoPlaybackTranscoding",
    "EnablePlaybackRemuxing",
    "ForceRemoteSourceTranscoding",
    "EnableContentDeletion",
    "EnableContentDownloading",
    "EnableSyncTranscoding",
    "EnableMediaConversion",
    "EnableAllDevices",
    "EnableAllChannels",
    "EnableAllFolders",
    "InvalidLoginAttemptCount",
    "LoginAttemptsBeforeLockout",
    "MaxActiveSessions",
    "EnablePublicSharing",
    "RemoteClientBitrateLimit",
    "AuthenticationProviderId",
    "PasswordResetProviderId",
    "SyncPlayAccess",
];
const CONFIG_KEYS: &[&str] = &[
    "PlayDefaultAudioTrack",
    "DisplayMissingEpisodes",
    "GroupedFolders",
    "SubtitleMode",
    "DisplayCollectionsView",
    "EnableLocalPassword",
    "OrderedViews",
    "LatestItemsExcludes",
    "MyMediaExcludes",
    "HidePlayedInLatest",
    "RememberAudioSelections",
    "RememberSubtitleSelections",
    "EnableNextEpisodeAutoPlay",
];
const USER_DATA_KEYS: &[&str] = &[
    "PlaybackPositionTicks",
    "PlayCount",
    "IsFavorite",
    "Played",
    "Key",
    "ItemId",
];

fn assert_item(v: &Value) {
    assert_keys(v, &["Id", "Type", "Name", "ServerId", "UserData"], "item");
    assert_keys(&v["UserData"], USER_DATA_KEYS, "UserData");
    assert_eq!(v["Id"].as_str().unwrap().len(), 32);
    assert_date(v["DateCreated"].as_str().unwrap());
    assert_no_nulls(v, "item");
}

fn assert_result(v: &Value) {
    assert_keys(
        v,
        &["Items", "TotalRecordCount", "StartIndex"],
        "query result",
    );
    v["Items"].as_array().unwrap().iter().for_each(assert_item);
}

// ---- tests ----------------------------------------------------------------------------------

#[tokio::test]
async fn server_info_branding_and_errors() {
    let t = t!();
    for path in [
        "/System/Info/Public",
        "/system/info/public",
        "/SYSTEM/INFO/PUBLIC",
    ] {
        let r = t
            .send("GET", path, &[("host", "tv.local:8790")], None)
            .await;
        assert_eq!(r.status, StatusCode::OK, "{path}");
        let v = r.json();
        assert_eq!(v["ProductName"], "Jellyfin Server");
        assert_eq!(v["ServerName"], "tachyon");
        assert_eq!(v["Version"], tachyon_jellyfin_server::DEFAULT_VERSION);
        assert_eq!(v["Id"], ids::server_id(b"test-key"));
        assert_eq!(v["Id"].as_str().unwrap().len(), 32);
        assert_eq!(v["StartupWizardCompleted"], true);
        assert_eq!(v["LocalAddress"], "http://tv.local:8790");
        assert_no_nulls(&v, "info");
    }
    assert_eq!(
        t.send("GET", "/System/Ping", &[], None).await.json(),
        "tachyon"
    );
    assert_eq!(
        t.send("POST", "/System/Ping", &[], None).await.json(),
        "tachyon"
    );
    let b = t
        .send("GET", "/Branding/Configuration", &[], None)
        .await
        .json();
    assert_eq!(b["SplashscreenEnabled"], false);
    assert_eq!(
        t.send("GET", "/Branding/Css", &[], None).await.status,
        StatusCode::OK
    );
    assert_eq!(
        t.send("GET", "/QuickConnect/Enabled", &[], None)
            .await
            .json(),
        false
    );
    assert_eq!(
        t.send("POST", "/QuickConnect/Initiate", &[], None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        t.send("GET", "/Users/Public", &[], None).await.json(),
        json!([])
    );

    // Unknown paths are a clean JSON 404, never HTML.
    let r = t.send("GET", "/InfuseSync/Items", &[], None).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.json()["status"], 404);
    // Protected routes: 401 (not 403) with no token or a bad one.
    for tok in [None, Some("garbage")] {
        let mut h = vec![];
        let auth;
        if let Some(tok) = tok {
            auth = format!(r#"MediaBrowser Client="x", Token="{tok}""#);
            h.push(("authorization", auth.as_str()));
        }
        for path in [
            "/Users/Me",
            "/UserViews",
            "/Items",
            "/System/Info",
            "/Shows/NextUp",
        ] {
            assert_eq!(
                t.send("GET", path, &h, None).await.status,
                StatusCode::UNAUTHORIZED,
                "{path} with {tok:?}"
            );
        }
    }
    t.finish().await;
}

#[tokio::test]
async fn sign_in_is_rate_limited_like_the_tachyon_api() {
    let t = t!();
    t.user().await;
    let try_login = |pw: &'static str, ip: Option<&'static str>| {
        let t = &t;
        async move {
            let auth = r#"MediaBrowser Client="Test", Device="Rig", DeviceId="D1", Version="1.0""#;
            let mut h = vec![("authorization", auth)];
            if let Some(ip) = ip {
                h.push(("x-forwarded-for", ip));
            }
            t.send(
                "POST",
                "/Users/AuthenticateByName",
                &h,
                Some(json!({"Username": "joe", "Pw": pw})),
            )
            .await
        }
    };
    for _ in 0..5 {
        assert_eq!(
            try_login("wrong", Some("198.51.100.1")).await.status,
            StatusCode::UNAUTHORIZED
        );
    }
    let locked = try_login(PASSWORD, Some("198.51.100.1")).await;
    assert_eq!(
        locked.status,
        StatusCode::TOO_MANY_REQUESTS,
        "even the right password is refused while locked"
    );
    assert!(locked.headers.get("retry-after").is_some());
    // another client behind the same (loopback, trusted) proxy is not affected
    assert_eq!(
        try_login(PASSWORD, Some("198.51.100.2")).await.status,
        StatusCode::OK
    );
    t.finish().await;
}

#[tokio::test]
async fn authentication_and_users() {
    let mut t = t!();
    t.user().await;
    t.cat.upsert_profile(UserId(1), "kids").await.unwrap();
    let bad = t
        .call(
            "POST",
            "/Users/AuthenticateByName",
            Some(json!({"Username": "joe", "Pw": "nope"})),
        )
        .await;
    assert_eq!(bad.status, StatusCode::UNAUTHORIZED);
    let nobody = t
        .call(
            "POST",
            "/Users/AuthenticateByName",
            Some(json!({"Username": "nobody", "Pw": "x"})),
        )
        .await;
    assert_eq!(nobody.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        t.call(
            "POST",
            "/Users/AuthenticateByName",
            Some(json!({"Pw": "x"}))
        )
        .await
        .status,
        StatusCode::BAD_REQUEST
    );

    // camelCase bodies (older clients) and the legacy `Password` key work.
    let r = t
        .send(
            "POST",
            "/Users/AuthenticateByName",
            &[(
                "authorization",
                r#"MediaBrowser Client="Old", Device="TV", DeviceId="D9", Version="0.1""#,
            )],
            Some(json!({"username": "JOE", "password": PASSWORD})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);

    let v = t.login().await;
    // Golden shape of the login response (what the Kotlin SDK decodes).
    assert_keys(
        &v,
        &["User", "SessionInfo", "AccessToken", "ServerId"],
        "AuthenticationResult",
    );
    assert_keys(
        &v["User"],
        &[
            "Id",
            "Name",
            "ServerId",
            "Policy",
            "Configuration",
            "HasPassword",
        ],
        "UserDto",
    );
    assert_keys(&v["User"]["Policy"], POLICY_KEYS, "UserPolicy");
    assert_keys(
        &v["User"]["Configuration"],
        CONFIG_KEYS,
        "UserConfiguration",
    );
    assert_keys(
        &v["SessionInfo"],
        &[
            "PlayableMediaTypes",
            "UserId",
            "LastActivityDate",
            "LastPlaybackCheckIn",
            "IsActive",
            "SupportsMediaControl",
            "SupportsRemoteControl",
            "HasCustomDeviceName",
            "SupportedCommands",
            "Client",
            "DeviceId",
        ],
        "SessionInfoDto",
    );
    assert_eq!(v["SessionInfo"]["Client"], "Test");
    assert_eq!(v["User"]["Policy"]["IsAdministrator"], true);
    assert_no_nulls(&v, "auth");
    let uid = v["User"]["Id"].as_str().unwrap().to_owned();
    assert_eq!(
        uid,
        ids::profile(1).to_string(),
        "a Jellyfin user is a Tachyon profile"
    );
    assert_eq!(v["ServerId"], ids::server_id(b"test-key"));

    // One login, both APIs: the same token is a Tachyon v1 token.
    let tok = t.token.clone().unwrap();
    let claims = t
        .state
        .tokens
        .verify(&tok, chrono::Utc::now().timestamp())
        .unwrap();
    assert_eq!((claims.user, claims.profile), (1, 1));

    // Every place a token may be.
    let uri_key = format!("/Users/Me?api_key={tok}");
    let uri_apikey = format!("/Users/Me?ApiKey={tok}");
    let emby_auth = format!(r#"Emby Client="Infuse", DeviceId="x", Token="{tok}""#);
    for (name, path, headers) in [
        (
            "MediaBrowser",
            "/Users/Me",
            vec![(
                "authorization",
                format!(r#"MediaBrowser Client="a", Token="{tok}""#),
            )],
        ),
        (
            "X-Emby-Token",
            "/Users/Me",
            vec![("x-emby-token", tok.clone())],
        ),
        (
            "X-MediaBrowser-Token",
            "/Users/Me",
            vec![("x-mediabrowser-token", tok.clone())],
        ),
        ("api_key", uri_key.as_str(), vec![]),
        ("ApiKey", uri_apikey.as_str(), vec![]),
        (
            "X-Emby-Authorization",
            "/Users/Me",
            vec![("x-emby-authorization", emby_auth.clone())],
        ),
        (
            "Bearer",
            "/Users/Me",
            vec![("authorization", format!("Bearer {tok}"))],
        ),
    ] {
        let h: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let r = t.send("GET", path, &h, None).await;
        assert_eq!(r.status, StatusCode::OK, "{name}");
        assert_eq!(r.json()["Name"], "joe", "{name}");
    }
    let me = t.get("/Users/Me").await;
    assert_eq!(me["Id"], uid);
    assert_eq!(t.get(&format!("/Users/{uid}")).await["Id"], uid);
    // The account's other profile is a user too; unknown or foreign users are 404.
    let kids = ids::profile(2).to_string();
    assert_eq!(t.get(&format!("/Users/{kids}")).await["Name"], "kids");
    assert_eq!(
        t.call("GET", &format!("/Users/{}", ids::profile(99)), None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.call("GET", "/Users/not-a-guid", None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(t.get("/Users").await.as_array().unwrap().len(), 2);
    // `account/profile` logs in as that profile.
    let r = t
        .call(
            "POST",
            "/Users/AuthenticateByName",
            Some(json!({"Username": "joe/kids", "Pw": PASSWORD})),
        )
        .await;
    assert_eq!(r.json()["User"]["Name"], "kids");
    assert_eq!(
        t.call(
            "POST",
            "/Users/AuthenticateByName",
            Some(json!({"Username": "joe/nope", "Pw": PASSWORD}))
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );

    // Display preferences are remembered per client; the default has every key.
    let d = t
        .get("/DisplayPreferences/usersettings?userId=x&client=emby")
        .await;
    assert_keys(
        &d,
        &[
            "Id",
            "CustomPrefs",
            "ScrollDirection",
            "ShowBackdrop",
            "RememberSorting",
            "SortOrder",
            "ShowSidebar",
            "RememberIndexing",
            "PrimaryImageHeight",
            "PrimaryImageWidth",
        ],
        "DisplayPreferences",
    );
    let r = t
        .call(
            "POST",
            "/DisplayPreferences/usersettings?client=emby",
            Some(json!({"CustomPrefs": {"homesection0": "latestmedia"}})),
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(
        t.get("/DisplayPreferences/usersettings?client=emby").await["CustomPrefs"]["homesection0"],
        "latestmedia"
    );
    assert_eq!(
        t.get("/DisplayPreferences/usersettings?client=other").await["CustomPrefs"],
        json!({})
    );

    // Session plumbing and stubs answer instead of 404ing.
    for path in [
        "/Sessions/Capabilities/Full",
        "/Sessions/Capabilities",
        "/Sessions/Logout",
    ] {
        assert_eq!(
            t.call("POST", path, Some(json!({"PlayableMediaTypes": ["Video"]})))
                .await
                .status,
            StatusCode::NO_CONTENT,
            "{path}"
        );
    }
    for path in [
        "/MediaSegments/abc",
        "/Items/abc/Intros",
        "/Genres",
        "/Items/Suggestions",
    ] {
        assert_result(&t.get(path).await);
    }
    for path in [
        "/Items/abc/LocalTrailers",
        "/Items/abc/SpecialFeatures",
        "/web/ConfigurationPages",
        "/Library/VirtualFolders",
        "/Sessions",
    ] {
        assert!(t.get(path).await.is_array(), "{path}");
    }
    assert_keys(
        &t.get(&format!("/Items/{}/ThemeMedia", g(1))).await,
        &[
            "ThemeVideosResult",
            "ThemeSongsResult",
            "SoundtrackSongsResult",
        ],
        "ThemeMedia",
    );
    assert_keys(
        &t.get("/System/Info").await,
        &[
            "Id",
            "Version",
            "ServerName",
            "OperatingSystemDisplayName",
            "HasPendingRestart",
        ],
        "SystemInfo",
    );

    // Bitrate test: N random bytes (capped).
    let r = t
        .call("GET", "/Playback/BitrateTest?size=200000", None)
        .await;
    assert_eq!((r.status, r.bytes.len()), (StatusCode::OK, 200_000));
    assert_ne!(r.bytes[..1000], vec![0u8; 1000][..]);
    assert_eq!(
        t.call("GET", "/Playback/BitrateTest", None)
            .await
            .bytes
            .len(),
        102_400
    );
    t.finish().await;
}

#[tokio::test]
async fn browse_items_seasons_episodes() {
    let mut t = t!();
    t.user().await;
    let s = t.seed().await;
    t.login().await;

    // Views.
    for path in ["/UserViews", "/Users/x/Views", "/Library/MediaFolders"] {
        let v = t.get(path).await;
        assert_result(&v);
        assert_eq!(names(&v), ["Shows", "Movies"], "{path}");
        assert_eq!(v["Items"][0]["Type"], "CollectionFolder");
        assert_eq!(v["Items"][0]["CollectionType"], "tvshows");
        assert_eq!(v["Items"][1]["CollectionType"], "movies");
        assert_eq!(v["Items"][1]["Id"], ids::library(s.movies_lib).to_string());
        assert_eq!(v["Items"][1]["IsFolder"], true);
        assert!(v["Items"][1]["ImageTags"]["Primary"].is_string());
    }

    // A library lists its movies and series (no ghost film without a file).
    let movies = t
        .get(&format!(
            "/Items?ParentId={}&Recursive=true&IncludeItemTypes=Movie&Fields=Overview,Genres",
            ids::library(s.movies_lib)
        ))
        .await;
    assert_result(&movies);
    assert_eq!(names(&movies), ["The Matrix"]);
    assert_eq!(
        (
            movies["TotalRecordCount"].as_i64(),
            movies["StartIndex"].as_i64()
        ),
        (Some(1), Some(0))
    );
    let m = &movies["Items"][0];
    assert_eq!(m["Type"], "Movie");
    assert_eq!(m["Id"], g(s.movie));
    assert_eq!(m["Overview"], "Neo.");
    assert_eq!(m["Genres"][0], "Action");
    assert_eq!(m["RunTimeTicks"], 81_600_000_000i64);
    assert_eq!(m["CommunityRating"], 8.2);
    assert_eq!(m["MediaType"], "Video");
    assert_eq!(m["IsFolder"], false);
    assert_eq!(m["ParentId"], ids::library(s.movies_lib).to_string());
    assert!(
        m.get("MediaSources").is_none(),
        "lists skip heavy fields unless asked"
    );
    let top = t
        .get(&format!("/Items?ParentId={}", ids::library(s.shows_lib)))
        .await;
    assert_eq!(names(&top), ["The Office"]);
    let office = &top["Items"][0];
    assert_eq!(
        (office["Type"].as_str(), office["IsFolder"].as_bool()),
        (Some("Series"), Some(true))
    );
    assert_eq!(
        (
            office["ChildCount"].as_i64(),
            office["RecursiveItemCount"].as_i64()
        ),
        (Some(2), Some(6))
    );
    assert_eq!(office["Status"], "Ended");
    assert_eq!(office["UserData"]["UnplayedItemCount"], 6);
    assert_eq!(office["UserData"]["Played"], false);
    // No parent, recursive: everything playable, ghost film excluded.
    let all = t.get("/Items?Recursive=true&SortBy=SortName&SortOrder=Ascending&IncludeItemTypes=Movie,Series").await;
    assert_eq!(names(&all), ["The Matrix", "The Office"]);
    // The legacy route with the user in the path, and path case, are the same endpoint.
    assert_eq!(
        t.get("/Users/anything/Items?Recursive=true&IncludeItemTypes=Movie")
            .await["TotalRecordCount"],
        1
    );
    assert_eq!(
        t.get("/ITEMS?recursive=TRUE&includeitemtypes=movie").await["TotalRecordCount"],
        1
    );

    // Paging and totals.
    let page = t.get("/Items?Recursive=true&IncludeItemTypes=Episode&SortBy=ParentIndexNumber,IndexNumber&SortOrder=Descending,Descending&Limit=2&StartIndex=1").await;
    assert_result(&page);
    assert_eq!(names(&page), ["Episode 2.2", "Episode 2.1"]);
    assert_eq!(
        (
            page["TotalRecordCount"].as_i64(),
            page["StartIndex"].as_i64()
        ),
        (Some(6), Some(1))
    );
    assert_eq!(
        t.get("/Items?Recursive=true&IncludeItemTypes=Episode&Limit=0")
            .await["Items"],
        json!([])
    );
    assert_eq!(
        t.get("/Items?Recursive=true&IncludeItemTypes=BoxSet").await["TotalRecordCount"],
        0
    );
    assert_eq!(
        t.get("/Items?Recursive=true&MediaTypes=Audio").await["TotalRecordCount"],
        0
    );
    assert_eq!(
        t.get("/Items?Recursive=true&IncludeItemTypes=Episode&Genres=Nope")
            .await["TotalRecordCount"],
        0
    );
    assert_eq!(
        t.get("/Items?Recursive=true&IncludeItemTypes=Series&Genres=Comedy&Years=2005")
            .await["TotalRecordCount"],
        1
    );
    assert_eq!(
        t.get("/Items?Recursive=true&IncludeItemTypes=Movie&NameStartsWith=ma")
            .await["TotalRecordCount"],
        1
    );
    assert_eq!(
        t.get("/Items?Recursive=true&IncludeItemTypes=Movie&NameStartsWith=z")
            .await["TotalRecordCount"],
        0
    );
    assert_eq!(
        t.get(&format!("/Items?Ids={},{}", g(s.movie), g(s.ghost)))
            .await["TotalRecordCount"],
        1,
        "ghost has no file"
    );
    let by_ids = t
        .get(&format!(
            "/Items?ids={}&ids={}",
            g(s.movie),
            ids::library(s.shows_lib)
        ))
        .await;
    assert_eq!(
        names(&by_ids),
        ["Shows", "The Matrix"],
        "views asked by id come back as views"
    );
    // The seeded movie has an unknown-to-the-engine sort key: ignored, not an error.
    t.get("/Items?Recursive=true&SortBy=Bogus,Random&IncludeItemTypes=Movie")
        .await;

    // Seasons and episodes.
    let seasons = t
        .get(&format!(
            "/Shows/{}/Seasons?userId=x&Fields=ItemCounts",
            g(s.show)
        ))
        .await;
    assert_result(&seasons);
    assert_eq!(names(&seasons), ["Season 1", "Season 2"]);
    let s1 = &seasons["Items"][0];
    assert_eq!(
        (
            s1["Type"].as_str(),
            s1["IndexNumber"].as_i64(),
            s1["ChildCount"].as_i64()
        ),
        (Some("Season"), Some(1), Some(3))
    );
    assert_eq!(s1["SeriesName"], "The Office");
    assert_eq!(s1["SeriesId"], g(s.show));
    assert_eq!(s1["ParentId"], g(s.show));
    let eps = t
        .get(&format!(
            "/Shows/{}/Episodes?SeasonId={}",
            g(s.show),
            g(s.seasons[0])
        ))
        .await;
    assert_result(&eps);
    assert_eq!(names(&eps), ["Episode 1.1", "Episode 1.2", "Episode 1.3"]);
    let e = &eps["Items"][1];
    assert_eq!(
        (
            e["Type"].as_str(),
            e["IndexNumber"].as_i64(),
            e["ParentIndexNumber"].as_i64()
        ),
        (Some("Episode"), Some(2), Some(1))
    );
    assert_eq!(
        (e["SeriesName"].as_str(), e["SeasonName"].as_str()),
        (Some("The Office"), Some("Season 1"))
    );
    assert_eq!(
        (e["SeasonId"].as_str(), e["SeriesId"].as_str()),
        (Some(g(s.seasons[0]).as_str()), Some(g(s.show).as_str()))
    );
    assert_eq!(e["RunTimeTicks"], 13_200_000_000i64);
    assert_eq!(e["MediaType"], "Video");
    let all_eps = t.get(&format!("/Shows/{}/Episodes", g(s.show))).await;
    assert_eq!(
        names(&all_eps),
        [
            "Episode 1.1",
            "Episode 1.2",
            "Episode 1.3",
            "Episode 2.1",
            "Episode 2.2",
            "Episode 2.3"
        ]
    );
    assert_eq!(
        names(
            &t.get(&format!("/Shows/{}/Episodes?season=2", g(s.show)))
                .await
        ),
        ["Episode 2.1", "Episode 2.2", "Episode 2.3"]
    );
    let from = t
        .get(&format!(
            "/Shows/{}/Episodes?StartItemId={}&Limit=2",
            g(s.show),
            g(s.episodes[0][1])
        ))
        .await;
    assert_eq!(names(&from), ["Episode 1.2", "Episode 1.3"]);
    // Browsing into a season through /Items works too (Android TV).
    let kids = t
        .get(&format!(
            "/Items?ParentId={}&SortBy=ParentIndexNumber,IndexNumber,SortName",
            g(s.seasons[1])
        ))
        .await;
    assert_eq!(names(&kids), ["Episode 2.1", "Episode 2.2", "Episode 2.3"]);
    assert_eq!(
        t.get(&format!(
            "/Items?ParentId={}&Recursive=true&IncludeItemTypes=Episode",
            g(s.show)
        ))
        .await["TotalRecordCount"],
        6
    );
    assert_eq!(
        t.get(&format!("/Items?ParentId={}", g(s.movie))).await["TotalRecordCount"],
        0,
        "a movie has no children"
    );

    // Single items.
    let one = t.get(&format!("/Items/{}", g(s.movie))).await;
    assert_item(&one);
    assert_eq!(one["Container"], "mp4");
    assert_eq!(
        (one["Width"].as_i64(), one["Height"].as_i64()),
        (Some(1920), Some(1080))
    );
    assert_eq!(one["MediaSources"].as_array().unwrap().len(), 1);
    assert_eq!(one["MediaSources"][0]["Id"], g(s.movie));
    assert_eq!(one["MediaStreams"].as_array().unwrap().len(), 3);
    assert_eq!(one["Overview"], "Neo.");
    assert_eq!(
        t.get(&format!("/Users/x/Items/{}", g(s.movie))).await["Id"],
        g(s.movie)
    );
    assert_eq!(
        t.get(&format!("/Items/{}", ids::library(s.movies_lib)))
            .await["Type"],
        "CollectionFolder"
    );
    assert_eq!(
        t.get(&format!("/Items/{}?fields=Path", g(s.movie))).await["Path"],
        "/movies/The Matrix (1999).mp4"
    );
    assert_eq!(
        t.call("GET", &format!("/Items/{}", g(99_999)), None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.call("GET", "/Items/garbage", None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.call("GET", &format!("/Items/{}", ids::profile(1)), None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // Latest: a bare array; grouped gives the series, ungrouped the episodes.
    let latest = t
        .get(&format!(
            "/Items/Latest?ParentId={}&Limit=5",
            ids::library(s.shows_lib)
        ))
        .await;
    assert!(latest.is_array());
    latest.as_array().unwrap().iter().for_each(assert_item);
    assert_eq!(
        latest
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["Name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["The Office"]
    );
    let ungrouped = t
        .get(&format!(
            "/Items/Latest?ParentId={}&GroupItems=false&IncludeItemTypes=Episode&Limit=4",
            ids::library(s.shows_lib)
        ))
        .await;
    assert_eq!(ungrouped.as_array().unwrap().len(), 4);
    assert_eq!(
        t.get(&format!(
            "/Users/x/Items/Latest?ParentId={}",
            ids::library(s.movies_lib)
        ))
        .await[0]["Name"],
        "The Matrix"
    );

    // Search, both ways.
    let hints = t.get("/Search/Hints?searchTerm=matrx&Limit=5").await;
    assert_keys(
        &hints,
        &["SearchHints", "TotalRecordCount"],
        "SearchHintResult",
    );
    assert_eq!(hints["SearchHints"][0]["Name"], "The Matrix");
    assert_keys(
        &hints["SearchHints"][0],
        &["ItemId", "Id", "Name", "Type", "MatchedTerm"],
        "SearchHint",
    );
    assert_eq!(
        names(&t.get("/Items?SearchTerm=office&Recursive=true").await),
        ["The Office"]
    );
    assert_eq!(
        t.get("/Items?SearchTerm=zzzzqqq&Recursive=true").await["TotalRecordCount"],
        0
    );
    assert_eq!(
        t.call("GET", "/Search/Hints", None).await.status,
        StatusCode::BAD_REQUEST
    );
    t.finish().await;
}

#[tokio::test]
async fn watch_state_resume_next_up_played_and_favorites() {
    let mut t = t!();
    t.user().await;
    let s = t.seed().await;
    t.login().await;
    let (e11, e12) = (s.episodes[0][0], s.episodes[0][1]);

    assert_eq!(t.get("/UserItems/Resume").await["TotalRecordCount"], 0);
    assert_eq!(
        t.get("/Shows/NextUp").await["TotalRecordCount"],
        0,
        "nothing watched yet"
    );

    // Progress through the new route.
    let report = |ticks: i64| json!({"ItemId": g(e11), "MediaSourceId": g(e11), "PositionTicks": ticks, "IsPaused": false, "CanSeek": true, "PlayMethod": "DirectPlay", "PlaySessionId": "abc"});
    assert_eq!(
        t.call("POST", "/Sessions/Playing", Some(report(0)))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        t.call(
            "POST",
            "/Sessions/Playing/Progress",
            Some(report(6_000_000_000))
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    for path in ["/UserItems/Resume", "/Users/x/Items/Resume"] {
        let r = t
            .get(&format!("{path}?Limit=10&MediaTypes=Video&Fields=Overview"))
            .await;
        assert_result(&r);
        assert_eq!(names(&r), ["Episode 1.1"], "{path}");
        assert_eq!(
            r["Items"][0]["UserData"]["PlaybackPositionTicks"],
            6_000_000_000i64
        );
        assert!(
            (r["Items"][0]["UserData"]["PlayedPercentage"]
                .as_f64()
                .unwrap()
                - 45.45)
                .abs()
                < 0.1
        );
        assert_eq!(r["Items"][0]["UserData"]["Played"], false);
    }
    // Stopped partway keeps the resume point; the stop position wins.
    assert_eq!(
        t.call(
            "POST",
            "/Sessions/Playing/Stopped",
            Some(json!({"ItemId": g(e11), "PositionTicks": 6_100_000_000i64, "Failed": false}))
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        t.get("/UserItems/Resume").await["Items"][0]["UserData"]["PlaybackPositionTicks"],
        6_100_000_000i64
    );
    assert_eq!(
        t.get("/Items?Recursive=true&Filters=IsResumable").await["TotalRecordCount"],
        1
    );
    assert_eq!(
        t.get("/Shows/NextUp").await["TotalRecordCount"],
        0,
        "an in-progress episode is Resume, not Next up"
    );
    // A failed report changes nothing.
    t.call(
        "POST",
        "/Sessions/Playing/Stopped",
        Some(json!({"ItemId": g(e11), "PositionTicks": 100, "Failed": true})),
    )
    .await;
    assert_eq!(
        t.get("/UserItems/Resume").await["Items"][0]["UserData"]["PlaybackPositionTicks"],
        6_100_000_000i64
    );
    // Past 92%: played, no resume point, next up moves on.
    t.call(
        "POST",
        "/Sessions/Playing/Stopped",
        Some(json!({"ItemId": g(e11), "PositionTicks": 12_500_000_000i64})),
    )
    .await;
    assert_eq!(t.get("/UserItems/Resume").await["TotalRecordCount"], 0);
    let e = t.get(&format!("/Items/{}", g(e11))).await;
    assert_eq!(
        (
            e["UserData"]["Played"].as_bool(),
            e["UserData"]["PlayCount"].as_i64(),
            e["UserData"]["PlaybackPositionTicks"].as_i64()
        ),
        (Some(true), Some(1), Some(0))
    );
    assert_date(e["UserData"]["LastPlayedDate"].as_str().unwrap());
    let nu = t.get("/Shows/NextUp?Limit=5&Fields=Overview").await;
    assert_result(&nu);
    assert_eq!(names(&nu), ["Episode 1.2"]);
    assert_eq!(
        names(
            &t.get(&format!("/Shows/NextUp?SeriesId={}", g(s.show)))
                .await
        ),
        ["Episode 1.2"]
    );
    assert_eq!(
        t.get(&format!(
            "/Shows/NextUp?ParentId={}",
            ids::library(s.movies_lib)
        ))
        .await["TotalRecordCount"],
        0
    );
    // Stopping early (before 5%) on an unplayed item leaves no resume point.
    t.call(
        "POST",
        "/Sessions/Playing/Stopped",
        Some(json!({"ItemId": g(e12), "PositionTicks": 300_000_000i64})),
    )
    .await;
    assert_eq!(t.get("/UserItems/Resume").await["TotalRecordCount"], 0);
    // The legacy playing routes, with parameters in the query.
    let r = t
        .call(
            "POST",
            &format!(
                "/Users/x/PlayingItems/{}/Progress?positionTicks=3000000000",
                g(e12)
            ),
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(names(&t.get("/UserItems/Resume").await), ["Episode 1.2"]);
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/Users/x/PlayingItems/{}?positionTicks=3100000000", g(e12)),
            None
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        t.get("/UserItems/Resume").await["Items"][0]["UserData"]["PlaybackPositionTicks"],
        3_100_000_000i64
    );

    // Played / unplayed apply to the whole tree and return the resulting UserData.
    let d = t
        .call(
            "POST",
            &format!("/UserPlayedItems/{}?userId=x", g(s.show)),
            None,
        )
        .await;
    assert_eq!(d.status, StatusCode::OK);
    let d = d.json();
    assert_keys(&d, USER_DATA_KEYS, "UserData");
    assert_eq!(
        (
            d["Played"].as_bool(),
            d["UnplayedItemCount"].as_i64(),
            d["ItemId"].as_str()
        ),
        (Some(true), Some(0), Some(g(s.show).as_str()))
    );
    assert_eq!(
        t.get("/Items?Recursive=true&Filters=IsPlayed&IncludeItemTypes=Episode")
            .await["TotalRecordCount"],
        6
    );
    assert_eq!(
        t.get("/Items?Recursive=true&Filters=IsUnplayed&IncludeItemTypes=Episode,Movie")
            .await["TotalRecordCount"],
        1
    );
    assert_eq!(
        t.get("/Items?Recursive=true&IsPlayed=true&IncludeItemTypes=Series")
            .await["TotalRecordCount"],
        1
    );
    assert_eq!(t.get("/UserItems/Resume").await["TotalRecordCount"], 0);
    let d = t
        .call(
            "DELETE",
            &format!("/UserPlayedItems/{}", g(s.seasons[0])),
            None,
        )
        .await
        .json();
    assert_eq!(
        (d["Played"].as_bool(), d["UnplayedItemCount"].as_i64()),
        (Some(false), Some(3))
    );
    assert_eq!(
        t.get(&format!("/Items/{}", g(s.show))).await["UserData"]["UnplayedItemCount"],
        3
    );
    let d = t
        .call(
            "POST",
            &format!("/Users/x/PlayedItems/{}", g(s.movie)),
            None,
        )
        .await
        .json();
    assert_eq!(
        (d["Played"].as_bool(), d["PlayCount"].as_i64()),
        (Some(true), Some(1))
    );
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/Users/x/PlayedItems/{}", g(s.movie)),
            None
        )
        .await
        .json()["Played"],
        false
    );
    assert_eq!(
        t.call("POST", &format!("/UserPlayedItems/{}", g(99_999)), None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    // Favorites.
    let d = t
        .call("POST", &format!("/UserFavoriteItems/{}", g(s.movie)), None)
        .await
        .json();
    assert_keys(&d, USER_DATA_KEYS, "UserData");
    assert_eq!(d["IsFavorite"], true);
    assert_eq!(
        names(&t.get("/Items?Recursive=true&Filters=IsFavorite").await),
        ["The Matrix"]
    );
    assert_eq!(
        t.get("/Items?Recursive=true&IsFavorite=true&IncludeItemTypes=Movie")
            .await["TotalRecordCount"],
        1
    );
    assert_eq!(
        t.get(&format!("/Items/{}", g(s.movie))).await["UserData"]["IsFavorite"],
        true
    );
    assert_eq!(
        t.call(
            "DELETE",
            &format!("/UserFavoriteItems/{}", g(s.movie)),
            None
        )
        .await
        .json()["IsFavorite"],
        false
    );
    assert_eq!(
        t.get("/Items?Recursive=true&Filters=IsFavorite").await["TotalRecordCount"],
        0
    );
    assert_eq!(
        t.call(
            "POST",
            &format!("/Users/x/FavoriteItems/{}", g(s.show)),
            None
        )
        .await
        .json()["IsFavorite"],
        true
    );
    // UpdateUserItemData (Findroid).
    let d = t
        .call(
            "POST",
            &format!("/UserItems/{}/UserData", g(s.movie)),
            Some(json!({"IsFavorite": true, "PlaybackPositionTicks": 20_400_000_000i64})),
        )
        .await
        .json();
    assert_eq!(
        (
            d["IsFavorite"].as_bool(),
            d["PlaybackPositionTicks"].as_i64()
        ),
        (Some(true), Some(20_400_000_000))
    );
    assert_eq!(names(&t.get("/UserItems/Resume").await), ["The Matrix"]);
    // Another profile's state is separate.
    t.cat.upsert_profile(UserId(1), "kids").await.unwrap();
    let kids = ids::profile(2).to_string();
    assert_eq!(
        t.get(&format!("/UserItems/Resume?userId={kids}")).await["TotalRecordCount"],
        0
    );
    assert_eq!(
        t.get(&format!(
            "/Items?Recursive=true&Filters=IsFavorite&userId={kids}"
        ))
        .await["TotalRecordCount"],
        0
    );
    t.finish().await;
}

#[tokio::test]
async fn playback_info_and_static_stream_with_ranges() {
    let mut t = t!();
    t.user().await;
    let s = t.seed().await;
    t.login().await;
    let tok = t.token.clone().unwrap();

    let body = json!({
        "UserId": ids::profile(1).to_string(), "MaxStreamingBitrate": 120_000_000, "StartTimeTicks": 0, "AutoOpenLiveStream": true,
        "DeviceProfile": {"Name": "Test", "DirectPlayProfiles": [{"Container": "mkv,mp4", "Type": "Video"}], "TranscodingProfiles": [], "CodecProfiles": [], "SubtitleProfiles": []},
    });
    let r = t
        .call(
            "POST",
            &format!("/Items/{}/PlaybackInfo?userId=x", g(s.movie)),
            Some(body.clone()),
        )
        .await;
    assert_eq!(
        r.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&r.bytes)
    );
    let v = r.json();
    assert_keys(
        &v,
        &["MediaSources", "PlaySessionId"],
        "PlaybackInfoResponse",
    );
    assert!(v.get("ErrorCode").is_none());
    let ms = &v["MediaSources"][0];
    for k in [
        "Protocol",
        "Type",
        "IsRemote",
        "ReadAtNativeFramerate",
        "IgnoreDts",
        "IgnoreIndex",
        "GenPtsInput",
        "SupportsTranscoding",
        "SupportsDirectStream",
        "SupportsDirectPlay",
        "IsInfiniteStream",
        "RequiresOpening",
        "RequiresClosing",
        "RequiresLooping",
        "SupportsProbing",
        "TranscodingSubProtocol",
        "HasSegments",
        "Id",
        "Container",
        "Size",
        "MediaStreams",
    ] {
        assert!(
            ms.get(k).is_some_and(|x| !x.is_null()),
            "MediaSource missing {k}"
        );
    }
    assert_eq!(
        ms["Id"],
        g(s.movie),
        "single file: the item id is the source id"
    );
    assert_eq!(
        (
            ms["SupportsDirectPlay"].as_bool(),
            ms["SupportsDirectStream"].as_bool(),
            ms["SupportsTranscoding"].as_bool()
        ),
        (Some(true), Some(true), Some(false))
    );
    assert!(ms.get("TranscodingUrl").is_none() && ms.get("Path").is_none());
    assert_eq!(ms["Container"], "mp4");
    assert_eq!(ms["RunTimeTicks"], 81_600_000_000i64);
    assert_eq!(ms["DefaultAudioStreamIndex"], 1);
    let streams = ms["MediaStreams"].as_array().unwrap();
    assert_eq!(streams.len(), 3);
    for st in streams {
        assert_keys(
            st,
            &[
                "Index",
                "Type",
                "IsInterlaced",
                "IsDefault",
                "IsForced",
                "IsHearingImpaired",
                "IsOriginal",
                "IsExternal",
                "IsTextSubtitleStream",
                "SupportsExternalStream",
                "VideoRange",
                "VideoRangeType",
                "AudioSpatialFormat",
            ],
            "MediaStream",
        );
    }
    assert_eq!(
        (
            streams[0]["Type"].as_str(),
            streams[1]["Type"].as_str(),
            streams[2]["Type"].as_str()
        ),
        (Some("Video"), Some("Audio"), Some("Subtitle"))
    );
    assert_eq!(streams[1]["Language"], "eng");
    assert_no_nulls(&v, "playbackinfo");
    // GET (old clients, query only) and camelCase bodies work; a show is not playable; no files is an error code.
    assert_eq!(
        t.get(&format!("/Items/{}/PlaybackInfo", g(s.movie))).await["MediaSources"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let r = t
        .call(
            "POST",
            &format!("/Items/{}/PlaybackInfo", g(s.movie)),
            Some(json!({"mediaSourceId": g(s.movie), "enableDirectPlay": true})),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        t.call(
            "POST",
            &format!("/Items/{}/PlaybackInfo", g(s.show)),
            Some(body)
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    sqlx::query("UPDATE files SET state = 'missing'")
        .execute(t.cat.pool())
        .await
        .unwrap();
    let r = t
        .call(
            "POST",
            &format!("/Items/{}/PlaybackInfo", g(s.movie)),
            Some(json!({})),
        )
        .await
        .json();
    assert_eq!(
        (
            r["MediaSources"].as_array().unwrap().len(),
            r["ErrorCode"].as_str()
        ),
        (0, Some("NoCompatibleStream"))
    );
    sqlx::query("UPDATE files SET state = 'available'")
        .execute(t.cat.pool())
        .await
        .unwrap();

    // The static stream: the token in the query, exact Range semantics, HEAD.
    let url = format!(
        "/Videos/{}/stream?static=true&mediaSourceId={}&tag=x&PlaySessionId=abc&api_key={tok}",
        g(s.movie),
        g(s.movie)
    );
    let full = t.send("GET", &url, &[], None).await;
    assert_eq!(full.status, StatusCode::OK);
    assert_eq!(full.bytes.len(), 1000);
    assert_eq!(full.headers[header::ACCEPT_RANGES], "bytes");
    assert_eq!(full.headers[header::CONTENT_LENGTH], "1000");
    assert_eq!(full.headers[header::CONTENT_TYPE], "video/mp4");
    let part = t.send("GET", &url, &[("range", "bytes=10-19")], None).await;
    assert_eq!(part.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(part.headers[header::CONTENT_RANGE], "bytes 10-19/1000");
    assert_eq!(part.headers[header::CONTENT_LENGTH], "10");
    assert_eq!(part.bytes, full.bytes[10..20]);
    let probe = t.send("GET", &url, &[("range", "bytes=0-1")], None).await;
    assert_eq!(
        (probe.status, probe.bytes.len()),
        (StatusCode::PARTIAL_CONTENT, 2)
    );
    let tail = t.send("GET", &url, &[("range", "bytes=-100")], None).await;
    assert_eq!(
        (
            tail.headers[header::CONTENT_RANGE].to_str().unwrap(),
            tail.bytes.len()
        ),
        ("bytes 900-999/1000", 100)
    );
    let open = t.send("GET", &url, &[("range", "bytes=990-")], None).await;
    assert_eq!(open.bytes, full.bytes[990..]);
    assert_eq!(
        t.send("GET", &url, &[("range", "bytes=5000-")], None)
            .await
            .status,
        StatusCode::RANGE_NOT_SATISFIABLE
    );
    let head = t.send("HEAD", &url, &[], None).await;
    assert_eq!(
        (
            head.status,
            head.bytes.len(),
            head.headers[header::CONTENT_LENGTH].to_str().unwrap()
        ),
        (StatusCode::OK, 0, "1000")
    );
    // Container form (web), other credentials, episodes, extra media sources, downloads.
    let ep_url = format!(
        "/Videos/{}/stream.mkv?Static=true&ApiKey={tok}",
        g(s.episodes[0][0])
    );
    let r = t
        .send("GET", &ep_url, &[("range", "bytes=0-9")], None)
        .await;
    assert_eq!(
        (r.status, r.headers[header::CONTENT_TYPE].to_str().unwrap()),
        (StatusCode::PARTIAL_CONTENT, "video/x-matroska")
    );
    let r = t
        .send(
            "GET",
            &format!("/Videos/{}/stream", g(s.movie)),
            &[("x-emby-token", &tok)],
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        t.send(
            "GET",
            &format!("/Items/{}/Download?api_key={tok}", g(s.movie)),
            &[],
            None
        )
        .await
        .bytes
        .len(),
        1000
    );
    assert_eq!(
        t.send(
            "GET",
            &format!("/Audio/{}/stream?api_key={tok}", g(s.movie)),
            &[],
            None
        )
        .await
        .status,
        StatusCode::OK
    );
    // No token, bad token, no file, HLS (not implemented): clean statuses.
    assert_eq!(
        t.send("GET", &format!("/Videos/{}/stream", g(s.movie)), &[], None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        t.send(
            "GET",
            &format!("/Videos/{}/stream?api_key=bad", g(s.movie)),
            &[],
            None
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        t.send(
            "GET",
            &format!("/Videos/{}/stream?api_key={tok}", g(s.ghost)),
            &[],
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.send(
            "GET",
            &format!(
                "/Videos/{}/master.m3u8?api_key={tok}&MediaSourceId={}",
                g(s.movie),
                g(s.movie)
            ),
            &[],
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    // A second file becomes a second media source, selectable by its own id.
    let src = t
        .cat
        .upsert_source("webdav", SourceKind::Http, &json!({}))
        .await
        .unwrap();
    let f2 = t
        .cat
        .upsert_file(
            src,
            "movies/The Matrix (1999) 4K.mkv",
            1_000,
            None,
            None,
            &json!({}),
        )
        .await
        .unwrap();
    t.cat
        .attach_file_to_title(f2, TitleId(s.movie))
        .await
        .unwrap();
    let v = t
        .call(
            "POST",
            &format!("/Items/{}/PlaybackInfo", g(s.movie)),
            Some(json!({})),
        )
        .await
        .json();
    let srcs = v["MediaSources"].as_array().unwrap();
    assert_eq!(srcs.len(), 2);
    assert_eq!(srcs[0]["Id"], g(s.movie));
    assert_eq!(srcs[1]["Id"], ids::file(f2.0).to_string());
    assert_eq!(srcs[1]["Container"], "mkv");
    let r = t
        .send(
            "GET",
            &format!(
                "/Videos/{}/stream?mediaSourceId={}&api_key={tok}",
                g(s.movie),
                srcs[1]["Id"].as_str().unwrap()
            ),
            &[],
            None,
        )
        .await;
    assert_eq!(
        r.headers[header::CONTENT_TYPE],
        "video/x-matroska",
        "the selected file is the one streamed"
    );

    // Without an in-process stream service the client is redirected to the token'd URL.
    let state = JfState::new(
        t.cat.clone(),
        Tokens::new(b"test-key".to_vec(), 3600),
        Arc::new(Hooks),
        "a".repeat(32),
        "tachyon".into(),
    );
    let app = case_insensitive(router(state));
    let res = app
        .oneshot(
            Request::builder()
                .uri(format!("/Videos/{}/stream?api_key={tok}", g(s.movie)))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::TEMPORARY_REDIRECT);
    assert!(res.headers()[header::LOCATION]
        .to_str()
        .unwrap()
        .starts_with("/stream/webdav/movies/The%20Matrix%20(1999)"));
    t.finish().await;
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    image::RgbImage::from_pixel(w, h, image::Rgb([200, 30, 30]))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

#[tokio::test]
async fn images_are_anonymous_and_fall_back_to_generated_art() {
    let mut t = t!();
    t.user().await;
    let s = t.seed().await;
    let poster = t.art.put(&png(600, 900)).await.unwrap();
    let backdrop = t.art.put(&png(1920, 1080)).await.unwrap();
    let show_backdrop = t.art.put(&png(1280, 720)).await.unwrap();
    for (id, meta) in [
        (
            s.movie,
            json!({"poster": format!("/api/v1/art/{poster}"), "backdrop": format!("/api/v1/art/{backdrop}"), "genres": ["Action"], "rating": 8.2}),
        ),
        (
            s.show,
            json!({"backdrop": format!("/api/v1/art/{show_backdrop}"), "status": "Ended", "bg": "#102030"}),
        ),
    ] {
        sqlx::query("UPDATE titles SET metadata = $2 WHERE id = $1")
            .bind(id)
            .bind(meta)
            .execute(t.cat.pool())
            .await
            .unwrap();
    }
    t.login().await;

    // ImageTags advertise exactly what exists.
    let m = t.get(&format!("/Items/{}", g(s.movie))).await;
    assert_eq!(m["ImageTags"]["Primary"], poster.as_str());
    assert_eq!(m["BackdropImageTags"][0], backdrop.as_str());
    assert!((m["PrimaryImageAspectRatio"].as_f64().unwrap() - 2.0 / 3.0).abs() < 1e-9);
    assert!(m["ImageTags"].get("Logo").is_none());
    let ep = t.get(&format!("/Items/{}", g(s.episodes[0][0]))).await;
    assert_eq!(ep["ParentBackdropItemId"], g(s.show));
    assert_eq!(ep["ParentBackdropImageTags"][0], show_backdrop.as_str());
    assert_eq!(
        ep["ImageTags"]["Primary"],
        show_backdrop.as_str(),
        "no still: the show's backdrop stands in"
    );

    // No credentials, any case, with and without tag.
    for path in [
        format!("/Items/{}/Images/Primary?tag={poster}", g(s.movie)),
        format!("/items/{}/images/primary/0", g(s.movie)),
        format!("/Items/{}/Images/Primary", g(s.movie).to_uppercase()),
    ] {
        let r = t.send("GET", &path, &[], None).await;
        assert_eq!(r.status, StatusCode::OK, "{path}");
        assert_eq!(r.headers[header::CONTENT_TYPE], "image/png");
        assert_eq!(
            image::load_from_memory(&r.bytes).unwrap().width(),
            600,
            "the original when no size is asked"
        );
    }
    let r = t
        .send(
            "GET",
            &format!(
                "/Items/{}/Images/Primary?maxWidth=300&tag={poster}",
                g(s.movie)
            ),
            &[],
            None,
        )
        .await;
    let img = image::load_from_memory(&r.bytes).unwrap();
    assert_eq!(img.width(), 320, "snapped up to the art store's width");
    assert!(r.headers[header::CACHE_CONTROL]
        .to_str()
        .unwrap()
        .contains("immutable"));
    let etag = r.headers[header::ETAG].to_str().unwrap().to_owned();
    let r = t
        .send(
            "GET",
            &format!("/Items/{}/Images/Primary?fillWidth=300", g(s.movie)),
            &[("if-none-match", &etag)],
            None,
        )
        .await;
    assert_eq!((r.status, r.bytes.len()), (StatusCode::NOT_MODIFIED, 0));
    assert_eq!(
        t.send(
            "HEAD",
            &format!("/Items/{}/Images/Backdrop/0", g(s.movie)),
            &[],
            None
        )
        .await
        .status,
        StatusCode::OK
    );
    let legacy = t
        .send(
            "GET",
            &format!(
                "/Items/{}/Images/Primary/0/{poster}/jpg/200/300/0/0",
                g(s.movie)
            ),
            &[],
            None,
        )
        .await;
    assert_eq!(
        (
            legacy.status,
            image::load_from_memory(&legacy.bytes).unwrap().width()
        ),
        (StatusCode::OK, 320)
    );

    // Items without art: a generated tile (portrait for posters, landscape otherwise).
    let r = t
        .send(
            "GET",
            &format!("/Items/{}/Images/Primary?maxWidth=200", g(s.show)),
            &[],
            None,
        )
        .await;
    assert_eq!(
        (r.status, r.headers[header::CONTENT_TYPE].to_str().unwrap()),
        (StatusCode::OK, "image/png")
    );
    let img = image::load_from_memory(&r.bytes).unwrap().to_rgb8();
    assert_eq!((img.width(), img.height()), (200, 300));
    assert_eq!(
        img.get_pixel(0, 0).0,
        [0x10, 0x20, 0x30],
        "colour picked from the artwork"
    );
    let r = t
        .send(
            "GET",
            &format!("/Items/{}/Images/Thumb", g(s.show)),
            &[],
            None,
        )
        .await;
    assert_eq!(
        image::load_from_memory(&r.bytes).unwrap().height(),
        720,
        "no thumb: the backdrop stands in"
    );
    let r = t
        .send(
            "GET",
            &format!("/Items/{}/Images/Primary", ids::library(s.movies_lib)),
            &[],
            None,
        )
        .await;
    assert_eq!(
        (r.status, r.headers[header::CONTENT_TYPE].to_str().unwrap()),
        (StatusCode::OK, "image/png")
    );
    // Not there: logos we do not have, extra backdrops, bad types and ids, avatars.
    assert_eq!(
        t.send(
            "GET",
            &format!("/Items/{}/Images/Logo", g(s.show)),
            &[],
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.send(
            "GET",
            &format!("/Items/{}/Images/Backdrop/1", g(s.movie)),
            &[],
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.send(
            "GET",
            &format!("/Items/{}/Images/Bogus", g(s.movie)),
            &[],
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.send(
            "GET",
            &format!("/Items/{}/Images/Primary", g(99_999)),
            &[],
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.send(
            "GET",
            &format!("/Users/{}/Images/Primary", ids::profile(1)),
            &[],
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.send(
            "GET",
            &format!("/Videos/{}/Trickplay/320/tiles.m3u8", g(s.movie)),
            &[],
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    t.finish().await;
}

#[tokio::test]
async fn websocket_is_accepted_and_kept_alive() {
    use futures::StreamExt;
    let mut t = t!();
    t.user().await;
    t.login().await;
    let tok = t.token.clone().unwrap();
    let app = Router::new().merge(router(t.state.clone()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let (mut ws, _) =
        tokio_tungstenite::connect_async(format!("ws://{addr}/socket?api_key={tok}&deviceId=D1"))
            .await
            .expect("handshake");
    let first = tokio::time::timeout(std::time::Duration::from_secs(5), ws.next())
        .await
        .expect("message")
        .unwrap()
        .unwrap();
    let v: Value = serde_json::from_str(first.to_text().unwrap()).unwrap();
    assert_eq!(
        (v["MessageType"].as_str(), v["Data"].as_i64()),
        (Some("ForceKeepAlive"), Some(60))
    );
    drop(ws);
    // No token: refused with 401 rather than hanging.
    let err = tokio_tungstenite::connect_async(format!("ws://{addr}/socket"))
        .await
        .unwrap_err();
    match err {
        tokio_tungstenite::tungstenite::Error::Http(r) => {
            assert_eq!(r.status(), StatusCode::UNAUTHORIZED)
        }
        other => panic!("{other:?}"),
    }
    t.finish().await;
}

#[tokio::test]
async fn library_access_and_parental_limits_apply() {
    let mut t = t!();
    t.user().await;
    let s = t.seed().await;
    t.login().await;
    let pool = t.cat.pool().clone();
    sqlx::query(
        "UPDATE titles SET metadata = metadata || '{\"contentRating\": \"R\"}' WHERE id = $1",
    )
    .bind(s.movie)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE titles SET metadata = metadata || '{\"contentRating\": \"TV-PG\"}' WHERE id = $1",
    )
    .bind(s.show)
    .execute(&pool)
    .await
    .unwrap();

    // A PG limit on the profile hides the R film everywhere, including by id and for playback.
    sqlx::query("UPDATE profiles SET max_rating = 'PG'")
        .execute(&pool)
        .await
        .unwrap();
    let all = t
        .get("/Items?Recursive=true&IncludeItemTypes=Movie,Series")
        .await;
    assert_eq!(names(&all), ["The Office"]);
    let eps = t
        .get(&format!(
            "/Items?ParentId={}&Recursive=true&IncludeItemTypes=Episode",
            g(s.show)
        ))
        .await;
    assert_eq!(
        eps["TotalRecordCount"], 6,
        "episodes inherit the show's rating"
    );
    assert_eq!(
        t.call("GET", &format!("/Items/{}", g(s.movie)), None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.call(
            "POST",
            &format!("/Items/{}/PlaybackInfo", g(s.movie)),
            Some(json!({}))
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.call(
            "GET",
            &format!("/Videos/{}/stream?static=true", g(s.movie)),
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );

    // Library access on a non-admin account hides the other library's view and titles.
    sqlx::query("UPDATE profiles SET max_rating = NULL")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET permissions = $1")
        .bind(json!({"libraries": [s.movies_lib]}))
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(names(&t.get("/UserViews").await), ["Movies"]);
    assert_eq!(
        names(
            &t.get("/Items?Recursive=true&IncludeItemTypes=Movie,Series")
                .await
        ),
        ["The Matrix"]
    );
    assert_eq!(
        t.call("GET", &format!("/Items/{}", g(s.episodes[0][0])), None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    t.finish().await;
}

#[tokio::test]
async fn media_sources_are_ordered_by_quality_and_named() {
    let mut t = t!();
    t.user().await;
    let s = t.seed().await;
    t.login().await;
    let near = t
        .cat
        .upsert_source("near", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let c = &t.cat;
    let mut files = Vec::new();
    // added smallest-quality first, so insertion order and size order both disagree with quality
    for (path, size, release) in [
        (
            "movies/The Matrix 720p.mkv",
            9_000_000_000i64,
            json!({"source": "WebRip", "resolution": 720}),
        ),
        (
            "movies/The Matrix 4K.mkv",
            2_000_000_000,
            json!({"source": "Remux", "resolution": 2160, "hdr": ["Hdr10"], "audio": {"codec": "TrueHd", "channels": "7.1", "atmos": true}}),
        ),
        (
            "movies/The Matrix Directors Cut.mkv",
            1_000_000_000,
            json!({"source": "BluRay", "resolution": 1080, "edition": "Director's Cut"}),
        ),
    ] {
        let f = c
            .upsert_file(near, path, size, None, None, &release)
            .await
            .unwrap();
        c.attach_file_to_title(f, TitleId(s.movie)).await.unwrap();
        files.push(f);
    }
    let v = t
        .call(
            "POST",
            &format!("/Items/{}/PlaybackInfo", g(s.movie)),
            Some(json!({})),
        )
        .await
        .json();
    let srcs = v["MediaSources"].as_array().unwrap();
    let names: Vec<&str> = srcs.iter().map(|m| m["Name"].as_str().unwrap()).collect();
    assert_eq!(names[0], "4K HDR10 \u{b7} Remux \u{b7} Atmos", "{names:?}");
    assert_eq!(
        names[1], "Director's Cut \u{b7} 1080p \u{b7} Blu-ray",
        "{names:?}"
    );
    // the seeded file has no release name but was probed (1080p, 5.1): the probe fills the label in
    assert_eq!(names[2], "1080p \u{b7} 5.1", "{names:?}");
    assert_eq!(names[3], "720p \u{b7} WEBRip", "{names:?}");
    assert_eq!(names.len(), 4);
    assert_eq!(
        srcs[0]["Id"],
        g(s.movie),
        "the best version is the item's own source id"
    );
    assert_eq!(srcs[0]["Size"], 2_000_000_000i64);
    // the item agrees: first source is the default, count matches
    let item = t
        .get(&format!("/Items/{}?fields=MediaSources", g(s.movie)))
        .await;
    assert_eq!(item["MediaSources"][0]["Name"], names[0]);
    assert_eq!(item["MediaSourceCount"], 4);
    t.finish().await;
}

#[tokio::test]
async fn playback_info_lists_versions_on_healthy_sources_first() {
    let mut t = t!();
    t.user().await;
    let s = t.seed().await;
    t.login().await;
    let c = &t.cat;
    let flaky = c
        .upsert_source("livedown", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    let steady = c
        .upsert_source("steady", SourceKind::Local, &json!({}))
        .await
        .unwrap();
    // the 4K remux is the best version, but it sits on the source that is failing
    for (src, path, size, release) in [
        (
            flaky,
            "movies/The Matrix 4K.mkv",
            2_000_000_000i64,
            json!({"source": "Remux", "resolution": 2160}),
        ),
        (
            steady,
            "movies/The Matrix 720p.mkv",
            900_000_000,
            json!({"source": "WebRip", "resolution": 720}),
        ),
    ] {
        let f = c
            .upsert_file(src, path, size, None, None, &release)
            .await
            .unwrap();
        c.attach_file_to_title(f, TitleId(s.movie)).await.unwrap();
    }
    let sizes = |v: &Value| -> Vec<i64> {
        v["MediaSources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["Size"].as_i64().unwrap())
            .collect()
    };
    let url = format!("/Items/{}/PlaybackInfo", g(s.movie));
    // healthy: best first
    let v = t.call("POST", &url, Some(json!({}))).await.json();
    assert_eq!(sizes(&v)[0], 2_000_000_000);
    // the circuit opens: the remux is listed after the version that can be played
    LIVE_DOWN.store(true, Ordering::SeqCst);
    let v = t.call("POST", &url, Some(json!({}))).await.json();
    let order = sizes(&v);
    assert_ne!(order[0], 2_000_000_000, "{order:?}");
    assert_eq!(*order.last().unwrap(), 2_000_000_000, "{order:?}");
    assert_eq!(
        v["MediaSources"][0]["Id"],
        g(s.movie),
        "the first one is the item's own source"
    );
    // the stored health says the same: down sorts last without any live signal
    LIVE_DOWN.store(false, Ordering::SeqCst);
    c.update_source_health(flaky, SourceHealth::Down, None, None)
        .await
        .unwrap();
    let v = t.call("POST", &url, Some(json!({}))).await.json();
    assert_eq!(*sizes(&v).last().unwrap(), 2_000_000_000);
    t.finish().await;
}
