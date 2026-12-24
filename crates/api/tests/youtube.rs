//! YouTube on the v1 routes, with a stand-in yt-dlp (a script answering like yt-dlp would) and a
//! mock "googlevideo" serving test media in pieces, against a real Postgres
//! (`TACHYON_TEST_DATABASE_URL`; skipped with a note when unset or unreachable).

use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::{Request, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::{auth::Tokens, router, ApiState, MediaHooks};
use tachyon_catalog::*;
use tower::ServiceExt;

struct Hooks;
impl MediaHooks for Hooks {
    fn is_ready(&self, _source: &str, _path: &str) -> bool {
        false
    }
}

/// Answers like yt-dlp for the calls Tachyon makes. Cookies with `SID good` work (and come back
/// refreshed), `SID expired` are refused; the video points at the mock in `mock_url`.
const FAKE: &str = r#"#!/usr/bin/env python3
import json, os, sys
here = os.path.dirname(os.path.abspath(__file__))
a = sys.argv[1:]
if '--version' in a:
    print('2099.01.01'); sys.exit(0)
if '-U' in a:
    sys.exit(0)
jar = a[a.index('--cookies') + 1] if '--cookies' in a else None
if jar:
    text = open(jar).read()
    if 'SID\texpired' in text:
        sys.stderr.write("ERROR: [youtube:tab] Sign in to confirm you're not a bot\n"); sys.exit(1)
    open(jar, 'w').write(text.replace('SID\tgood', 'SID\trefreshed'))
url = a[-1]
if '--mark-watched' in a:
    open(os.path.join(here, 'marked.log'), 'a').write(url + '\n'); sys.exit(0)
def entry(i, t):
    return {'id': i, 'title': t, 'channel': 'Blender', 'channel_id': 'UCSJ4gkVC6NrvII8umztf0Ow', 'duration': 600,
            'url': 'https://www.youtube.com/watch?v=' + i,
            'thumbnails': [{'url': 'https://i.ytimg.com/vi/%s/hq720.jpg' % i, 'width': 1280, 'height': 720}]}
if '--flat-playlist' in a:
    if 'subscriptions' in url and not jar:
        sys.stderr.write('ERROR: [youtube:tab] This feed requires account cookies\n'); sys.exit(1)
    if 'subscriptions' in url:
        out = {'title': 'Subscriptions', 'entries': [entry('aqz-KE-bpKQ', 'Bunny'), entry('bbbbbbbbbbb', 'Sintel')]}
    elif url.startswith('ytsearch'):
        out = {'entries': [entry('ccccccccccc', 'Search hit')]}
    elif '/channel/' in url:
        out = {'channel': 'Blender', 'channel_id': 'UCSJ4gkVC6NrvII8umztf0Ow', 'channel_follower_count': 5, 'entries': [entry('aqz-KE-bpKQ', 'Bunny')]}
    else:
        out = {'entries': [entry('ddddddddddd', 'Recommended')]}
    print(json.dumps(out)); sys.exit(0)
mock = open(os.path.join(here, 'mock_url')).read().strip()
vid = url.split('v=')[1]
print(json.dumps({'id': vid, 'title': 'Bunny', 'channel': 'Blender', 'channel_id': 'UCSJ4gkVC6NrvII8umztf0Ow', 'duration': 600,
  'upload_date': '20140110', 'is_live': False,
  'requested_formats': [
    {'url': mock + '?f=v&clen=' + open(os.path.join(here, 'vlen')).read().strip(), 'vcodec': 'avc1.640015', 'acodec': 'none', 'height': 240, 'protocol': 'https', 'http_headers': {'User-Agent': 'x'}},
    {'url': mock + '?f=a&clen=' + open(os.path.join(here, 'alen')).read().strip(), 'vcodec': 'none', 'acodec': 'mp4a.40.2', 'protocol': 'https'}]}))
"#;

fn cookie(sid: &str) -> String {
    format!("# Netscape HTTP Cookie File\n.youtube.com\tTRUE\t/\tTRUE\t1900000000\tSID\t{sid}\n.youtube.com\tTRUE\t/\tTRUE\t1900000000\tPREF\tf6=8\n")
}

fn have_ffmpeg() -> bool {
    std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn make(dir: &Path, name: &str, args: &[&str]) -> Vec<u8> {
    let out = dir.join(name);
    assert!(std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .arg(&out)
        .status()
        .unwrap()
        .success());
    std::fs::read(out).unwrap()
}

#[derive(serde::Deserialize)]
struct Q {
    f: String,
    range: Option<String>,
}

async fn googlevideo(
    State(files): State<Arc<(Vec<u8>, Vec<u8>)>>,
    Query(q): Query<Q>,
) -> axum::response::Response {
    let data = if q.f == "v" { &files.0 } else { &files.1 };
    let Some((a, b)) = q.range.as_deref().and_then(|r| r.split_once('-')) else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let (a, b): (usize, usize) = (a.parse().unwrap(), b.parse().unwrap());
    data[a..=b.min(data.len() - 1)].to_vec().into_response()
}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: String,
}

impl T {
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
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())),
        )
    }
}

