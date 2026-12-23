//! Offline downloads against a real Postgres (`TACHYON_TEST_DATABASE_URL`, skipped when unset)
//! and, for converted downloads, a real ffmpeg on a tiny lavfi source: the job queue, the
//! quality ladder, eviction, library and age limits, Range serving and offline progress merge.

use std::str::FromStr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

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

struct Hooks {
    playback: Option<Arc<tachyon_playback::PlaybackService>>,
    dir: std::path::PathBuf,
}
impl MediaHooks for Hooks {
    fn is_ready(&self, _source: &str, _path: &str) -> bool {
        false
    }
    fn playback(&self) -> Option<Arc<tachyon_playback::PlaybackService>> {
        self.playback.clone()
    }
    fn downloads_dir(&self) -> Option<std::path::PathBuf> {
        Some(self.dir.clone())
    }
}

struct LocalBackend(std::path::PathBuf);

#[async_trait::async_trait]
impl tachyon_playback::Backend for LocalBackend {
    fn loopback_url(&self, _source: &str, path: &str) -> String {
        self.0.join(path).to_string_lossy().into_owned()
    }
    async fn keyframes(&self, _s: &str, _p: &str) -> Option<Vec<f64>> {
        None
    }
    async fn list_dir(&self, _s: &str, d: &str) -> Option<Vec<String>> {
        let rd = std::fs::read_dir(self.0.join(d)).ok()?;
        Some(
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect(),
        )
    }
    async fn fetch(&self, _s: &str, p: &str, _m: usize) -> anyhow::Result<bytes::Bytes> {
        Ok(std::fs::read(self.0.join(p))?.into())
    }
}

struct T {
    app: Router,
    cat: Catalog,
    admin: sqlx::PgPool,
    name: String,
    token: String,
    dir: std::path::PathBuf,
    media: tempfile::TempDir,
    _dl: tempfile::TempDir,
}

