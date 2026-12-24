//! Live TV and DVR end to end: a fake HDHomeRun tuner (lineup, XMLTV, an MPEG-TS stream made by
//! ffmpeg) behind the real routes and Postgres (`TACHYON_TEST_DATABASE_URL`; skipped without it,
//! and the ffmpeg tests are skipped when ffmpeg is missing).

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use chrono::{Duration as D, Utc};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use tachyon_api::{auth::Tokens, router, ApiState, MediaHooks};
use tachyon_catalog::Catalog;
use tachyon_livetv::{LiveConfig, LiveTv, RecordingSink, Settings};
use tachyon_playback::ffmpeg::FfmpegConfig;
use tokio::io::AsyncReadExt;
use tower::ServiceExt;

static N: AtomicU32 = AtomicU32::new(0);

struct Hooks;
impl MediaHooks for Hooks {
    fn is_ready(&self, _: &str, _: &str) -> bool {
        false
    }
}

#[derive(Default)]
struct Sink(Mutex<Vec<String>>);
#[async_trait::async_trait]
impl RecordingSink for Sink {
    async fn recorded(&self, rel: &str, _size: u64) {
        self.0.lock().unwrap().push(rel.to_string());
    }
    async fn removed(&self, rel: &str) {
        self.0.lock().unwrap().retain(|p| p != rel);
    }
}

fn have_ffmpeg() -> bool {
    std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok()
}

fn ts(t: chrono::DateTime<Utc>) -> String {
    t.format("%Y%m%d%H%M%S +0000").to_string()
}

/// A tuner emulating an HDHomeRun: two channels, a guide around now, and a live TS stream.
async fn fake_tuner() -> String {
    let now = Utc::now();
    let prog = |ch: &str, a: i64, b: i64, title: &str, ep: &str, new: bool| {
        format!(
            "<programme start=\"{}\" stop=\"{}\" channel=\"{ch}\"><title>{title}</title><sub-title>Sub {ep}</sub-title><desc>About {title}</desc><category>Drama</category><episode-num system=\"onscreen\">{ep}</episode-num>{}</programme>",
            ts(now + D::minutes(a)),
            ts(now + D::minutes(b)),
            if new { "<new/>" } else { "" }
        )
    };
    let xml = format!(
        "<tv><channel id=\"one.au\"><display-name>One</display-name></channel><channel id=\"two.au\"><display-name>Two HD</display-name></channel>{}{}{}{}{}</tv>",
        prog("one.au", -30, 30, "Show A", "S01E01", true),
        prog("one.au", 30, 90, "Show B", "S01E01", false),
        prog("one.au", 90, 150, "Show A", "S01E02", true),
        prog("two.au", -30, 30, "Other", "S01E01", false),
        prog("two.au", 30, 90, "Two Show", "S01E01", false),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let lineup = json!([
        {"GuideNumber": "1", "GuideName": "One", "URL": format!("{base}/stream/1"), "HD": 1, "lineupIdentifier": "one.au"},
        {"GuideNumber": "2", "GuideName": "Two", "URL": format!("{base}/stream/2"), "HD": 0, "Logo": format!("{base}/logo/2.png")},
    ]);
    let app = Router::new()
        .route(
            "/discover.json",
            get(|| async { axum::Json(json!({"TunerCount": 1, "DeviceID": "TEST"})) }),
        )
        .route(
            "/lineup.json",
            get(move || {
                let l = lineup.clone();
                async move { axum::Json(l) }
            }),
        )
        .route(
            "/epg.xml",
            get(move || {
                let x = xml.clone();
                async move { x }
            }),
        )
        // a reachable logo, so the server's logo check keeps advertising it
        .route(
            "/logo/2.png",
            get(|| async {
                (
                    [(axum::http::header::CONTENT_TYPE, "image/png")],
                    vec![0x89u8, b'P', b'N', b'G', 13, 10, 26, 10],
                )
            }),
        )
        .route(
            "/stream/:n",
            get(|| async {
                let mut child = tokio::process::Command::new("ffmpeg")
                    .args([
                        "-loglevel",
                        "error",
                        "-re",
                        "-f",
                        "lavfi",
                        "-i",
                        "testsrc=size=320x240:rate=25",
                        "-f",
                        "lavfi",
                        "-i",
                        "sine=frequency=440",
                        "-c:v",
                        "libx264",
                        "-preset",
                        "ultrafast",
                        "-g",
                        "25",
                        "-pix_fmt",
                        "yuv420p",
                        "-c:a",
                        "aac",
                        "-f",
                        "mpegts",
                        "-",
                    ])
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::null())
                    .kill_on_drop(true)
                    .spawn()
                    .unwrap();
                let out = child.stdout.take().unwrap();
                let stream = futures::stream::unfold((out, child), |(mut out, child)| async move {
                    let mut buf = vec![0u8; 32 * 1024];
                    match out.read(&mut buf).await {
                        Ok(n) if n > 0 => {
                            buf.truncate(n);
                            Some((
                                Ok::<_, std::io::Error>(bytes::Bytes::from(buf)),
                                (out, child),
                            ))
                        }
                        _ => None,
                    }
                });
                ([("content-type", "video/mp2t")], Body::from_stream(stream)).into_response()
            }),
        );
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    base
}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: String,
    tv: Arc<LiveTv>,
    sink: Arc<Sink>,
    rec_dir: tempfile::TempDir,
    _work: tempfile::TempDir,
}

macro_rules! t {
    ($($a:tt)*) => {
        match T::new($($a)*).await {
            Some(t) => t,
            None => return,
        }
    };
}

