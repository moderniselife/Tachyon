//! A player asking for a playback session that no longer exists (the server restarted, or the
//! session's files were removed) gets `410` with the code `session_ended`, so it can start a
//! new session where it left off, and not a `502`. Needs no database: the playback router is
//! driven directly with a real playback service and real session folders.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::Value;
use tachyon_playback::{
    AudioStream, MediaInfo, PlayRequest, PlaybackService, StartRequest, VideoStream,
};
use tower::ServiceExt;

struct FakeBackend;

#[async_trait::async_trait]
impl tachyon_playback::Backend for FakeBackend {
    fn loopback_url(&self, source: &str, path: &str) -> String {
        format!("http://127.0.0.1:9/stream/{source}/{path}")
    }
    async fn keyframes(&self, _source: &str, _path: &str) -> Option<Vec<f64>> {
        Some((0..400).map(|i| i as f64 * 2.0).collect())
    }
    async fn list_dir(&self, _source: &str, _dir: &str) -> Option<Vec<String>> {
        None
    }
    async fn fetch(&self, _s: &str, _p: &str, _m: usize) -> anyhow::Result<bytes::Bytes> {
        Ok(bytes::Bytes::new())
    }
}

async fn service(tag: &str) -> (Arc<PlaybackService>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tachyon-session-ended-{tag}-{}",
        std::process::id()
    ));
    let cfg = tachyon_playback::PlaybackConfig::new(
        tachyon_playback::ffmpeg::FfmpegConfig::software("ffmpeg"),
        "ffprobe".into(),
        dir.clone(),
    );
    (PlaybackService::new(cfg, Arc::new(FakeBackend)), dir)
}

async fn start(svc: &PlaybackService, id: &str) {
    let profile = serde_json::from_value(serde_json::json!({
        "containers": ["mp4"], "videoCodecs": ["h264"], "audioCodecs": ["aac"],
        "maxHeight": 1080, "hdr": false, "subtitles": ["vtt"], "hls": true
    }))
    .unwrap();
    svc.start(StartRequest {
        id: id.into(),
        source: "local".into(),
        path: "film.mkv".into(),
        media: MediaInfo {
            container: "mkv".into(),
            duration_ms: Some(600_000),
            bitrate_kbps: None,
            video: Some(VideoStream {
                index: 0,
                codec: "hevc".into(),
                width: Some(1920),
                height: Some(1080),
                bitrate_kbps: None,
                hdr: None,
                pix_fmt: None,
            }),
            audio: vec![AudioStream {
                index: 1,
                codec: "aac".into(),
                default: true,
                ..Default::default()
            }],
            subs: vec![],
        },
        request: PlayRequest {
            profile: Some(profile),
            ..Default::default()
        },
        start_ms: 0,
        loudness_lufs: None,
    })
    .await
    .expect("session starts");
}

async fn get(app: &axum::Router, uri: &str) -> (StatusCode, Value) {
    let res = app
        .clone()
        .oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes)
            .unwrap_or(Value::String(String::from_utf8_lossy(&bytes).into_owned())),
    )
}

#[tokio::test]
async fn an_unknown_session_is_gone_not_a_bad_gateway() {
    let (svc, _) = service("unknown").await;
    let app = tachyon_api::playback_router::<()>(svc);
    for file in ["master.m3u8", "index.m3u8", "init.mp4", "0.m4s"] {
        let (s, v) = get(&app, &format!("/hls/deadbeefdeadbeef/{file}")).await;
        assert_eq!(s, StatusCode::GONE, "{file}: {v}");
        assert_eq!(v["error"]["code"], "session_ended", "{file}: {v}");
    }
}

#[tokio::test]
async fn a_session_whose_files_were_removed_is_gone() {
    let (svc, dir) = service("removed").await;
    start(&svc, "abc123").await;
    let app = tachyon_api::playback_router::<()>(svc);
    // Healthy: the playlist is served.
    let (s, v) = get(&app, "/hls/abc123/index.m3u8").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v.as_str().unwrap().contains("0.m4s"), "{v}");
    // The folder is wiped (a restart or a cleanup): the next segment says the session ended.
    std::fs::remove_dir_all(dir.join("sessions").join("abc123")).unwrap();
    let (s, v) = get(&app, "/hls/abc123/3.m4s").await;
    assert_eq!(s, StatusCode::GONE, "{v}");
    assert_eq!(v["error"]["code"], "session_ended", "{v}");
    // A segment past the end of the file is still just not found.
    let (s, _) = get(&app, "/hls/abc123/99999.m4s").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_start_stage_says_where_a_start_is() {
    let (svc, _) = service("stage").await;
    start(&svc, "stage01").await;
    let app = tachyon_api::playback_router::<()>(svc);
    // A converted start that nothing has fetched yet is at its first of three steps.
    let (s, v) = get(&app, "/sessions/stage01/start").await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        v,
        serde_json::json!({"stage":1,"steps":3,"label":"Contacting storage","ready":false})
    );
    // A session that is not there is gone, so the app falls back to its plain spinner.
    let (s, v) = get(&app, "/sessions/nope/start").await;
    assert_eq!(s, StatusCode::GONE, "{v}");
}
