//! End-to-end playback test: tiny MKV files made with ffmpeg at test time, served by this
//! server's own `/stream` from a local source, remuxed and transcoded to HLS by the real
//! router, and the segments decoded with ffprobe/ffmpeg. Skipped when ffmpeg or ffprobe is
//! missing.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tachyon_playback::media::{AudioStream, MediaInfo, SubStream, VideoStream};
use tachyon_playback::probe::ProbeResult;
use tachyon_playback::{
    ClientProfile, Method, PlayRequest, PlaybackService, StartError, StartRequest,
};

fn have(bin: &str) -> bool {
    Command::new(bin)
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn ffmpeg_ok(dir: &Path, name: &str, args: &[&str]) -> PathBuf {
    let out = dir.join(name);
    let mut a = vec!["-hide_banner", "-loglevel", "error", "-y"];
    a.extend_from_slice(args);
    let o = Command::new("ffmpeg")
        .args(&a)
        .arg(&out)
        .output()
        .expect("ffmpeg runs");
    assert!(
        o.status.success(),
        "ffmpeg {a:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    out
}

fn media_info(p: &ProbeResult) -> MediaInfo {
    let mut m = MediaInfo {
        container: p.container.clone(),
        duration_ms: p.duration_ms,
        bitrate_kbps: p.bitrate_kbps,
        ..Default::default()
    };
    for s in &p.streams {
        match s.kind.as_str() {
            "video" if m.video.is_none() => {
                m.video = Some(VideoStream {
                    index: s.index,
                    codec: s.codec.clone(),
                    width: s.width,
                    height: s.height,
                    bitrate_kbps: s.bitrate.map(|b| b / 1000),
                    hdr: s.hdr.clone(),
                    pix_fmt: s.pix_fmt.clone(),
                })
            }
            "audio" => m.audio.push(AudioStream {
                index: s.index,
                codec: s.codec.clone(),
                language: s.language.clone(),
                title: s.title.clone(),
                channels: s.channels,
                bitrate_kbps: None,
                default: s.default,
            }),
            "subtitle" => m.subs.push(SubStream {
                index: s.index,
                codec: s.codec.clone(),
                language: s.language.clone(),
                title: s.title.clone(),
                default: s.default,
                forced: s.forced,
            }),
            _ => {}
        }
    }
    m
}

fn browser() -> ClientProfile {
    ClientProfile {
        containers: vec!["mp4".into(), "webm".into()],
        video_codecs: vec!["h264".into()],
        audio_codecs: vec!["aac".into(), "mp3".into()],
        max_height: Some(1080),
        subtitles: vec!["vtt".into()],
        hls: true,
        ..Default::default()
    }
}

fn ffprobe_json(file: &Path) -> serde_json::Value {
    let o = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_streams",
            "-show_format",
        ])
        .arg(file)
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "ffprobe: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    serde_json::from_slice(&o.stdout).unwrap()
}

fn assert_decodes(file: &Path) {
    let o = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(file)
        .args(["-f", "null", "-"])
        .output()
        .unwrap();
    assert!(
        o.status.success() && o.stderr.is_empty(),
        "decode errors: {}",
        String::from_utf8_lossy(&o.stderr)
    );
}

fn stream<'a>(j: &'a serde_json::Value, kind: &str) -> &'a serde_json::Value {
    j["streams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["codec_type"] == kind)
        .unwrap_or_else(|| panic!("no {kind} stream in {j}"))
}