impl T {
    async fn new(with_ffmpeg: bool) -> Option<Self> {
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
            "tachyon_dl_{}_{}",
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
        let media = tempfile::tempdir().unwrap();
        let dl = tempfile::tempdir().unwrap();
        let dir = dl.path().join("downloads");
        let playback = if with_ffmpeg {
            if std::process::Command::new("ffmpeg")
                .arg("-version")
                .output()
                .is_err()
                || std::process::Command::new("ffprobe")
                    .arg("-version")
                    .output()
                    .is_err()
            {
                eprintln!("SKIP: ffmpeg is not installed");
                return None;
            }
            let mut cfg = tachyon_playback::PlaybackConfig::new(
                tachyon_playback::ffmpeg::FfmpegConfig::software("ffmpeg"),
                "ffprobe".into(),
                dl.path().join("t"),
            );
            cfg.max_transcodes = 2;
            let mut cfg2 = cfg.clone();
            cfg2.ffmpeg.caps = tachyon_playback::ffmpeg::FfmpegCaps::detect("ffmpeg").await;
            cfg = cfg2;
            Some(tachyon_playback::PlaybackService::new(
                cfg,
                Arc::new(LocalBackend(media.path().to_owned())),
            ))
        } else {
            None
        };
        let state = ApiState::new(
            cat.clone(),
            Tokens::new(b"test-key".to_vec(), 3600),
            Arc::new(Hooks {
                playback,
                dir: dir.clone(),
            }),
        );
        tachyon_api::downloads::spawn_runner(state.clone());
        let app = Router::new().nest("/api/v1", router(state));
        let mut t = Self {
            app,
            cat,
            admin,
            name,
            token: String::new(),
            dir,
            media,
            _dl: dl,
        };
        let (_, v) = t
            .call(
                "POST",
                "/auth/setup",
                Some(json!({"username": "joe", "password": "correct horse"})),
                None,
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

    async fn raw(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        token: Option<&str>,
        range: Option<&str>,
    ) -> (StatusCode, axum::http::HeaderMap, bytes::Bytes) {
        let mut req = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        let tok = token.unwrap_or(&self.token);
        if !tok.is_empty() {
            req = req.header("authorization", format!("Bearer {tok}"));
        }
        if let Some(r) = range {
            req = req.header("range", r);
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = self.app.clone().oneshot(req).await.unwrap();
        let (status, headers) = (res.status(), res.headers().clone());
        (
            status,
            headers,
            res.into_body().collect().await.unwrap().to_bytes(),
        )
    }

    async fn call(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
        token: Option<&str>,
    ) -> (StatusCode, Value) {
        let (s, _, b) = self.raw(method, path, body, token, None).await;
        (
            s,
            if b.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice(&b).unwrap_or(Value::Null)
            },
        )
    }

    async fn guest(&self, name: &str, perms: Value) -> (String, i64) {
        let user = self.cat.create_user(name, "x", &perms).await.unwrap();
        let profile = self.cat.upsert_profile(user, name).await.unwrap();
        (
            Tokens::new(b"test-key".to_vec(), 3600).issue(
                user.0,
                profile.0,
                chrono::Utc::now().timestamp(),
            ),
            profile.0,
        )
    }

    /// A movie in a new library with one file, probed as `streams` (or left unprobed).
    async fn movie(
        &self,
        lib_name: &str,
        name: &str,
        file: &str,
        streams: Vec<StreamInfo>,
        container: &str,
    ) -> (LibraryId, TitleId, FileId) {
        let src = self
            .cat
            .upsert_source("local", SourceKind::Local, &json!({}))
            .await
            .unwrap();
        let lib = self
            .cat
            .upsert_library(lib_name, LibraryKind::Movies, &json!({}))
            .await
            .unwrap();
        let m = self
            .cat
            .upsert_movie(&NewTitle {
                library_id: Some(lib),
                ..NewTitle::new(name)
            })
            .await
            .unwrap();
        let f = self
            .cat
            .upsert_file(src, file, 5_000_000_000, None, None, &json!({}))
            .await
            .unwrap();
        self.cat.attach_file_to_title(f, m).await.unwrap();
        if !streams.is_empty() {
            self.cat
                .record_probe(f, 7_200_000, container, &streams)
                .await
                .unwrap();
        }
        (lib, m, f)
    }

    async fn wait_state(&self, id: &str, want: &str) -> Value {
        for _ in 0..200 {
            let (_, v) = self.call("GET", "/downloads", None, None).await;
            if let Some(j) = v.as_array().unwrap().iter().find(|j| j["id"] == id) {
                if j["state"] == want {
                    return j.clone();
                }
                assert_ne!(j["state"], "failed", "job failed: {j}");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("download {id} never became {want}");
    }
}

fn stream(idx: i32, kind: StreamKind, codec: &str) -> StreamInfo {
    StreamInfo {
        idx,
        kind,
        codec: Some(codec.into()),
        language: None,
        channels: Some(2),
        bitrate: None,
        width: Some(1920),
        height: Some(1080),
        hdr: None,
        is_default: idx <= 1,
        pix_fmt: None,
    }
}

fn phone() -> Value {
    json!({"containers": ["mp4", "mkv"], "videoCodecs": ["h264", "hevc"], "audioCodecs": ["aac", "ac3"], "hdr": true})
}
fn browser() -> Value {
    json!({"containers": ["mp4"], "videoCodecs": ["h264"], "audioCodecs": ["aac"], "maxHeight": 1080})
}

macro_rules! t {
    ($ff:expr) => {
        match T::new($ff).await {
            Some(t) => t,
            None => return,
        }
    };
}

#[tokio::test]
async fn original_downloads_are_ready_at_once_and_stream_the_source() {
    let t = t!(false);
    let (_, m, f) = t
        .movie(
            "Movies",
            "Heat",
            "movies/Heat.mp4",
            vec![
                stream(0, StreamKind::Video, "h264"),
                stream(1, StreamKind::Audio, "aac"),
            ],
            "mp4",
        )
        .await;
    let (s, v) = t
        .call(
            "POST",
            &format!("/titles/{}/downloads", m.0),
            Some(json!({"quality": "original", "profile": phone()})),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(
        (
            v["state"].as_str(),
            v["quality"].as_str(),
            v["requestedQuality"].as_str()
        ),
        (Some("ready"), Some("original"), Some("original"))
    );
    assert_eq!(v["progress"], 1.0);
    assert_eq!(v["sizeBytes"], 5_000_000_000i64);
    assert_eq!(
        (v["title"].as_str(), v["kind"].as_str()),
        (Some("Heat"), Some("movie"))
    );
    assert!(
        v["expiresAt"].is_null(),
        "nothing is cached for an original"
    );
    let url = v["fileUrl"].as_str().unwrap();
    assert!(
        url.starts_with("/stream/local/movies/Heat.mp4?token="),
        "{url}"
    );

    // asking again is the same job
    let (s, again) = t
        .call(
            "POST",
            &format!("/titles/{}/downloads", m.0),
            Some(json!({"quality": "original", "profile": phone(), "fileId": f.0.to_string()})),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(again["id"], v["id"]);

    let (s, list) = t.call("GET", "/downloads", None, None).await;
    assert_eq!((s, list.as_array().unwrap().len()), (StatusCode::OK, 1));

    // the file route sends the client to the normal stream path
    let (s, headers, _) = t
        .raw(
            "GET",
            &format!("/downloads/{}/file", v["id"].as_str().unwrap()),
            None,
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::TEMPORARY_REDIRECT);
    assert!(headers["location"]
        .to_str()
        .unwrap()
        .starts_with("/stream/local/movies/Heat.mp4?token="));

    // a device that can't play the file gets it converted instead, so the request is upgraded
    let (s, v2) = t.call("POST", &format!("/titles/{}/downloads", m.0), Some(json!({"quality": "original", "profile": {"containers": ["webm"], "videoCodecs": ["vp9"]}})), None).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "no ffmpeg here: {v2}");

    let (s, _) = t
        .call(
            "DELETE",
            &format!("/downloads/{}", v["id"].as_str().unwrap()),
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(t.call("GET", "/downloads", None, None).await.1, json!([]));
    t.finish().await;
}

#[tokio::test]
async fn limits_and_auth() {
    let t = t!(false);
    let (lib, m, _) = t
        .movie(
            "Movies",
            "Heat",
            "movies/Heat.mp4",
            vec![
                stream(0, StreamKind::Video, "h264"),
                stream(1, StreamKind::Audio, "aac"),
            ],
            "mp4",
        )
        .await;
    let (_, other, _) = t
        .movie(
            "Private",
            "Secret",
            "p/Secret.mp4",
            vec![
                stream(0, StreamKind::Video, "h264"),
                stream(1, StreamKind::Audio, "aac"),
            ],
            "mp4",
        )
        .await;
    let body = json!({"quality": "original", "profile": phone()});
    // no token
    let (s, _, _) = t.raw("GET", "/downloads", None, Some("nope"), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // a guest limited to the Movies library
    let (guest, _) = t.guest("kid", json!({"libraries": [lib.0]})).await;
    let (s, _) = t
        .call(
            "POST",
            &format!("/titles/{}/downloads", other.0),
            Some(body.clone()),
            Some(&guest),
        )
        .await;
    assert!(
        s == StatusCode::NOT_FOUND || s == StatusCode::FORBIDDEN,
        "outside the guest's libraries: {s}"
    );
    let (s, mine) = t
        .call(
            "POST",
            &format!("/titles/{}/downloads", m.0),
            Some(body.clone()),
            Some(&guest),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{mine}");
    // someone else's job is invisible and untouchable
    let id = mine["id"].as_str().unwrap();
    assert_eq!(t.call("GET", "/downloads", None, None).await.1, json!([]));
    assert_eq!(
        t.call("GET", &format!("/downloads/{id}/file"), None, None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        t.call("DELETE", &format!("/downloads/{id}"), None, None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    // a library taken away stops the file route too
    sqlx::query("UPDATE users SET permissions = '{\"libraries\": []}'::jsonb WHERE name = 'kid'")
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (s, _) = t
        .call("GET", &format!("/downloads/{id}/file"), None, Some(&guest))
        .await;
    assert!(
        s == StatusCode::NOT_FOUND || s == StatusCode::FORBIDDEN,
        "{s}"
    );
    // bad requests
    assert_eq!(
        t.call(
            "POST",
            &format!("/titles/{}/downloads", m.0),
            Some(json!({"quality": "ultra"})),
            None
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        t.call("POST", "/titles/999999/downloads", Some(body.clone()), None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    // the admin sees every job
    let (s, all) = t.call("GET", "/admin/downloads", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(all["items"].as_array().unwrap().len(), 1);
    assert_eq!(all["items"][0]["user"], "kid");
    assert_eq!(
        t.call("GET", "/admin/downloads", None, Some(&guest))
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        t.call("DELETE", &format!("/admin/downloads/{id}"), None, None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    t.finish().await;
}

#[tokio::test]
async fn parental_limits_apply() {
    let t = t!(false);
    let (_, m, _) = t
        .movie(
            "Movies",
            "Heat",
            "movies/Heat.mp4",
            vec![
                stream(0, StreamKind::Video, "h264"),
                stream(1, StreamKind::Audio, "aac"),
            ],
            "mp4",
        )
        .await;
    sqlx::query(
        "UPDATE titles SET metadata = jsonb_build_object('certification', 'R') WHERE id = $1",
    )
    .bind(m.0)
    .execute(t.cat.pool())
    .await
    .unwrap();
    let (guest, _) = t.guest("kid", json!({"maxRating": "PG"})).await;
    let (s, _) = t
        .call(
            "POST",
            &format!("/titles/{}/downloads", m.0),
            Some(json!({"quality": "original", "profile": phone()})),
            Some(&guest),
        )
        .await;
    assert!(
        s == StatusCode::NOT_FOUND || s == StatusCode::FORBIDDEN,
        "{s}"
    );
    assert_eq!(
        t.call(
            "POST",
            &format!("/titles/{}/downloads", m.0),
            Some(json!({"quality": "original", "profile": phone()})),
            None
        )
        .await
        .0,
        StatusCode::CREATED
    );
    t.finish().await;
}

fn make_source(dir: &std::path::Path) -> bool {
    std::fs::write(
        dir.join("s.srt"),
        "1\n00:00:00,300 --> 00:00:01,500\nHello\n",
    )
    .unwrap();
    std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=640x360:rate=12",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000",
            "-i",
        ])
        .arg(dir.join("s.srt"))
        .args([
            "-t",
            "2",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-c:a",
            "ac3",
            "-ac",
            "6",
            "-c:s",
            "srt",
            "-metadata:s:s:0",
            "language=eng",
        ])
        .arg(dir.join("film.mkv"))
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[tokio::test]
async fn converted_downloads_run_through_the_queue_and_serve_ranges() {
    let t = t!(true);
    if !make_source(t.media.path()) {
        eprintln!("SKIP: could not make a test video");
        return;
    }
    // not probed yet: the request looks at the file
    let (_, m, _) = t.movie("Movies", "Tone", "film.mkv", vec![], "").await;
    let (s, v) = t
        .call(
            "POST",
            &format!("/titles/{}/downloads", m.0),
            Some(json!({"quality": "low", "profile": browser()})),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(
        (v["quality"].as_str(), v["state"].as_str()),
        (Some("low"), Some("queued"))
    );
    assert!(v["estimatedBytes"].as_i64().unwrap() > 0);
    assert!(v["fileUrl"].is_null(), "not downloadable until ready");
    let id = v["id"].as_str().unwrap().to_owned();
    let (s, _, _) = t
        .raw("GET", &format!("/downloads/{id}/file"), None, None, None)
        .await;
    assert_eq!(s, StatusCode::CONFLICT);

    let done = t.wait_state(&id, "ready").await;
    assert_eq!(done["progress"], 1.0);
    let size = done["sizeBytes"].as_i64().unwrap();
    assert!(size > 1000 && size < 2_000_000, "{size}");
    assert!(done["expiresAt"].is_string());
    let url = done["fileUrl"].as_str().unwrap();
    assert!(
        url.starts_with(&format!("/api/v1/downloads/{id}/file?token=")),
        "{url}"
    );
    assert!(t.dir.join(format!("{id}.mp4")).exists());

    // the whole file, then a range of it
    let (s, h, body) = t
        .raw("GET", &format!("/downloads/{id}/file"), None, None, None)
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (
            h["content-type"].to_str().unwrap(),
            h["accept-ranges"].to_str().unwrap()
        ),
        ("video/mp4", "bytes")
    );
    assert_eq!(body.len() as i64, size);
    assert_eq!(&body[4..8], b"ftyp");
    let (s, h, part) = t
        .raw(
            "GET",
            &format!("/downloads/{id}/file"),
            None,
            None,
            Some("bytes=100-199"),
        )
        .await;
    assert_eq!(s, StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        h["content-range"].to_str().unwrap(),
        format!("bytes 100-199/{size}")
    );
    assert_eq!(&part[..], &body[100..200]);
    let (s, _, tail) = t
        .raw(
            "GET",
            &format!("/downloads/{id}/file"),
            None,
            None,
            Some("bytes=-50"),
        )
        .await;
    assert_eq!(
        (s, &tail[..]),
        (StatusCode::PARTIAL_CONTENT, &body[body.len() - 50..])
    );
    let (s, h, _) = t
        .raw(
            "GET",
            &format!("/downloads/{id}/file"),
            None,
            None,
            Some(&format!("bytes={size}-")),
        )
        .await;
    assert_eq!(s, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        h["content-range"].to_str().unwrap(),
        format!("bytes */{size}")
    );

    // the WebVTT sidecar
    let subs = done["subtitles"].as_array().unwrap();
    assert_eq!(subs.len(), 1, "{done}");
    let (s, h, vtt) = t
        .raw(
            "GET",
            &format!("/downloads/{id}/subtitles/{}.vtt", subs[0]["index"]),
            None,
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert!(h["content-type"].to_str().unwrap().starts_with("text/vtt"));
    assert!(String::from_utf8_lossy(&vtt).contains("Hello"));

    // deleting removes the files
    assert_eq!(
        t.call("DELETE", &format!("/downloads/{id}"), None, None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert!(!t.dir.join(format!("{id}.mp4")).exists());
    assert!(!t
        .dir
        .join(format!("{id}.{}.vtt", subs[0]["index"]))
        .exists());
    t.finish().await;
}

#[tokio::test]
async fn the_cache_budget_evicts_idle_downloads_least_recently_used_first() {
    let t = t!(true);
    if !make_source(t.media.path()) {
        return;
    }
    let (_, m, _) = t.movie("Movies", "Tone", "film.mkv", vec![], "").await;
    // a budget of 1 GB, filled by two finished 0.6 GB downloads: one idle for 10 days, one for 20
    sqlx::query("INSERT INTO settings (key, value) VALUES ('download_cache_gb', '1')")
        .execute(t.cat.pool())
        .await
        .unwrap();
    std::fs::create_dir_all(&t.dir).unwrap();
    let profile: i64 = sqlx::query_scalar("SELECT id FROM profiles LIMIT 1")
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    let mut ids = vec![];
    for (days, q) in [(10, "high"), (20, "medium")] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO downloads (profile_id, title_id, file_id, requested_quality, quality, state, progress, size_bytes, path, ready_at, last_fetched_at)
             VALUES ($1, $2, 1, $3, $3, 'ready', 1, 600000000, 'x', now() - make_interval(days => $4), now() - make_interval(days => $4)) RETURNING id",
        )
        .bind(profile)
        .bind(m.0)
        .bind(q)
        .bind(days)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
        std::fs::write(t.dir.join(format!("{id}.mp4")), b"old").unwrap();
        sqlx::query("UPDATE downloads SET path = $2 WHERE id = $1")
            .bind(id)
            .bind(format!("{id}.mp4"))
            .execute(t.cat.pool())
            .await
            .unwrap();
        ids.push(id);
    }
    // a new job: 1.2 GB are cached against 1 GB, so the oldest idle one (20 days) goes
    let (s, v) = t
        .call(
            "POST",
            &format!("/titles/{}/downloads", m.0),
            Some(json!({"quality": "low", "profile": browser()})),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    t.wait_state(v["id"].as_str().unwrap(), "ready").await;
    let left: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM downloads WHERE id = ANY($1) ORDER BY id")
            .bind(&ids)
            .fetch_all(t.cat.pool())
            .await
            .unwrap();
    assert_eq!(
        left,
        vec![ids[0]],
        "the 20-day-old download was evicted, the 10-day-old one kept"
    );
    assert!(!t.dir.join(format!("{}.mp4", ids[1])).exists());
    assert!(t.dir.join(format!("{}.mp4", ids[0])).exists());

    // with nothing idle left to evict and no room, the next job fails with a clear reason
    sqlx::query("UPDATE downloads SET last_fetched_at = now() WHERE id = $1")
        .bind(ids[0])
        .execute(t.cat.pool())
        .await
        .unwrap();
    sqlx::query("UPDATE downloads SET size_bytes = 999999000 WHERE id = $1")
        .bind(ids[0])
        .execute(t.cat.pool())
        .await
        .unwrap();
    let (s, v2) = t
        .call(
            "POST",
            &format!("/titles/{}/downloads", m.0),
            Some(json!({"quality": "medium", "profile": browser()})),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{v2}");
    let id2 = v2["id"].as_str().unwrap();
    let mut failed = Value::Null;
    for _ in 0..100 {
        let (_, l) = t.call("GET", "/downloads", None, None).await;
        if let Some(j) = l
            .as_array()
            .unwrap()
            .iter()
            .find(|j| j["id"] == id2 && j["state"] == "failed")
        {
            failed = j.clone();
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        failed["error"]
            .as_str()
            .unwrap_or("")
            .contains("cache is full"),
        "{failed}"
    );
    t.finish().await;
}

#[tokio::test]
async fn offline_progress_merges_by_timestamp_newer_wins() {
    let t = t!(false);
    let (_, m, _) = t
        .movie(
            "Movies",
            "Heat",
            "movies/Heat.mp4",
            vec![
                stream(0, StreamKind::Video, "h264"),
                stream(1, StreamKind::Audio, "aac"),
            ],
            "mp4",
        )
        .await;
    let path = format!("/titles/{}/progress-offline", m.0);
    let pos = |t: &T| {
        let pool = t.cat.pool().clone();
        let id = m.0;
        async move {
            sqlx::query_as::<_, (i64, bool)>(
                "SELECT position_ms, played FROM watch_state WHERE title_id = $1",
            )
            .bind(id)
            .fetch_optional(&pool)
            .await
            .unwrap()
        }
    };
    let ago = |mins: i64| (chrono::Utc::now() - chrono::Duration::minutes(mins)).to_rfc3339();

    let (s, v) = t
        .call(
            "POST",
            &path,
            Some(json!({"positionMs": 60_000, "played": false, "at": ago(60)})),
            None,
        )
        .await;
    assert_eq!((s, &v["applied"]), (StatusCode::OK, &json!(true)));
    assert_eq!(pos(&t).await, Some((60_000, false)));
    // a later watch on the device wins
    let (_, v) = t
        .call(
            "POST",
            &path,
            Some(json!({"positionMs": 900_000, "played": false, "at": ago(30)})),
            None,
        )
        .await;
    assert_eq!(v["applied"], true);
    assert_eq!(pos(&t).await, Some((900_000, false)));
    // an older report (a second device syncing late) does not undo it
    let (_, v) = t
        .call(
            "POST",
            &path,
            Some(json!({"positionMs": 5_000, "played": false, "at": ago(45)})),
            None,
        )
        .await;
    assert_eq!(v["applied"], false);
    assert_eq!(pos(&t).await, Some((900_000, false)));
    // the same moment is not newer
    let same = ago(30);
    let (_, v) = t
        .call(
            "POST",
            &path,
            Some(json!({"positionMs": 1000, "played": false, "at": same.clone()})),
            None,
        )
        .await;
    assert_eq!(
        v["applied"], true,
        "newer than the 30-minutes-ago report by a few ms"
    );
    let (_, v) = t
        .call(
            "POST",
            &path,
            Some(json!({"positionMs": 2000, "played": false, "at": same})),
            None,
        )
        .await;
    assert_eq!(v["applied"], false, "the very same moment is not newer");
    assert_eq!(pos(&t).await, Some((1000, false)));
    // finishing offline marks it played (epoch milliseconds work too)
    let now_ms = chrono::Utc::now().timestamp_millis() - 1000;
    let (_, v) = t
        .call(
            "POST",
            &path,
            Some(json!({"positionMs": 7_000_000, "played": true, "at": now_ms})),
            None,
        )
        .await;
    assert_eq!(v["applied"], true);
    assert_eq!(pos(&t).await, Some((0, true)));
    let count: i32 = sqlx::query_scalar("SELECT play_count FROM watch_state WHERE title_id = $1")
        .bind(m.0)
        .fetch_one(t.cat.pool())
        .await
        .unwrap();
    assert_eq!(count, 1);
    // a session on the server after that is newer than anything offline before it
    t.cat
        .set_watch_state(
            ProfileId(
                sqlx::query_scalar("SELECT id FROM profiles LIMIT 1")
                    .fetch_one(t.cat.pool())
                    .await
                    .unwrap(),
            ),
            m,
            1234,
            false,
        )
        .await
        .unwrap();
    let (_, v) = t
        .call(
            "POST",
            &path,
            Some(json!({"positionMs": 42, "played": false, "at": ago(1)})),
            None,
        )
        .await;
    assert_eq!(v["applied"], false);
    assert_eq!(pos(&t).await, Some((1234, false)));
    // a clock running ahead can't pin the state forever: its time is capped at now
    let (_, v) = t.call("POST", &path, Some(json!({"positionMs": 77, "played": false, "at": (chrono::Utc::now() + chrono::Duration::days(3)).to_rfc3339()})), None).await;
    assert_eq!(v["applied"], true);
    let (_, v) = t
        .call(
            "POST",
            &path,
            Some(json!({"positionMs": 88, "played": false, "at": "garbage"})),
            None,
        )
        .await;
    assert_eq!(v["error"]["code"], "bad_request");
    t.finish().await;
}