#[tokio::test]
async fn youtube_sign_in_browse_play_and_resume() {
    let url = match std::env::var("TACHYON_TEST_DATABASE_URL") {
        Ok(u) if !u.is_empty() => u,
        _ => {
            eprintln!("SKIP: TACHYON_TEST_DATABASE_URL not set");
            return;
        }
    };
    if !have_ffmpeg()
        || std::process::Command::new("python3")
            .arg("--version")
            .output()
            .is_err()
    {
        eprintln!("SKIP: needs ffmpeg and python3");
        return;
    }
    let opts = PgConnectOptions::from_str(&url).unwrap();
    let admin = match PgPoolOptions::new()
        .max_connections(2)
        .connect_with(opts.clone())
        .await
    {
        Ok(p) => p,
        Err(e) => {
            eprintln!("SKIP: {e}");
            return;
        }
    };
    let name = format!("tachyon_yt_{}", std::process::id());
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

    // the stand-in yt-dlp and the media it points at
    let tmp = tempfile::tempdir().unwrap();
    let tools = tmp.path().join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    let exe = tools.join("yt-dlp");
    std::fs::write(&exe, FAKE).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let v = make(
        tmp.path(),
        "v.mp4",
        &[
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=320x240:rate=25:duration=20",
            "-c:v",
            "libx264",
            "-g",
            "50",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
        ],
    );
    let a = make(
        tmp.path(),
        "a.m4a",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=duration=20",
            "-c:a",
            "aac",
            "-movflags",
            "+faststart",
        ],
    );
    std::fs::write(tools.join("vlen"), v.len().to_string()).unwrap();
    std::fs::write(tools.join("alen"), a.len().to_string()).unwrap();
    let mock = Router::new()
        .route("/videoplayback", get(googlevideo))
        .with_state(Arc::new((v, a)));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, mock).await.unwrap() });
    std::fs::write(
        tools.join("mock_url"),
        format!("http://127.0.0.1:{port}/videoplayback"),
    )
    .unwrap();

    let yt = tachyon_youtube::YouTube::new(tachyon_youtube::YouTubeConfig {
        ffmpeg: "ffmpeg".into(),
        work_dir: tmp.path().join("work"),
        tools_dir: tools.clone(),
        encoder: "libx264".into(),
        max_sessions: 4,
    })
    .await
    .unwrap();
    let state = ApiState::new(
        cat.clone(),
        Tokens::new(b"test-key".to_vec(), 3600),
        Arc::new(Hooks),
    )
    .with_youtube(yt);
    let mut t = T {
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
    let pool = t.cat.pool().clone();

    // signed out: YouTube asks for a sign-in
    let (s, st) = t.call("GET", "/youtube/status", None).await;
    assert_eq!(s, StatusCode::OK, "{st}");
    assert_eq!(st["enabled"], true);
    assert_eq!(st["available"], false);
    assert_eq!(st["needsSignIn"], true);
    assert_eq!(st["ytdlp"]["version"], "2099.01.01");
    let (s, e) = t.call("GET", "/youtube/home", None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(e["error"]["code"], "youtube_sign_in");

    // bad and signed-out cookies are refused
    let (s, _) = t
        .call("POST", "/youtube/link", Some(json!({"cookies": "hello"})))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, e) = t
        .call(
            "POST",
            "/youtube/link",
            Some(json!({"cookies": cookie("expired")})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(e["error"]["message"]
        .as_str()
        .unwrap()
        .contains("signed out or expired"));

    // signing in keeps the refreshed cookies, and never returns them
    let (s, st) = t
        .call(
            "POST",
            "/youtube/link",
            Some(json!({"cookies": cookie("good")})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{st}");
    assert_eq!(st["signedIn"], true);
    assert_eq!(st["account"], "profile");
    assert!(!st.to_string().contains("refreshed") && !st.to_string().contains("good"));
    let saved: String = sqlx::query_scalar("SELECT cookies FROM youtube_links")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(saved.contains("SID\trefreshed"));
    // the refreshed ones are what yt-dlp gets now ("good" is gone): put "good" back for the rest
    sqlx::query("UPDATE youtube_links SET cookies = $1")
        .bind(cookie("good"))
        .execute(&pool)
        .await
        .unwrap();

    let (s, home) = t.call("GET", "/youtube/home", None).await;
    assert_eq!(s, StatusCode::OK, "{home}");
    assert_eq!(home["subscriptions"]["items"].as_array().unwrap().len(), 2);
    assert_eq!(
        home["subscriptions"]["items"][0]["thumbnail"],
        "https://i.ytimg.com/vi/aqz-KE-bpKQ/hq720.jpg"
    );
    assert_eq!(home["recommended"]["items"][0]["id"], "ddddddddddd");
    assert_eq!(home["recommendedBy"], "youtube");
    let (s, _) = t
        .call(
            "POST",
            "/youtube/not-interested",
            Some(json!({"videoId": "bbbbbbbbbbb"})),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = t
        .call(
            "POST",
            "/youtube/not-interested",
            Some(json!({"videoId": "../x"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, r) = t.call("GET", "/youtube/search?q=bunny", None).await;
    assert_eq!(r["items"][0]["title"], "Search hit");
    let (_, c) = t
        .call("GET", "/youtube/channel/UCSJ4gkVC6NrvII8umztf0Ow", None)
        .await;
    assert_eq!(c["channel"]["name"], "Blender");
    assert_eq!(c["channel"]["subscribers"], 5);
    let (s, _) = t.call("GET", "/youtube/channel/not-a-channel", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = t.call("GET", "/youtube/feed/nope", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // playing
    let (s, p) = t
        .call("POST", "/youtube/videos/aqz-KE-bpKQ/play", Some(json!({})))
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(p["startMs"], 0);
    assert_eq!(p["durationMs"], 600_000);
    assert_eq!(p["video"]["title"], "Bunny");
    let hls = p["url"]
        .as_str()
        .unwrap()
        .trim_start_matches("/api/v1")
        .to_string();
    let saved_token = std::mem::take(&mut t.token);
    let (s, pl) = t.call("GET", &hls, None).await; // no token: the session id is the credential
    t.token = saved_token;
    assert_eq!(s, StatusCode::OK);
    assert!(pl
        .as_str()
        .unwrap()
        .starts_with("#EXTM3U\n#EXT-X-START:TIME-OFFSET=0.000"));
    let (s, _) = t
        .call("GET", &hls.replace("index.m3u8", "../x"), None)
        .await;
    assert_ne!(s, StatusCode::OK);

    // it was added to the account's YouTube history
    let mut marked = String::new();
    for _ in 0..50 {
        marked = std::fs::read_to_string(tools.join("marked.log")).unwrap_or_default();
        if !marked.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(marked.contains("aqz-KE-bpKQ"));

    // progress → Continue watching → resume
    let (s, _) = t
        .call(
            "POST",
            "/youtube/videos/aqz-KE-bpKQ/progress",
            Some(json!({"positionS": 120.0})),
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, home) = t.call("GET", "/youtube/home", None).await;
    assert_eq!(home["continue"][0]["id"], "aqz-KE-bpKQ");
    assert_eq!(home["continue"][0]["positionS"], 120.0);
    assert_eq!(home["subscriptions"]["items"][0]["positionS"], 120.0);
    let (s, p2) = t
        .call("POST", "/youtube/videos/aqz-KE-bpKQ/play", None)
        .await;
    assert_eq!(s, StatusCode::OK, "{p2}");
    // asked for 117 s; the test media is 20 s long, so it starts near its end
    assert!(p2["startMs"].as_i64().unwrap() > 10_000, "{p2}");
    let sid = p2["id"].as_str().unwrap();
    // an admin stops it from Now Playing: listed with who and what, the ffmpeg ends, the viewer is told
    let (_, now) = t.call("GET", "/admin/sessions", None).await;
    let e = now["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == sid)
        .unwrap_or_else(|| panic!("{now}"));
    assert_eq!(
        (e["kind"].as_str(), e["title"].as_str()),
        (Some("youtube"), Some("Bunny"))
    );
    let (s, v) = t
        .call(
            "POST",
            &format!("/admin/sessions/{sid}/stop"),
            Some(json!({"message": "Maintenance"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["streams"][0]["kind"], "youtube");
    let (_, now) = t.call("GET", "/admin/sessions", None).await;
    assert!(
        now["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["id"] != sid),
        "{now}"
    );
    let (s, e) = t
        .call(
            "POST",
            "/youtube/videos/aqz-KE-bpKQ/progress",
            Some(json!({"positionS": 130.0})),
        )
        .await;
    assert_eq!(s, StatusCode::GONE, "{e}");
    assert_eq!(e["error"]["code"], "stream_stopped");
    assert_eq!(e["error"]["message"], "Maintenance");
    let hls2 = p2["url"].as_str().unwrap().trim_start_matches("/api/v1");
    let (s, e) = t.call("GET", hls2, None).await;
    assert_eq!(s, StatusCode::GONE, "{e}");
    assert_eq!(e["error"]["code"], "stream_stopped");
    // playing it again is a new stream: progress works again
    let (s, p3) = t
        .call("POST", "/youtube/videos/aqz-KE-bpKQ/play", None)
        .await;
    assert_eq!(s, StatusCode::OK, "{p3}");
    let sid = p3["id"].as_str().unwrap();
    let (s, _) = t
        .call("POST", &format!("/youtube/sessions/{sid}/stop"), None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, done) = t
        .call(
            "POST",
            "/youtube/videos/aqz-KE-bpKQ/progress",
            Some(json!({"positionS": 590.0})),
        )
        .await;
    assert_eq!(done, Value::String(String::new()));
    let (_, cont) = t.call("GET", "/youtube/continue", None).await;
    assert_eq!(cont["items"].as_array().unwrap().len(), 0);

    // the admin's account serves profiles without their own
    let (s, st) = t.call("DELETE", "/youtube/link", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(st["account"], Value::Null);
    // no account at all (allowed by the admin): Tachyon builds Recommended itself
    t.call(
        "PUT",
        "/admin/youtube",
        Some(json!({"allowWithoutAccount": true})),
    )
    .await;
    let (s, home) = t.call("GET", "/youtube/home", None).await;
    assert_eq!(s, StatusCode::OK, "{home}");
    assert_eq!(home["recommendedBy"], "tachyon");
    let ids: Vec<&str> = home["recommended"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["id"].as_str())
        .collect();
    assert!(ids.contains(&"ccccccccccc"), "{home}");
    assert!(!ids.contains(&"aqz-KE-bpKQ"), "already watched: {home}");
    assert!(!ids.contains(&"bbbbbbbbbbb"), "not interested: {home}");
    t.call(
        "PUT",
        "/admin/youtube",
        Some(json!({"allowWithoutAccount": false})),
    )
    .await;
    let (s, adm) = t
        .call(
            "POST",
            "/admin/youtube/account",
            Some(json!({"cookies": cookie("good")})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{adm}");
    assert!(adm["serverAccount"]["linkedAt"].is_string());
    assert!(!adm.to_string().contains("SID"));
    let (_, st) = t.call("GET", "/youtube/status", None).await;
    assert_eq!(st["account"], "server");
    assert_eq!(st["available"], true);
    let (s, _) = t.call("GET", "/youtube/feed/subscriptions", None).await;
    assert_eq!(s, StatusCode::OK);

    // the server's account: YouTube history only when the admin says so
    let lines = |p: &std::path::Path| {
        std::fs::read_to_string(p)
            .unwrap_or_default()
            .lines()
            .count()
    };
    let marked_before = lines(&tools.join("marked.log"));
    let (s, p) = t
        .call(
            "POST",
            "/youtube/videos/aqz-KE-bpKQ/play",
            Some(json!({"restart": true})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    t.call(
        "POST",
        &format!("/youtube/sessions/{}/stop", p["id"].as_str().unwrap()),
        None,
    )
    .await;
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    assert_eq!(
        lines(&tools.join("marked.log")),
        marked_before,
        "the server's account is left alone by default"
    );
    t.call(
        "PUT",
        "/admin/youtube",
        Some(json!({"markWatchedServer": true})),
    )
    .await;
    let (_, st) = t.call("GET", "/youtube/status", None).await;
    assert_eq!(st["markWatched"], true);
    let (s, p) = t
        .call(
            "POST",
            "/youtube/videos/aqz-KE-bpKQ/play",
            Some(json!({"restart": true})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{p}");
    t.call(
        "POST",
        &format!("/youtube/sessions/{}/stop", p["id"].as_str().unwrap()),
        None,
    )
    .await;
    let mut n = 0;
    for _ in 0..50 {
        n = lines(&tools.join("marked.log"));
        if n > marked_before {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(n, marked_before + 1);

    // an expired server account is noted for everyone to see
    sqlx::query("UPDATE youtube_server_account SET cookies = $1")
        .bind(cookie("expired"))
        .execute(&pool)
        .await
        .unwrap();
    let (s, e) = t.call("GET", "/youtube/feed/liked", None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(e["error"]["code"], "youtube_signed_out");
    let (_, st) = t.call("GET", "/youtube/status", None).await;
    assert!(st["error"].as_str().unwrap().contains("expired"));

    // rating-limited profiles don't get YouTube unless allowed
    sqlx::query("UPDATE profiles SET max_rating = 'PG'")
        .execute(&pool)
        .await
        .unwrap();
    let (_, st) = t.call("GET", "/youtube/status", None).await;
    assert_eq!(st["restricted"], true);
    assert_eq!(st["available"], false);
    let (s, _) = t.call("GET", "/youtube/search?q=x", None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, adm) = t
        .call(
            "PUT",
            "/admin/youtube",
            Some(json!({"allowRestricted": true, "maxHeight": 9999})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(adm["options"]["allowRestricted"], true);
    assert_eq!(adm["options"]["maxHeight"], 2160);
    let (_, st) = t.call("GET", "/youtube/status", None).await;
    assert_eq!(st["restricted"], false);

    // turned off
    t.call("PUT", "/admin/youtube", Some(json!({"enabled": false})))
        .await;
    let (s, _) = t.call("GET", "/youtube/home", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    t.cat.pool().close().await;
    let _ = sqlx::query(&format!("DROP DATABASE IF EXISTS {} WITH (FORCE)", t.name))
        .execute(&t.admin)
        .await;
}
