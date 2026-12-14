//! The playing path without YouTube: a mock "googlevideo" that only answers `&range=` requests
//! serves a picture file and a sound file; the session reads them through the loopback reader and
//! ffmpeg remuxes them into an HLS playlist, served with the start position.

use std::path::Path;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use tachyon_youtube::model::{Stream, Streams, Video};
use tachyon_youtube::{FileError, PlayOpts, YouTube, YouTubeConfig};

fn have_ffmpeg() -> bool {
    std::process::Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn make(dir: &Path, name: &str, args: &[&str]) -> Vec<u8> {
    let out = dir.join(name);
    let ok = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .arg(&out)
        .status()
        .unwrap()
        .success();
    assert!(ok, "making {name}");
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
) -> impl IntoResponse {
    let data = if q.f == "v" { &files.0 } else { &files.1 };
    let Some(r) = q.range else {
        return (StatusCode::FORBIDDEN, "range only in this test").into_response();
    };
    let (a, b) = r.split_once('-').unwrap();
    let (a, b): (usize, usize) = (a.parse().unwrap(), b.parse().unwrap());
    data[a..=b.min(data.len() - 1)].to_vec().into_response()
}

#[tokio::test]
async fn split_streams_play_as_hls() {
    if !have_ffmpeg() {
        eprintln!("no ffmpeg: skipped");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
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
            "sine=frequency=440:duration=20",
            "-c:a",
            "aac",
            "-movflags",
            "+faststart",
        ],
    );
    let (vlen, alen) = (v.len(), a.len());
    let app = Router::new()
        .route("/videoplayback", get(googlevideo))
        .with_state(Arc::new((v, a)));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let yt = YouTube::new(YouTubeConfig {
        ffmpeg: "ffmpeg".into(),
        work_dir: tmp.path().join("work"),
        tools_dir: tmp.path().join("tools"),
        encoder: "libx264".into(),
        max_sessions: 4,
    })
    .await
    .unwrap();
    let stream = |f: &str, len: usize, v: bool| Stream {
        url: format!("http://127.0.0.1:{port}/videoplayback?f={f}&clen={len}"),
        headers: vec![("User-Agent".into(), "test".into())],
        size: None,
        height: v.then_some(240),
        vcodec: v.then(|| "avc1.640015".to_string()),
        acodec: (!v).then(|| "mp4a.40.2".to_string()),
        protocol: "https".into(),
    };
    let mut vs = stream("v", vlen, true);
    let mut as_ = stream("a", alen, false);
    vs.size = Some(vlen as u64);
    as_.size = Some(alen as u64);
    let video = Arc::new(Video {
        id: "aqz-KE-bpKQ".into(),
        title: "Test".into(),
        channel: None,
        channel_id: None,
        duration: Some(20.0),
        description: None,
        thumbnail: String::new(),
        view_count: None,
        like_count: None,
        upload_date: None,
        live: false,
        chapters: vec![],
        height: Some(240),
        streams: Some(Streams::Split {
            video: vs,
            audio: as_,
        }),
    });
    let played = yt
        .play_video(
            video,
            PlayOpts {
                max_height: 1080,
                start_s: 8.0,
                mark_watched: false,
                profile: 1,
            },
        )
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(played.start_s, 8.0);

    // the remux runs much faster than real time: the playlist ends soon
    let mut ended = String::new();
    for _ in 0..60 {
        let (pl, ct) = match yt.file(&played.session, "index.m3u8").await {
            Ok(x) => x,
            Err(_) => panic!("no playlist"),
        };
        assert_eq!(ct, "application/vnd.apple.mpegurl");
        let pl = String::from_utf8(pl.to_vec()).unwrap();
        if pl.contains("#EXT-X-ENDLIST") {
            ended = pl;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    assert!(ended.contains("#EXT-X-START:TIME-OFFSET=8.000"), "{ended}");
    assert!(ended.contains("#EXT-X-PLAYLIST-TYPE:EVENT"));
    let total: f64 = ended
        .lines()
        .filter_map(|l| l.strip_prefix("#EXTINF:"))
        .filter_map(|l| l.trim_end_matches(',').parse::<f64>().ok())
        .sum();
    assert!((total - 20.0).abs() < 1.0, "{total}");
    let (init, _) = yt.file(&played.session, "init.mp4").await.ok().unwrap();
    assert!(init.len() > 100);
    let (seg, ct) = yt
        .file(&played.session, "seg_00000.m4s")
        .await
        .ok()
        .unwrap();
    assert!(seg.len() > 1000 && ct == "video/mp4");
    assert!(matches!(
        yt.file(&played.session, "ffmpeg.log").await,
        Err(FileError::NotFound)
    ));

    yt.stop(&played.session).await;
    assert!(!yt.has_session(&played.session));
    assert!(matches!(
        yt.file(&played.session, "index.m3u8").await,
        Err(FileError::NotFound)
    ));
}