impl T {
    async fn new(ffmpeg: bool, recordings: bool) -> Option<Self> {
        let url = match std::env::var("TACHYON_TEST_DATABASE_URL") {
            Ok(u) if !u.is_empty() => u,
            _ => {
                eprintln!("SKIP: TACHYON_TEST_DATABASE_URL not set");
                return None;
            }
        };
        if ffmpeg && !have_ffmpeg() {
            eprintln!("SKIP: ffmpeg not installed");
            return None;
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
                return None;
            }
        };
        let name = format!(
            "tachyon_tv_{}_{}",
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
        let cat = Catalog::from_pool(pool.clone());
        cat.migrate().await.unwrap();
        let rec_dir = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let sink = Arc::new(Sink::default());
        let settings = Settings {
            recordings_dir: recordings.then(|| rec_dir.path().to_path_buf()),
            pad_before_secs: 0,
            pad_after_secs: 0,
            ..Default::default()
        };
        let mut live = LiveConfig::new(
            FfmpegConfig::software("ffmpeg"),
            "ffprobe".into(),
            work.path().to_path_buf(),
        );
        live.run_grace = Duration::from_millis(200);
        let tv = Arc::new(LiveTv::new(
            pool,
            settings,
            ffmpeg.then_some(live),
            Some(sink.clone() as Arc<dyn RecordingSink>),
        ));
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"k".to_vec(), 3600),
            Arc::new(Hooks),
        )
        .with_livetv(tv.clone());
        let app = Router::new().nest("/api/v1", router(state));
        let mut t = Self {
            app,
            cat,
            admin,
            name,
            token: String::new(),
            tv,
            sink,
            rec_dir,
            _work: work,
        };
        let (s, v) = t
            .call(
                "POST",
                "/auth/setup",
                Some(json!({"username": "joe", "password": "correct horse"})),
            )
            .await;
        assert_eq!(s, StatusCode::OK, "{v}");
        t.token = v["token"].as_str().unwrap().into();
        Some(t)
    }

    async fn finish(self) {
        if let Some(l) = self.tv.core().live.clone() {
            l.stop_all().await;
        }
        self.cat.pool().close().await;
        let _ = sqlx::query(&format!(
            "DROP DATABASE IF EXISTS {} WITH (FORCE)",
            self.name
        ))
        .execute(&self.admin)
        .await;
    }

    async fn raw(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        auth: bool,
    ) -> (StatusCode, bytes::Bytes) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if auth {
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
        (
            res.status(),
            res.into_body().collect().await.unwrap().to_bytes(),
        )
    }

    async fn call(&self, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (s, b) = self.raw(method, path, body, true).await;
        (
            s,
            if b.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice(&b).unwrap_or(Value::Null)
            },
        )
    }

    async fn ok(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        let (s, v) = self.call(method, path, body).await;
        assert!(s.is_success(), "{method} {path}: {s} {v}");
        v
    }

    /// Adds the fake tuner and refreshes it; returns its id.
    async fn add_tuner(&self, base: &str) -> String {
        let v = self
            .ok(
                "POST",
                "/admin/livetv/tuners",
                Some(json!({"name": "Fake", "kind": "hdhomerun", "url": base})),
            )
            .await;
        let id = v["id"].as_str().unwrap().to_string();
        let r = self
            .ok(
                "POST",
                &format!("/admin/livetv/tuners/{id}/refresh?wait=true"),
                None,
            )
            .await;
        assert!(r["items"][0]["error"].is_null(), "{r}");
        id
    }
}