fn start_time(j: &serde_json::Value) -> f64 {
    stream(j, "video")["start_time"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap()
}

async fn get(client: &reqwest::Client, url: &str) -> (reqwest::StatusCode, bytes::Bytes) {
    let r = client.get(url).send().await.unwrap();
    let s = r.status();
    (s, r.bytes().await.unwrap())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn remux_and_transcode_through_the_real_router() {
    if !have("ffmpeg") || !have("ffprobe") {
        eprintln!("SKIP: ffmpeg/ffprobe not installed");
        return;
    }
    let root = std::env::temp_dir().join(format!("tachyon-playback-it-{}", std::process::id()));
    let media = root.join("media");
    std::fs::create_dir_all(&media).unwrap();
    let cache = root.join("cache");

    // h264+aac and hevc+ac3 in Matroska, a keyframe every 2 s; one with SRT and ASS subtitles
    let v264 = [
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=320x180:rate=24:duration=14",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=14",
    ];
    ffmpeg_ok(
        &media,
        "h264.mkv",
        &[
            &v264[..],
            &[
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-g",
                "48",
                "-keyint_min",
                "48",
                "-sc_threshold",
                "0",
                "-c:a",
                "aac",
                "-f",
                "matroska",
            ],
        ]
        .concat(),
    );
    ffmpeg_ok(
        &media,
        "hevc.mkv",
        &[
            &v264[..],
            &[
                "-c:v",
                "libx265",
                "-preset",
                "ultrafast",
                "-x265-params",
                "keyint=48:min-keyint=48:scenecut=0:log-level=none",
                "-c:a",
                "ac3",
                "-ac",
                "6",
                "-f",
                "matroska",
            ],
        ]
        .concat(),
    );
    ffmpeg_ok(
        &media,
        "surround.mkv",
        &[
            &v264[..],
            &[
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-g",
                "48",
                "-keyint_min",
                "48",
                "-sc_threshold",
                "0",
                "-c:a",
                "ac3",
                "-ac",
                "6",
                "-f",
                "matroska",
            ],
        ]
        .concat(),
    );
    std::fs::write(media.join("subs.srt.src"), "1\n00:00:01,000 --> 00:00:03,000\nHello <i>embedded</i>\n\n2\n00:00:05,000 --> 00:00:06,500\nSecond\n").unwrap();
    std::fs::write(
        media.join("subs.en.srt"),
        "1\n00:00:02,000 --> 00:00:04,000\nHello sidecar\n",
    )
    .unwrap();
    let srt = media.join("subs.srt.src");
    ffmpeg_ok(
        &media,
        "subs.mkv",
        &[
            &v264[..],
            &[
                "-f",
                "srt",
                "-i",
                srt.to_str().unwrap(),
                "-map",
                "0:v",
                "-map",
                "1:a",
                "-map",
                "2:s",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-g",
                "48",
                "-keyint_min",
                "48",
                "-sc_threshold",
                "0",
                "-c:a",
                "aac",
                "-c:s",
                "srt",
                "-metadata:s:s:0",
                "language=eng",
                "-f",
                "matroska",
            ],
        ]
        .concat(),
    );

    // the server: local source, /stream, and the playback routes
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let cfg = root.join("tachyon.toml");
    std::fs::write(
        &cfg,
        format!("listen = \"127.0.0.1:{port}\"\ncache_dir = {:?}\nauto_index = false\n\n[[sources]]\nname = \"local\"\nkind = \"local\"\nroot = {:?}\n", cache.to_str().unwrap(), media.to_str().unwrap()),
    )
    .unwrap();
    let app = crate::load(&cfg).unwrap();
    let settings = crate::playback::PlaybackSettings {
        max_transcodes: 1,
        ..Default::default()
    };
    let svc: Arc<PlaybackService> =
        crate::playback::build(app.clone(), &settings, &cache, port, None)
            .await
            .expect("ffmpeg playback");
    let router = crate::stream_router(app.clone())
        .nest("/api/v1", tachyon_api::playback_router(svc.clone()));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap()
    });
    let base = format!("http://127.0.0.1:{port}");
    let client = reqwest::Client::new();

    // the stream itself works with ranges
    let r = client
        .get(format!("{base}/stream/local/h264.mkv"))
        .header("range", "bytes=0-3")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 206);
    assert_eq!(&r.bytes().await.unwrap()[..], &[0x1A, 0x45, 0xDF, 0xA3]);

    let start = |id: &str, file: &str, profile: ClientProfile, audio: Option<i32>| {
        let svc = svc.clone();
        let (id, file) = (id.to_string(), file.to_string());
        async move {
            let probe = svc.probe("local", &file).await.expect("probe");
            svc.start(StartRequest {
                id,
                source: "local".into(),
                path: file,
                media: media_info(&probe),
                request: PlayRequest {
                    profile: Some(profile),
                    audio_index: audio,
                    ..Default::default()
                },
                start_ms: 0,
                loudness_lufs: None,
            })
            .await
        }
    };

    // ---- remux: copy H.264, repackage from Matroska ----
    let s = start("aaaaaaaaaaaaaaaaaaaaaaaa", "h264.mkv", browser(), None)
        .await
        .unwrap();
    assert_eq!(s.decision.method, Method::Remux, "{:?}", s.decision.reasons);
    assert!(s
        .decision
        .reasons
        .iter()
        .any(|r| r.contains("container mkv")));
    let hls = format!("{base}/api/v1/hls/aaaaaaaaaaaaaaaaaaaaaaaa");
    let (st, master) = get(&client, &format!("{hls}/master.m3u8")).await;
    assert_eq!(st, 200);
    assert!(String::from_utf8_lossy(&master).contains("#EXT-X-STREAM-INF"));
    let (_, index) = get(&client, &format!("{hls}/index.m3u8")).await;
    let index = String::from_utf8(index.to_vec()).unwrap();
    assert!(index.contains("#EXT-X-MAP:URI=\"init.mp4\"") && index.contains("#EXT-X-ENDLIST"));
    let segs = index.matches("#EXTINF").count();
    assert!((3..=4).contains(&segs), "14 s in 4 s segments: {index}");
    let t0 = Instant::now();
    let (st, init) = get(&client, &format!("{hls}/init.mp4")).await;
    assert_eq!(st, 200);
    let (st, seg0) = get(&client, &format!("{hls}/0.m4s")).await;
    assert_eq!(st, 200);
    let remux_first = t0.elapsed();
    eprintln!(
        "REMUX time to first segment (init + 0.m4s): {} ms",
        remux_first.as_millis()
    );
    let f = root.join("remux0.mp4");
    std::fs::write(&f, [&init[..], &seg0[..]].concat()).unwrap();
    let j = ffprobe_json(&f);
    assert_eq!(stream(&j, "video")["codec_name"], "h264");
    assert_eq!(stream(&j, "audio")["codec_name"], "aac");
    assert!(start_time(&j).abs() < 0.2, "{}", start_time(&j));
    assert_decodes(&f);
    // the next segments continue on the timeline
    let (_, seg1) = get(&client, &format!("{hls}/1.m4s")).await;
    let f = root.join("remux1.mp4");
    std::fs::write(&f, [&init[..], &seg1[..]].concat()).unwrap();
    let j = ffprobe_json(&f);
    assert!(
        (start_time(&j) - 4.0).abs() < 0.3,
        "segment 1 starts at {}",
        start_time(&j)
    );
    assert_decodes(&f);
    // seeking: a far segment of a fresh session restarts ffmpeg there
    start("bbbbbbbbbbbbbbbbbbbbbbbb", "h264.mkv", browser(), None)
        .await
        .unwrap();
    let hls_b = format!("{base}/api/v1/hls/bbbbbbbbbbbbbbbbbbbbbbbb");
    let t0 = Instant::now();
    let (st, seg2) = get(&client, &format!("{hls_b}/2.m4s")).await;
    assert_eq!(st, 200);
    eprintln!(
        "REMUX seek to segment 2 (no init yet): {} ms",
        t0.elapsed().as_millis()
    );
    let (_, init_b) = get(&client, &format!("{hls_b}/init.mp4")).await;
    let f = root.join("remux2.mp4");
    std::fs::write(&f, [&init_b[..], &seg2[..]].concat()).unwrap();
    let j = ffprobe_json(&f);
    assert!(
        (start_time(&j) - 8.0).abs() < 0.3,
        "segment 2 starts at {}",
        start_time(&j)
    );
    assert_decodes(&f);
    // jump back: restarts again
    let (st, seg0b) = get(&client, &format!("{hls_b}/0.m4s")).await;
    assert_eq!(st, 200);
    let f = root.join("remux0b.mp4");
    std::fs::write(&f, [&init_b[..], &seg0b[..]].concat()).unwrap();
    assert!(start_time(&ffprobe_json(&f)).abs() < 0.2);
    assert_eq!(get(&client, &format!("{hls_b}/99.m4s")).await.0, 404);
    assert_eq!(
        get(
            &client,
            &format!("{base}/api/v1/hls/nosuchsession/master.m3u8")
        )
        .await
        .0,
        // the server restarted, or the session ended: players start a new one (410 session_ended)
        410
    );

    // ---- a TV app that plays stereo: AC-3 5.1 is mixed down here, the picture is copied ----
    let tv = |channels: Option<i32>| ClientProfile {
        containers: vec!["mkv".into(), "mp4".into()],
        video_codecs: vec!["h264".into()],
        audio_codecs: vec!["aac".into(), "ac3".into()],
        max_height: Some(1080),
        hls: true,
        max_audio_channels: channels,
        ..Default::default()
    };
    let as_is = start("eeeeeeeeeeeeeeeeeeeeeeee", "surround.mkv", tv(None), None)
        .await
        .unwrap();
    assert_eq!(
        as_is.decision.method,
        Method::Direct,
        "{:?}",
        as_is.decision.reasons
    );
    let s = start(
        "ffffffffffffffffffffffff",
        "surround.mkv",
        tv(Some(2)),
        None,
    )
    .await
    .unwrap();
    assert_eq!(s.decision.method, Method::Remux, "{:?}", s.decision.reasons);
    let hls_f = format!("{base}/api/v1/hls/ffffffffffffffffffffffff");
    let (_, init) = get(&client, &format!("{hls_f}/init.mp4")).await;
    let (st, seg0) = get(&client, &format!("{hls_f}/0.m4s")).await;
    assert_eq!(st, 200);
    let f = root.join("stereo0.mp4");
    std::fs::write(&f, [&init[..], &seg0[..]].concat()).unwrap();
    let j = ffprobe_json(&f);
    assert_eq!(stream(&j, "video")["codec_name"], "h264", "picture copied");
    assert_eq!(stream(&j, "audio")["codec_name"], "aac");
    assert_eq!(
        stream(&j, "audio")["channels"],
        2,
        "mixed down by the server"
    );
    assert_decodes(&f);

    // ---- transcode: HEVC + AC-3 for a browser ----
    let s = start("cccccccccccccccccccccccc", "hevc.mkv", browser(), None)
        .await
        .unwrap();
    assert_eq!(
        s.decision.method,
        Method::Transcode,
        "{:?}",
        s.decision.reasons
    );
    assert!(s
        .decision
        .reasons
        .iter()
        .any(|r| r.contains("video codec hevc")));
    // only one transcode at a time in this test
    match start("dddddddddddddddddddddddd", "hevc.mkv", browser(), None).await {
        Err(StartError::Busy(1)) => {}
        other => panic!("expected Busy(1), got {other:?}"),
    }
    let hls_c = format!("{base}/api/v1/hls/cccccccccccccccccccccccc");
    let t0 = Instant::now();
    let (st, init) = get(&client, &format!("{hls_c}/init.mp4")).await;
    assert_eq!(st, 200);
    let (st, seg0) = get(&client, &format!("{hls_c}/0.m4s")).await;
    assert_eq!(st, 200);
    eprintln!(
        "TRANSCODE time to first segment (init + 0.m4s): {} ms",
        t0.elapsed().as_millis()
    );
    let f = root.join("tc0.mp4");
    std::fs::write(&f, [&init[..], &seg0[..]].concat()).unwrap();
    let j = ffprobe_json(&f);
    assert_eq!(stream(&j, "video")["codec_name"], "h264");
    assert_eq!(stream(&j, "audio")["codec_name"], "aac");
    assert_eq!(stream(&j, "audio")["channels"], 2, "downmixed to stereo");
    assert!(start_time(&j).abs() < 0.2);
    assert_decodes(&f);
    let (_, seg3) = get(&client, &format!("{hls_c}/3.m4s")).await;
    let f = root.join("tc3.mp4");
    std::fs::write(&f, [&init[..], &seg3[..]].concat()).unwrap();
    let j = ffprobe_json(&f);
    assert!(
        (start_time(&j) - 12.0).abs() < 0.3,
        "segment 3 starts at {}",
        start_time(&j)
    );
    assert_decodes(&f);

    // stopping kills ffmpeg and removes the temp dir
    let dir = cache.join("transcode/sessions/cccccccccccccccccccccccc");
    assert!(dir.exists());
    svc.stop("cccccccccccccccccccccccc").await;
    assert!(!dir.exists());
    tokio::time::sleep(Duration::from_millis(300)).await;
    if let Ok(o) = Command::new("pgrep")
        .args(["-f", "cccccccccccccccccccccccc"])
        .output()
    {
        assert!(
            String::from_utf8_lossy(&o.stdout).trim().is_empty(),
            "ffmpeg still running: {}",
            String::from_utf8_lossy(&o.stdout)
        );
    }
    // a slot is free again
    start("dddddddddddddddddddddddd", "hevc.mkv", browser(), None)
        .await
        .unwrap();
    svc.stop("dddddddddddddddddddddddd").await;

    // ---- subtitles: embedded SRT and a sidecar, as WebVTT ----
    let s = start("eeeeeeeeeeeeeeeeeeeeeeee", "subs.mkv", browser(), None)
        .await
        .unwrap();
    assert_eq!(s.subtitles.len(), 2, "{:?}", s.subtitles);
    assert!(!s.subtitles[0].external && s.subtitles[1].external && s.subtitles[1].index == 1000);
    assert_eq!(s.subtitles[1].language.as_deref(), Some("eng"));
    let (st, vtt) = get(
        &client,
        &format!(
            "{base}/api/v1/subtitles/eeeeeeeeeeeeeeeeeeeeeeee/{}.vtt",
            s.subtitles[0].index
        ),
    )
    .await;
    assert_eq!(st, 200);
    let vtt = String::from_utf8(vtt.to_vec()).unwrap();
    assert!(
        vtt.starts_with("WEBVTT")
            && (vtt.contains("00:01.0") || vtt.contains("00:00:01.0"))
            && vtt.contains("-->")
            && vtt.contains("embedded"),
        "{vtt}"
    );
    assert!(
        cache
            .join("transcode/subs")
            .read_dir()
            .unwrap()
            .next()
            .is_some(),
        "extraction is cached on disk"
    );
    let (st, vtt) = get(
        &client,
        &format!("{base}/api/v1/subtitles/eeeeeeeeeeeeeeeeeeeeeeee/1000.vtt"),
    )
    .await;
    assert_eq!(st, 200);
    assert!(String::from_utf8_lossy(&vtt).contains("00:00:02.000 --> 00:00:04.000\nHello sidecar"));
    assert_eq!(
        get(
            &client,
            &format!("{base}/api/v1/subtitles/eeeeeeeeeeeeeeeeeeeeeeee/77.vtt")
        )
        .await
        .0,
        404
    );
    svc.stop("eeeeeeeeeeeeeeeeeeeeeeee").await;

    // ---- tracks come from ffprobe on the loopback stream ----
    let p = svc.probe("local", "hevc.mkv").await.unwrap();
    assert_eq!(p.container, "mkv");
    assert!(
        p.streams.iter().any(|s| s.codec == "hevc")
            && p.streams
                .iter()
                .any(|s| s.codec == "ac3" && s.channels == Some(6))
    );
    // keyframes came from the Matroska cues of the cached open index
    use tachyon_playback::Backend;
    let b = crate::playback::LoopbackBackend {
        app: app.clone(),
        port,
        tokens: None,
    };
    let kf = b.keyframes("local", "h264.mkv").await.expect("cues");
    assert!(
        kf.len() >= 6 && kf[0].abs() < 0.1 && (kf[1] - 2.0).abs() < 0.1,
        "{kf:?}"
    );

    svc.stop("aaaaaaaaaaaaaaaaaaaaaaaa").await;
    svc.stop("bbbbbbbbbbbbbbbbbbbbbbbb").await;
    let _ = std::fs::remove_dir_all(&root);
}