#[tokio::test]
async fn tuner_refresh_channels_and_guide() {
    let t = t!(false, true);
    let base = fake_tuner().await;
    let id = t.add_tuner(&base).await;

    let tuners = t.ok("GET", "/admin/livetv/tuners", None).await;
    assert_eq!(tuners["items"][0]["tunerCount"], 1, "from discover.json");
    assert_eq!(tuners["items"][0]["channelCount"], 2);
    assert_eq!(tuners["items"][0]["programmeCount"], 5);
    assert!(tuners["items"][0]["lastError"].is_null());

    let ch = t.ok("GET", "/livetv/channels?nowNext=true", None).await;
    let items = ch["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["number"], "1");
    assert_eq!(items[0]["now"]["title"], "Show A");
    assert_eq!(items[0]["next"]["title"], "Show B");
    assert_eq!(items[1]["name"], "Two");
    assert_eq!(
        items[1]["now"]["title"], "Other",
        "matched by display name 'Two HD'"
    );
    assert_eq!(items[1]["logo"], format!("{base}/logo/2.png"));
    assert!(
        items[0].get("streamUrl").is_none(),
        "the tuner URL stays server side"
    );

    // guide window, indexed by channel
    let c1 = items[0]["id"].as_str().unwrap();
    let start = (Utc::now() - D::hours(1)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let end = (Utc::now() + D::hours(4)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let g = t
        .ok(
            "GET",
            &format!("/livetv/guide?start={start}&end={end}&channelIds={c1}"),
            None,
        )
        .await;
    assert_eq!(g["channels"].as_array().unwrap().len(), 1);
    assert_eq!(g["channels"][0]["programmes"].as_array().unwrap().len(), 3);
    assert_eq!(g["channels"][0]["programmes"][0]["episodeNum"], "S01E01");
    assert_eq!(g["channels"][0]["programmes"][0]["isNew"], true);
    let all = t
        .ok(
            "GET",
            &format!("/livetv/guide?start={start}&end={end}"),
            None,
        )
        .await;
    assert_eq!(all["channels"].as_array().unwrap().len(), 2);
    let (s, _) = t
        .call(
            "GET",
            &format!("/livetv/guide?start={end}&end={start}"),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let nn = t.ok("GET", "/livetv/now", None).await;
    assert_eq!(nn["items"].as_array().unwrap().len(), 2);

    // favourites are per profile
    let f = t
        .ok("PUT", &format!("/livetv/channels/{c1}/favourite"), None)
        .await;
    assert_eq!(f["favourite"], true);
    assert_eq!(
        t.ok("GET", "/livetv/channels?favourites=true", None).await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    t.ok("DELETE", &format!("/livetv/channels/{c1}/favourite"), None)
        .await;
    assert_eq!(
        t.ok("GET", "/livetv/channels?favourites=true", None).await["items"]
            .as_array()
            .unwrap()
            .len(),
        0
    );

    // a second refresh keeps programme ids and does not duplicate
    let before = t
        .ok(
            "GET",
            &format!("/livetv/guide?start={start}&end={end}&channelIds={c1}"),
            None,
        )
        .await;
    t.ok(
        "POST",
        &format!("/admin/livetv/tuners/{id}/refresh?wait=true"),
        None,
    )
    .await;
    let after = t
        .ok(
            "GET",
            &format!("/livetv/guide?start={start}&end={end}&channelIds={c1}"),
            None,
        )
        .await;
    assert_eq!(
        before["channels"][0]["programmes"],
        after["channels"][0]["programmes"]
    );

    // how reliably it starts: none until tried, then a score the lists carry
    assert!(t.ok("GET", &format!("/livetv/channels/{c1}"), None).await["health"].is_null());
    let cid: i64 = c1.parse().unwrap();
    use tachyon_api::chanhealth::{record, Source};
    record(t.cat.pool(), cid, true, Source::Play, None).await;
    record(
        t.cat.pool(),
        cid,
        false,
        Source::Check,
        Some("answered 404"),
    )
    .await;
    let h = t.ok("GET", &format!("/livetv/channels/{c1}"), None).await["health"].clone();
    assert_eq!(h["samples"], 2, "{h}");
    let score = h["score"].as_f64().unwrap();
    assert!(score > 0.6 && score < 0.8, "{h}");
    assert_eq!(h["label"], "Usually works");
    let listed = t.ok("GET", "/livetv/channels", None).await;
    assert!(
        listed["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == c1 && c["health"]["samples"] == 2),
        "{listed}"
    );
    // a virtual or unknown channel isn't tracked
    record(t.cat.pool(), 987_654, true, Source::Play, None).await;

    // disabling a channel hides it; admin API
    t.ok(
        "PATCH",
        &format!("/admin/livetv/channels/{c1}"),
        Some(json!({"enabled": false})),
    )
    .await;
    assert_eq!(
        t.ok("GET", "/livetv/channels", None).await["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // validation and unauthenticated access
    let (s, _) = t
        .call(
            "POST",
            "/admin/livetv/tuners",
            Some(json!({"name": "x", "kind": "m3u", "url": "ftp://nope"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = t
        .call(
            "POST",
            "/admin/livetv/tuners",
            Some(json!({"name": "Fake", "kind": "m3u", "url": "http://x/y.m3u"})),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = t.raw("GET", "/livetv/channels", None, false).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    t.ok("DELETE", &format!("/admin/livetv/tuners/{id}"), None)
        .await;
    assert_eq!(
        t.ok("GET", "/livetv/channels", None).await["items"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    t.finish().await;
}

#[tokio::test]
async fn channels_that_keep_failing_at_the_source_go_down_and_come_back() {
    use tachyon_api::chanhealth::{record, Source, DOWN_AFTER};
    let t = t!(false, false);
    let base = fake_tuner().await;
    t.add_tuner(&base).await;
    let ch = t.ok("GET", "/livetv/channels?nowNext=true", None).await;
    let items = ch["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    let (c1, c2) = (
        items[0]["id"].as_str().unwrap().to_owned(),
        items[1]["id"].as_str().unwrap().to_owned(),
    );
    let (id1, id2): (i64, i64) = (c1.parse().unwrap(), c2.parse().unwrap());
    let pool = t.cat.pool();
    let ids = |v: &Value| -> Vec<String> {
        v["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let start = (Utc::now() - D::hours(1)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let end = (Utc::now() + D::hours(4)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let guide_ids = |v: &Value| -> Vec<String> {
        v["channels"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["channelId"].as_str().unwrap().to_owned())
            .collect()
    };
    let g = t
        .ok(
            "GET",
            &format!("/livetv/guide?start={start}&end={end}"),
            None,
        )
        .await;
    assert!(guide_ids(&g).contains(&c1));

    // failures that are not the source's fault (a full tuner, our own fault) never count
    for _ in 0..(DOWN_AFTER + 2) {
        record(
            pool,
            id1,
            false,
            Source::Play,
            Some("every tuner is in use"),
        )
        .await;
        record(
            pool,
            id1,
            false,
            Source::Play,
            Some("Error initializing filter 'aresample'"),
        )
        .await;
    }
    t.tv.forget_channels();
    assert!(ids(&t.ok("GET", "/livetv/channels", None).await).contains(&c1));

    // two source failures: still listed; the third marks it down and hides it everywhere
    let why = "Sports Grid (tcl): ffmpeg exited (exit status: 8) before the stream started: Error opening input: Server returned 403 Forbidden";
    for _ in 0..(DOWN_AFTER - 1) {
        record(pool, id1, false, Source::Play, Some(why)).await;
    }
    t.tv.forget_channels();
    assert!(ids(&t.ok("GET", "/livetv/channels", None).await).contains(&c1));
    record(
        pool,
        id1,
        false,
        Source::Check,
        Some("answered 404 Not Found"),
    )
    .await;
    t.tv.forget_channels();
    let list = t.ok("GET", "/livetv/channels?nowNext=true", None).await;
    assert_eq!(
        ids(&list),
        vec![c2.clone()],
        "the down channel is left out of the list"
    );
    assert_eq!(list["total"], 1);
    let g = t
        .ok(
            "GET",
            &format!("/livetv/guide?start={start}&end={end}"),
            None,
        )
        .await;
    assert!(!guide_ids(&g).contains(&c1), "and out of the guide: {g}");
    assert!(guide_ids(&g).contains(&c2));
    let now = t.ok("GET", "/livetv/now", None).await;
    assert!(!now["items"]
        .as_array()
        .unwrap()
        .iter()
        .any(|n| n["channelId"] == c1.as_str()));
    // the other channel is untouched; the admin sees the down one and why
    let down = t.ok("GET", "/admin/livetv/down-channels", None).await;
    let items = down["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{down}");
    assert_eq!(items[0]["id"], c1.as_str());
    assert_eq!(items[0]["timesDown"], 1);
    assert!(items[0]["lastError"].as_str().unwrap().contains("404"));
    let until: chrono::DateTime<Utc> = items[0]["downUntil"].as_str().unwrap().parse().unwrap();
    assert!(
        until > Utc::now() + D::minutes(55) && until < Utc::now() + D::minutes(65),
        "an hour first"
    );
    // it can still be played by id (that is how a recheck, or a deep link, works)
    t.ok("GET", &format!("/livetv/channels/{c1}"), None).await;

    // more failures while down don't stretch it; one that works brings it back at once
    record(
        pool,
        id1,
        false,
        Source::Check,
        Some("answered 404 Not Found"),
    )
    .await;
    let (n, until2): (i32, chrono::DateTime<Utc>) = sqlx::query_as(
        "SELECT down_count, down_until FROM tv_channel_health WHERE channel_id = $1",
    )
    .bind(id1)
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!((n, until2), (1, until));
    record(pool, id1, true, Source::Check, None).await;
    t.tv.forget_channels();
    assert_eq!(ids(&t.ok("GET", "/livetv/channels", None).await).len(), 2);
    assert!(
        t.ok("GET", "/admin/livetv/down-channels", None).await["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // time is up while still failing: it is down again, for longer (2 hours)
    for _ in 0..DOWN_AFTER {
        record(
            pool,
            id2,
            false,
            Source::Play,
            Some("no answer within 30 s"),
        )
        .await;
    }
    sqlx::query("UPDATE tv_channel_health SET down_until = now() - interval '1 minute' WHERE channel_id = $1")
        .bind(id2)
        .execute(pool)
        .await
        .unwrap();
    t.tv.forget_channels();
    assert!(
        ids(&t.ok("GET", "/livetv/channels", None).await).contains(&c2),
        "back for another try"
    );
    record(
        pool,
        id2,
        false,
        Source::Play,
        Some("no answer within 30 s"),
    )
    .await;
    let again: chrono::DateTime<Utc> =
        sqlx::query_scalar("SELECT down_until FROM tv_channel_health WHERE channel_id = $1")
            .bind(id2)
            .fetch_one(pool)
            .await
            .unwrap();
    assert!(
        again > Utc::now() + D::minutes(115) && again < Utc::now() + D::minutes(125),
        "{again}"
    );

    // channels already "Not working" when this shipped start down for an hour
    sqlx::query("UPDATE tv_channel_health SET fail_streak = 0, down_count = 0, down_until = NULL, score = 0.05, last_ok = NULL, last_fail = now() - interval '1 day'")
        .execute(pool)
        .await
        .unwrap();
    let file = include_str!("../../catalog/migrations/1820_channel_down.sql");
    let from = file.find("UPDATE tv_channel_health").unwrap();
    let stmt = &file[from..from + file[from..].find(';').unwrap()];
    sqlx::query(stmt).execute(pool).await.unwrap();
    let down = t.ok("GET", "/admin/livetv/down-channels", None).await;
    assert_eq!(down["items"].as_array().unwrap().len(), 2, "{down}");
    t.finish().await;
}

#[tokio::test]
async fn m3u_tuner_with_xmltv_url() {
    let t = t!(false, false);
    let base = fake_tuner().await;
    // an M3U whose tvg-ids are the XMLTV ids of the fake guide
    let m3u_app = Router::new().route("/p.m3u", get(|| async { "#EXTM3U\n#EXTINF:-1 tvg-id=\"one.au\" tvg-chno=\"5\" tvg-logo=\"http://l/1.png\" group-title=\"G\",Channel One\nhttp://127.0.0.1:1/a\n#EXTINF:-1 tvg-id=\"zzz\",No Guide\nhttp://127.0.0.1:1/b\n" }));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let m3u = format!("http://{}/p.m3u", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, m3u_app).await.unwrap() });
    let v = t.ok("POST", "/admin/livetv/tuners", Some(json!({"name": "Tunarr", "kind": "m3u", "url": m3u, "xmltvUrl": format!("{base}/epg.xml"), "tunerCount": 3}))).await;
    let id = v["id"].as_str().unwrap();
    assert_eq!(v["tunerCount"], 3);
    t.ok(
        "POST",
        &format!("/admin/livetv/tuners/{id}/refresh?wait=true"),
        None,
    )
    .await;
    let ch = t.ok("GET", "/livetv/channels?nowNext=true", None).await;
    let items = ch["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(
        items[0]["number"], "2",
        "numbers sort numerically; a channel without tvg-chno gets its position"
    );
    assert!(items[0]["now"].is_null());
    assert_eq!(items[1]["number"], "5");
    assert_eq!(items[1]["now"]["title"], "Show A");
    assert_eq!(items[1]["logo"], "http://l/1.png");
    assert_eq!(items[1]["groupTitle"], "G");
    // no recordings_dir: scheduling says so
    let pid = items[1]["next"]["id"].as_str().unwrap();
    let (s, _) = t
        .call(
            "POST",
            "/livetv/recordings",
            Some(json!({"programmeId": pid})),
        )
        .await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
    t.finish().await;
}

#[tokio::test]
async fn adds_playlist_links_in_bulk() {
    let t = t!(false, false);
    let app = Router::new()
        .route(
            "/Kids/playlist.m3u8",
            get(|| async { "\u{feff}#EXTM3U\n#EXTINF:-1,Kids One\nhttp://127.0.0.1:1/k\n" }),
        )
        .route(
            "/news.m3u",
            get(|| async {
                "#EXTM3U x-tvg-url=\"http://g/e.xml\"\n#EXTINF:-1,News\nhttp://127.0.0.1:1/n\n"
            }),
        )
        .route(
            "/page.html",
            get(|| async { "<html>not a playlist</html>" }),
        );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let h = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let text = format!(
        "# my playlists\n{h}/Kids/playlist.m3u8\nWorld news: {h}/news.m3u {h}/guide.xml\n{h}/page.html\n{h}/missing.m3u\nftp://x/y.m3u\n"
    );
    let (s, v) = t
        .call(
            "POST",
            "/admin/livetv/tuners/playlists",
            Some(json!({ "text": text })),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let items = v["items"].as_array().unwrap();
    assert_eq!(items.len(), 4, "{v}");
    // named after the folder (playlist.m3u8 says nothing); the guide given on the line is kept
    assert_eq!(items[0]["name"], "Kids");
    assert!(items[0]["tunerId"].is_string(), "{v}");
    assert_eq!(items[1]["name"], "World news");
    assert!(items[1]["tunerId"].is_string(), "{v}");
    assert!(
        items[2]["error"].as_str().unwrap().contains("isn't an M3U"),
        "{v}"
    );
    assert!(items[3]["error"].as_str().unwrap().contains("404"), "{v}");
    let tuners = t.ok("GET", "/admin/livetv/tuners", None).await;
    let list = tuners["items"]
        .as_array()
        .or(tuners.as_array())
        .unwrap()
        .clone();
    let news = list.iter().find(|x| x["name"] == "World news").unwrap();
    assert_eq!(news["kind"], "m3u");
    assert_eq!(news["xmltvUrl"], format!("{h}/guide.xml"));
    // again: the same links are already tuners; a new link with a taken name gets a number
    let again = t
        .ok("POST", "/admin/livetv/tuners/playlists", Some(json!({ "items": [{ "url": format!("{h}/news.m3u") }, { "url": format!("{h}/Kids/playlist.m3u8?v=2") }] })))
        .await;
    assert!(
        again["items"][0]["error"]
            .as_str()
            .unwrap()
            .contains("already added, as World news"),
        "{again}"
    );
    assert_eq!(again["items"][1]["name"], "Kids 2");
    let (s, _) = t
        .call(
            "POST",
            "/admin/livetv/tuners/playlists",
            Some(json!({ "text": "nothing here" })),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    t.finish().await;
}

#[tokio::test]
async fn a_big_world_playlist_is_one_network_with_categories_and_pages() {
    let t = t!(false, false);
    // 130 channels as iptv-org writes them: several categories in one group, "Undefined",
    // and names that look Australian
    let mut m3u = String::from("#EXTM3U\n");
    for i in 0..130 {
        let (name, group) = match i {
            0 => ("ABC 7 Chicago".to_string(), "News"),
            1 => ("Nine Live".to_string(), "Undefined"),
            n if n % 3 == 0 => (format!("Toon {n}"), "Animation;Kids"),
            n if n % 3 == 1 => (format!("World News {n}"), "News"),
            n => (format!("Film {n}"), "Movies;Classic"),
        };
        m3u.push_str(&format!("#EXTINF:-1 tvg-id=\"c{i}\" group-title=\"{group}\",{name}\nhttp://127.0.0.1:1/{i}.m3u8\n"));
    }
    let app = Router::new().route(
        "/index.m3u",
        get(move || {
            let m = m3u.clone();
            async move { m }
        }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/index.m3u", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let v = t
        .ok(
            "POST",
            "/admin/livetv/tuners",
            Some(json!({"name": "IPTV.org", "kind": "m3u", "url": url})),
        )
        .await;
    let id = v["id"].as_str().unwrap();
    t.ok(
        "POST",
        &format!("/admin/livetv/tuners/{id}/refresh?wait=true"),
        None,
    )
    .await;

    // one network, not one per group; nothing in Seven, Nine or ABC
    let nets = t.ok("GET", "/livetv/networks?preview=12", None).await;
    let nets = nets["items"].as_array().unwrap();
    assert_eq!(nets.len(), 1, "{nets:?}");
    assert_eq!(nets[0]["id"], "iptv-org");
    assert_eq!(nets[0]["channelCount"], 130);
    assert_eq!(
        nets[0]["preview"].as_array().unwrap().len(),
        12,
        "a shelf's worth, not all of them"
    );

    // the network page: categories with counts, a page at a time, narrowed by category and search
    let page = t
        .ok("GET", "/livetv/networks/iptv-org?limit=50", None)
        .await;
    assert_eq!(page["total"], 130);
    assert_eq!(page["channels"].as_array().unwrap().len(), 50);
    let cats: Vec<(String, u64)> = page["categories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["name"].as_str().unwrap().to_string(),
                c["count"].as_u64().unwrap(),
            )
        })
        .collect();
    assert!(
        cats.iter().any(|(n, _)| n == "Kids") && cats.iter().any(|(n, _)| n == "Classic"),
        "{cats:?}"
    );
    assert!(
        !cats
            .iter()
            .any(|(n, _)| n.contains(';') || n == "Undefined"),
        "{cats:?}"
    );
    let kids = t
        .ok(
            "GET",
            "/livetv/networks/iptv-org?category=Kids&limit=10&offset=40",
            None,
        )
        .await;
    assert_eq!(kids["total"], 43);
    assert_eq!(
        kids["channels"].as_array().unwrap().len(),
        3,
        "the last page"
    );

    // the channel list pages and searches the same way
    let ch = t
        .ok(
            "GET",
            "/livetv/channels?limit=25&offset=0&nowNext=true",
            None,
        )
        .await;
    assert_eq!(ch["total"], 130);
    assert_eq!(ch["items"].as_array().unwrap().len(), 25);
    let found = t
        .ok("GET", "/livetv/channels?q=chicago&limit=25", None)
        .await;
    assert_eq!(found["total"], 1);
    assert_eq!(found["items"][0]["network"]["id"], "iptv-org");
    assert_eq!(found["items"][0]["categories"], json!(["News"]));
    // the page around a channel, for flicking up and down from it
    let mid = t.ok("GET", "/livetv/channels?limit=10", None).await["items"][5]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let around = t
        .ok(
            "GET",
            &format!("/livetv/channels?limit=10&around={mid}"),
            None,
        )
        .await;
    assert_eq!(around["offset"], 0);
    assert_eq!(around["items"][5]["id"], mid.as_str());
    // an older app that asks for everything still gets everything
    let all = t.ok("GET", "/livetv/channels", None).await;
    assert_eq!(all["items"].as_array().unwrap().len(), 130);
    t.finish().await;
}

#[tokio::test]
async fn dvr_schedule_conflicts_rules() {
    let t = t!(false, true);
    let base = fake_tuner().await;
    t.add_tuner(&base).await;
    let ch = t.ok("GET", "/livetv/channels", None).await;
    let (c1, c2) = (
        ch["items"][0]["id"].as_str().unwrap().to_string(),
        ch["items"][1]["id"].as_str().unwrap().to_string(),
    );
    let start = (Utc::now() - D::hours(1)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let end = (Utc::now() + D::hours(4)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let g = t
        .ok(
            "GET",
            &format!("/livetv/guide?start={start}&end={end}"),
            None,
        )
        .await;
    let prog = |ch: usize, i: usize| {
        g["channels"][ch]["programmes"][i]["id"]
            .as_str()
            .unwrap()
            .to_string()
    };

    // Show B on channel 1 (+30..+90) is recorded; "Two Show" on channel 2 overlaps it on a one-slot tuner
    let r1 = t
        .ok(
            "POST",
            "/livetv/recordings",
            Some(json!({"programmeId": prog(0, 1)})),
        )
        .await;
    assert_eq!(r1["state"], "scheduled");
    assert_eq!(r1["title"], "Show B");
    let r2 = t
        .ok(
            "POST",
            "/livetv/recordings",
            Some(json!({"programmeId": prog(1, 1)})),
        )
        .await;
    assert_eq!(r2["state"], "conflict", "{r2}");
    assert!(r2["detail"].as_str().unwrap().contains("Show B"));
    let conflicts = t.ok("GET", "/livetv/recordings?state=conflict", None).await;
    assert_eq!(conflicts["items"].as_array().unwrap().len(), 1);
    // the guide shows the recording state
    let g = t
        .ok(
            "GET",
            &format!("/livetv/guide?start={start}&end={end}&channelIds={c1}"),
            None,
        )
        .await;
    assert_eq!(
        g["channels"][0]["programmes"][1]["recordingState"],
        "scheduled"
    );
    // cancelling the first frees the tuner: the conflict resolves
    let id1 = r1["id"].as_str().unwrap();
    t.ok("DELETE", &format!("/livetv/recordings/{id1}"), None)
        .await;
    let r2 = t
        .ok(
            "GET",
            &format!("/livetv/recordings/{}", r2["id"].as_str().unwrap()),
            None,
        )
        .await;
    assert_eq!(r2["state"], "scheduled");
    // the same programme twice is a conflict error
    let (s, _) = t
        .call(
            "POST",
            "/livetv/recordings",
            Some(json!({"programmeId": prog(1, 1)})),
        )
        .await;
    assert!(
        s.is_success(),
        "re-scheduling the same programme is idempotent"
    );
    // by hand
    let (s, _) = t
        .call(
            "POST",
            "/livetv/recordings",
            Some(json!({"channelId": c1, "start": start, "stop": start, "title": "x"})),
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // series rule on "Show A": schedules the second episode (the first is on now, already started -> still upcoming until it ends)
    let rule = t.ok("POST", "/livetv/rules", Some(json!({"programmeId": prog(0, 2), "newOnly": true, "keepLast": 3, "padBeforeSecs": 60, "padAfterSecs": 120}))).await;
    assert_eq!(rule["kind"], "series");
    assert_eq!(rule["title"], "Show A");
    assert_eq!(rule["keepLast"], 3);
    let recs = t.ok("GET", "/livetv/recordings", None).await;
    let from_rule: Vec<&Value> = recs["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["title"] == "Show A")
        .collect();
    assert_eq!(from_rule.len(), 2, "both new episodes of Show A: {recs}");
    assert!(from_rule
        .iter()
        .all(|r| r["padBeforeSecs"] == 60 && r["padAfterSecs"] == 120));
    // keyword rule
    let kw = t
        .ok(
            "POST",
            "/livetv/rules",
            Some(json!({"keyword": "about two"})),
        )
        .await;
    assert_eq!(kw["kind"], "keyword");
    assert_eq!(
        t.ok("GET", "/livetv/rules", None).await["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let (s, _) = t
        .call("POST", "/livetv/rules", Some(json!({"kind": "series"})))
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let upd = t
        .ok(
            "PATCH",
            &format!("/livetv/rules/{}", rule["id"].as_str().unwrap()),
            Some(json!({"enabled": false, "newOnly": false})),
        )
        .await;
    assert_eq!(upd["enabled"], false);
    // deleting the rule removes its waiting recordings
    t.ok(
        "DELETE",
        &format!("/livetv/rules/{}", rule["id"].as_str().unwrap()),
        None,
    )
    .await;
    let recs = t.ok("GET", "/livetv/recordings", None).await;
    assert!(recs["items"]
        .as_array()
        .unwrap()
        .iter()
        .all(|r| r["title"] != "Show A"));
    let _ = c2;
    t.finish().await;
}

#[tokio::test]
async fn live_hls_is_shared_limited_and_cleaned_up() {
    let t = t!(true, false);
    let base = fake_tuner().await;
    t.add_tuner(&base).await;
    let ch = t.ok("GET", "/livetv/channels", None).await;
    let (c1, c2) = (
        ch["items"][0]["id"].as_str().unwrap().to_string(),
        ch["items"][1]["id"].as_str().unwrap().to_string(),
    );

    let a = t
        .ok(
            "POST",
            &format!("/livetv/channels/{c1}/play"),
            Some(json!({"profile": {"videoCodecs": ["h264"], "hls": true}})),
        )
        .await;
    assert_eq!(a["live"], true);
    assert_eq!(a["method"], "remux", "H.264 is copied");
    assert_eq!(a["channel"]["name"], "One");
    let url = a["hlsUrl"]
        .as_str()
        .unwrap()
        .strip_prefix("/api/v1")
        .unwrap()
        .to_string();
    // sliding-window live playlist, not VOD
    let (s, pl) = t.raw("GET", &url, None, false).await;
    assert_eq!(s, StatusCode::OK);
    let pl = String::from_utf8(pl.to_vec()).unwrap();
    assert!(
        pl.starts_with("#EXTM3U")
            && pl.contains("#EXT-X-MAP")
            && !pl.contains("#EXT-X-ENDLIST")
            && !pl.contains("PLAYLIST-TYPE:VOD"),
        "{pl}"
    );
    let seg = pl.lines().find(|l| l.starts_with("seg_")).unwrap();
    let base_path = url.rsplit_once('/').unwrap().0;
    let (s, init) = t
        .raw("GET", &format!("{base_path}/init.mp4"), None, false)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(&init[4..8], b"ftyp");
    let (s, body) = t
        .raw("GET", &format!("{base_path}/{seg}"), None, false)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert!(body.len() > 1000);
    let (s, _) = t
        .raw("GET", &format!("{base_path}/../x"), None, false)
        .await;
    assert_ne!(s, StatusCode::OK);
    let (s, _) = t
        .raw("GET", &format!("{base_path}/ffmpeg.log"), None, false)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // a second viewer of the same channel shares the run: no second tuner slot is used
    let b = t
        .ok(
            "POST",
            &format!("/livetv/channels/{c1}/play"),
            Some(json!({"profile": {"videoCodecs": ["h264"], "hls": true}})),
        )
        .await;
    assert_ne!(a["id"], b["id"]);
    let runs = t.ok("GET", "/admin/livetv/sessions", None).await;
    assert_eq!(runs["items"].as_array().unwrap().len(), 1);
    assert_eq!(runs["items"][0]["viewers"], 2);
    // the tuner has one slot: another channel is refused
    let (s, v) = t
        .call("POST", &format!("/livetv/channels/{c2}/play"), None)
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["error"]["code"], "tuner_busy");
    let st = t.ok("GET", "/livetv/status", None).await;
    assert_eq!(st["tuners"][0]["inUse"], 1);

    // a client that cannot play H.264 gets a transcode (still H.264 here, from a different profile = its own run -> busy on a 1-slot tuner is not an issue: same channel)
    let c = t
        .ok(
            "POST",
            &format!("/livetv/channels/{c1}/play"),
            Some(json!({"profile": {"videoCodecs": ["hevc"], "hls": true}})),
        )
        .await;
    assert_eq!(c["method"], "transcode");
    assert!(!c["reasons"].as_array().unwrap().is_empty());

    // everyone leaves: runs stop and their files are removed
    for s in [&a, &b, &c] {
        let (st, _) = t
            .raw(
                "POST",
                &format!("/livetv/sessions/{}/stop", s["id"].as_str().unwrap()),
                None,
                true,
            )
            .await;
        assert_eq!(st, StatusCode::NO_CONTENT);
    }
    let live = t.tv.core().live.clone().unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    live.sweep().await;
    assert!(live.runs().is_empty());
    let leftover: Vec<_> = std::fs::read_dir(live.config().work_dir.clone())
        .unwrap()
        .collect();
    assert!(leftover.is_empty(), "work dir is cleaned: {leftover:?}");
    let (s, _) = t.raw("GET", &url, None, false).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    t.finish().await;
}

#[tokio::test]
async fn records_a_programme_and_hands_it_to_the_catalog_sink() {
    let t = t!(true, true);
    let base = fake_tuner().await;
    t.add_tuner(&base).await;
    let ch = t.ok("GET", "/livetv/channels", None).await;
    let c1 = ch["items"][0]["id"].as_str().unwrap().to_string();
    // a 16-second programme starting now, recorded by hand
    let start = Utc::now() - D::seconds(1);
    let stop = Utc::now() + D::seconds(15);
    let r = t
        .ok(
            "POST",
            "/livetv/recordings",
            Some(json!({"channelId": c1, "start": start, "stop": stop, "title": "Test: Show"})),
        )
        .await;
    assert_eq!(r["state"], "scheduled");
    let id = r["id"].as_str().unwrap().to_string();
    t.tv.core().dvr_tick(false).await;
    let mut state = String::new();
    for _ in 0..90 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        state = t.ok("GET", &format!("/livetv/recordings/{id}"), None).await["state"]
            .as_str()
            .unwrap()
            .to_string();
        if state != "recording" && state != "scheduled" {
            break;
        }
    }
    let rec = t.ok("GET", &format!("/livetv/recordings/{id}"), None).await;
    assert_eq!(state, "recorded", "{rec}");
    let rel = rec["filePath"].as_str().unwrap();
    assert!(
        rel.starts_with("Test Show/") && rel.ends_with(".mkv"),
        "{rel}"
    );
    let file = t.rec_dir.path().join(rel);
    assert!(std::fs::metadata(&file).unwrap().len() > 10_000);
    assert_eq!(
        t.sink.0.lock().unwrap().as_slice(),
        [rel.to_string()],
        "ingest was requested"
    );
    // deleting removes the file and tells the catalog
    t.ok("DELETE", &format!("/livetv/recordings/{id}"), None)
        .await;
    assert!(!file.exists());
    assert!(t.sink.0.lock().unwrap().is_empty());
    assert!(
        !t.rec_dir.path().join("Test Show").exists(),
        "empty folder removed"
    );
    t.finish().await;
}

#[tokio::test]
async fn networks_are_derived_overridden_and_listed() {
    let t = t!(false, false);
    let base = fake_tuner().await;
    let m3u_app = Router::new().route(
        "/p.m3u",
        get(|| async {
            "#EXTM3U\n#EXTINF:-1 tvg-id=\"one.au\" tvg-chno=\"72\",7two\nhttp://127.0.0.1:1/a\n#EXTINF:-1 tvg-id=\"two.au\" tvg-chno=\"9\",Channel 9 (Newcastle)\nhttp://127.0.0.1:1/b\n\
             #EXTINF:-1 tvg-chno=\"90\",9Gem\nhttp://127.0.0.1:1/c\n#EXTINF:-1 tvg-chno=\"22\" group-title=\"News\",ABC News\nhttp://127.0.0.1:1/d\n#EXTINF:-1 tvg-chno=\"500\" group-title=\"Movies\",Some Movie Channel\nhttp://127.0.0.1:1/e\n"
        }),
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let m3u = format!("http://{}/p.m3u", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, m3u_app).await.unwrap() });
    let v = t.ok("POST", "/admin/livetv/tuners", Some(json!({"name": "Antenna", "kind": "m3u", "url": m3u, "xmltvUrl": format!("{base}/epg.xml")}))).await;
    t.ok(
        "POST",
        &format!(
            "/admin/livetv/tuners/{}/refresh?wait=true",
            v["id"].as_str().unwrap()
        ),
        None,
    )
    .await;

    // every channel says which network it is in
    let ch = t.ok("GET", "/livetv/channels?nowNext=true", None).await;
    let nets: Vec<(&str, &str)> = ch["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["name"].as_str().unwrap(),
                c["network"]["id"].as_str().unwrap(),
            )
        })
        .collect();
    assert!(
        nets.contains(&("7two", "seven"))
            && nets.contains(&("Channel 9 (Newcastle)", "nine"))
            && nets.contains(&("9Gem", "nine"))
            && nets.contains(&("ABC News", "abc"))
            // the rest of the playlist stays together under its name; "Movies" is a category
            && nets.contains(&("Some Movie Channel", "antenna")),
        "{nets:?}"
    );

    // the list: Australian networks first in their usual order, then the others
    let list = t.ok("GET", "/livetv/networks", None).await;
    let items = list["items"].as_array().unwrap();
    let ids: Vec<&str> = items.iter().map(|n| n["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["seven", "nine", "abc", "antenna"]);
    assert_eq!(items[0]["name"], "Seven");
    assert_eq!(items[0]["colour"], "#d80018");
    assert_eq!(
        (
            items[0]["channelCount"].clone(),
            items[0]["onNowCount"].clone()
        ),
        (json!(1), json!(1))
    );
    assert_eq!(
        (
            items[1]["channelCount"].clone(),
            items[1]["onNowCount"].clone()
        ),
        (json!(2), json!(1)),
        "9Gem has no guide"
    );
    assert!(
        items[3]["colour"].is_null(),
        "no logo, no colour: the client uses its accent"
    );
    assert!(items[0]["thumbs"].is_array());

    // one network with its channels and what is on
    let nine = t.ok("GET", "/livetv/networks/nine", None).await;
    assert_eq!(nine["name"], "Nine");
    let chans = nine["channels"].as_array().unwrap();
    assert_eq!(chans.len(), 2);
    let newcastle = chans
        .iter()
        .find(|c| c["name"] == "Channel 9 (Newcastle)")
        .unwrap();
    assert_eq!(newcastle["now"]["title"], "Other");
    assert_eq!(newcastle["next"]["title"], "Two Show");
    assert_eq!(newcastle["network"]["id"], "nine");
    assert_eq!(
        t.call("GET", "/livetv/networks/nope", None).await.0,
        StatusCode::NOT_FOUND
    );

    // an admin moves a channel, then puts it back
    let gem = chans.iter().find(|c| c["name"] == "9Gem").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let moved = t
        .ok(
            "PATCH",
            &format!("/admin/livetv/channels/{gem}"),
            Some(json!({"network": "Seven"})),
        )
        .await;
    assert_eq!(moved["network"]["id"], "seven");
    assert_eq!(
        t.ok("GET", "/livetv/networks/seven", None).await["channelCount"],
        2
    );
    assert_eq!(
        t.ok("GET", "/livetv/networks/nine", None).await["channelCount"],
        1
    );
    let made = t
        .ok(
            "PATCH",
            &format!("/admin/livetv/channels/{gem}"),
            Some(json!({"network": "Gem Club"})),
        )
        .await;
    assert_eq!(
        (
            made["network"]["id"].as_str(),
            made["network"]["name"].as_str()
        ),
        (Some("gem-club"), Some("Gem Club"))
    );
    let back = t
        .ok(
            "PATCH",
            &format!("/admin/livetv/channels/{gem}"),
            Some(json!({"network": null})),
        )
        .await;
    assert_eq!(back["network"]["id"], "nine");
    assert_eq!(
        t.call(
            "PATCH",
            "/admin/livetv/channels/999999",
            Some(json!({"network": "Seven"}))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );

    // rename and recolour; null puts the default back
    let n = t
        .ok(
            "PATCH",
            "/admin/livetv/networks/seven",
            Some(json!({"name": "Channel Seven", "colour": "#010203"})),
        )
        .await;
    assert_eq!(
        (n["name"].as_str(), n["colour"].as_str()),
        (Some("Channel Seven"), Some("#010203"))
    );
    assert_eq!(
        t.ok("GET", "/livetv/channels", None).await["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == "7two")
            .unwrap()["network"]["colour"],
        "#010203"
    );
    let n = t
        .ok(
            "PATCH",
            "/admin/livetv/networks/seven",
            Some(json!({"name": null, "colour": null})),
        )
        .await;
    assert_eq!(
        (n["name"].as_str(), n["colour"].as_str()),
        (Some("Seven"), Some("#d80018"))
    );
    assert_eq!(
        t.call(
            "PATCH",
            "/admin/livetv/networks/seven",
            Some(json!({"colour": "red"}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        t.call(
            "PATCH",
            "/admin/livetv/networks/nope",
            Some(json!({"name": "x"}))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.ok("GET", "/admin/livetv/networks", None).await["items"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    t.finish().await;
}

#[tokio::test]
async fn an_admin_stop_frees_the_tuner_at_once_and_the_viewer_is_told() {
    let t = t!(true, false);
    let base = fake_tuner().await;
    t.add_tuner(&base).await;
    let ch = t.ok("GET", "/livetv/channels", None).await;
    let (c1, c2) = (
        ch["items"][0]["id"].as_str().unwrap().to_string(),
        ch["items"][1]["id"].as_str().unwrap().to_string(),
    );
    let profile = json!({"profile": {"videoCodecs": ["h264"], "hls": true}});
    let a = t
        .ok(
            "POST",
            &format!("/livetv/channels/{c1}/play"),
            Some(profile.clone()),
        )
        .await;
    let b = t
        .ok(
            "POST",
            &format!("/livetv/channels/{c1}/play"),
            Some(profile.clone()),
        )
        .await;
    let (sa, sb) = (a["id"].as_str().unwrap(), b["id"].as_str().unwrap());
    let url = a["hlsUrl"]
        .as_str()
        .unwrap()
        .strip_prefix("/api/v1")
        .unwrap()
        .to_string();
    let (s, _) = t.raw("GET", &url, None, false).await;
    assert_eq!(s, StatusCode::OK);
    let live = t.tv.core().live.clone().unwrap();
    assert_eq!(live.runs().len(), 1);

    // Now Playing lists both viewers, with who and what
    let now = t.ok("GET", "/admin/sessions", None).await;
    let list = now["sessions"].as_array().unwrap();
    assert_eq!(list.len(), 2, "{now}");
    let e = list.iter().find(|s| s["id"] == sa).unwrap();
    assert_eq!(
        (e["kind"].as_str(), e["title"].as_str(), e["user"].as_str()),
        (Some("live"), Some("One"), Some("joe"))
    );

    // stopping one viewer leaves the other (and the run) alone
    let v = t
        .ok(
            "POST",
            &format!("/admin/sessions/{sa}/stop"),
            Some(json!({"message": "Back in 10 minutes"})),
        )
        .await;
    assert_eq!(v["stopped"], 1);
    assert_eq!(v["streams"][0]["kind"], "live");
    assert_eq!(live.runs().len(), 1);
    let (s, body) = t.raw("GET", &url, None, false).await;
    assert_eq!(s, StatusCode::GONE);
    let e: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(e["error"]["code"], "stream_stopped");
    assert_eq!(e["error"]["message"], "Back in 10 minutes");
    let url_b = b["hlsUrl"]
        .as_str()
        .unwrap()
        .strip_prefix("/api/v1")
        .unwrap();
    assert_eq!(t.raw("GET", url_b, None, false).await.0, StatusCode::OK);

    // the last viewer going stops the ffmpeg and gives the tuner's only slot back now, not after
    // the grace period: another channel can start right away
    let (s, v) = t
        .call("POST", &format!("/livetv/channels/{c2}/play"), None)
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    let v = t
        .ok("POST", "/admin/sessions/stop-all", Some(json!({})))
        .await;
    assert_eq!(v["stopped"], 1);
    assert!(live.runs().is_empty(), "the run ended with the stop");
    let leftover: Vec<_> = std::fs::read_dir(live.config().work_dir.clone())
        .unwrap()
        .collect();
    assert!(leftover.is_empty(), "files are cleaned: {leftover:?}");
    let st = t.ok("GET", "/livetv/status", None).await;
    assert_eq!(st["tuners"][0]["inUse"], 0);
    let c = t
        .ok("POST", &format!("/livetv/channels/{c2}/play"), None)
        .await;
    assert_eq!(c["live"], true, "the freed slot is usable");
    let (s, body) = t.raw("GET", url_b, None, false).await;
    assert_eq!(s, StatusCode::GONE);
    let e: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(
        e["error"]["message"],
        "This stream was stopped by the server"
    );
    let _ = sb;
    t.ok(
        "POST",
        &format!("/livetv/sessions/{}/stop", c["id"].as_str().unwrap()),
        None,
    )
    .await;

    // both stops are in the activity log, naming the admin
    let log = t.ok("GET", "/admin/activity/stops", None).await;
    let items = log["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{log}");
    assert!(items
        .iter()
        .all(|i| i["admin"] == "joe" && i["kind"] == "live" && i["title"] == "One"));
    assert_eq!(
        items
            .iter()
            .filter(|i| i["message"] == "Back in 10 minutes")
            .count(),
        1
    );
    t.finish().await;
}
