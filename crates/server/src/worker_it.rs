//! Remote transcode workers end to end: the real router with the worker routes, an in-process
//! `tachyon worker` loop running software ffmpeg, a session transcoded through it, a worker
//! killed mid-job (the job falls back to a local ffmpeg), and authentication failures.
//! Skipped when ffmpeg or ffprobe is missing.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tachyon_api::auth::Tokens;
use tachyon_playback::media::{AudioStream, MediaInfo, VideoStream};
use tachyon_playback::{ClientProfile, Method, PlayRequest, PlaybackService, StartRequest};

use crate::worker::WorkerArgs;

const KEY: &str = "test-worker-key";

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

/// HEVC + AC-3 in Matroska with a keyframe every 2 s: a browser has to transcode it.
fn make_hevc(media: &Path, secs: u32) {
    let dur = secs.to_string();
    let v = [
        "-f",
        "lavfi",
        "-i",
        &format!("testsrc=size=320x180:rate=24:duration={dur}"),
        "-f",
        "lavfi",
        "-i",
        &format!("sine=frequency=440:duration={dur}"),
    ];
    let rest = [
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
    ];
    ffmpeg_ok(media, "hevc.mkv", &[&v[..], &rest[..]].concat());
}

fn media_info(secs: i64) -> MediaInfo {
    MediaInfo {
        container: "mkv".into(),
        duration_ms: Some(secs * 1000),
        video: Some(VideoStream {
            index: 0,
            codec: "hevc".into(),
            width: Some(320),
            height: Some(180),
            bitrate_kbps: None,
            hdr: None,
            pix_fmt: None,
        }),
        audio: vec![AudioStream {
            index: 1,
            codec: "ac3".into(),
            language: None,
            title: None,
            channels: Some(6),
            bitrate_kbps: None,
            default: true,
        }],
        ..Default::default()
    }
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

fn video_start(file: &Path) -> f64 {
    let o = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=start_time",
            "-of",
            "csv=p=0",
        ])
        .arg(file)
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout)
        .trim()
        .parse()
        .unwrap_or_else(|_| {
            panic!(
                "start_time of {}: {}",
                file.display(),
                String::from_utf8_lossy(&o.stderr)
            )
        })
}

struct Env {
    root: PathBuf,
    base: String,
    svc: Arc<PlaybackService>,
    tokens: Tokens,
    client: reqwest::Client,
}

impl Env {
    async fn new(name: &str, secs: u32, settings: crate::playback::PlaybackSettings) -> Self {
        let root =
            std::env::temp_dir().join(format!("tachyon-worker-it-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let media = root.join("media");
        std::fs::create_dir_all(&media).unwrap();
        make_hevc(&media, secs);
        let cache = root.join("cache");
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let cfg = root.join("tachyon.toml");
        std::fs::write(&cfg, format!("listen = \"127.0.0.1:{port}\"\ncache_dir = {:?}\nauto_index = false\n\n[[sources]]\nname = \"local\"\nkind = \"local\"\nroot = {:?}\n", cache.to_str().unwrap(), media.to_str().unwrap())).unwrap();
        let app = crate::load(&cfg).unwrap();
        let tokens = Tokens::new(b"server-secret".to_vec(), 3600);
        let svc =
            crate::playback::build(app.clone(), &settings, &cache, port, Some(tokens.clone()))
                .await
                .expect("ffmpeg playback");
        let router =
            crate::stream_router(app).nest("/api/v1", tachyon_api::playback_router(svc.clone()));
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
        Self {
            root,
            base: format!("http://127.0.0.1:{port}"),
            svc,
            tokens,
            client: reqwest::Client::new(),
        }
    }

    fn settings() -> crate::playback::PlaybackSettings {
        crate::playback::PlaybackSettings {
            max_transcodes: 1,
            worker_key: Some(KEY.into()),
            ..Default::default()
        }
    }

    async fn play(&self, id: &str, secs: i64) {
        let started = self
            .svc
            .start(StartRequest {
                id: id.into(),
                source: "local".into(),
                path: "hevc.mkv".into(),
                media: media_info(secs),
                request: PlayRequest {
                    profile: Some(browser()),
                    ..Default::default()
                },
                start_ms: 0,
                loudness_lufs: None,
            })
            .await
            .expect("session starts");
        assert_eq!(
            started.decision.method,
            Method::Transcode,
            "{:?}",
            started.decision.reasons
        );
    }

    fn session_dir(&self, id: &str) -> PathBuf {
        self.root.join("cache/transcode/sessions").join(id)
    }

    async fn get(&self, path: &str) -> (reqwest::StatusCode, bytes::Bytes) {
        let r = self
            .client
            .get(format!("{}/api/v1{path}", self.base))
            .send()
            .await
            .unwrap();
        (r.status(), r.bytes().await.unwrap())
    }

    /// A request to the worker routes: (status, body).
    async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        key: Option<&str>,
        body: Vec<u8>,
    ) -> (reqwest::StatusCode, String) {
        let mut r = self
            .client
            .request(method, format!("{}/api/v1/workers/{path}", self.base))
            .header("content-type", "application/json")
            .body(body);
        if let Some(k) = key {
            r = r.header("authorization", format!("Bearer {k}"));
        }
        let res = r.send().await.unwrap();
        (res.status(), res.text().await.unwrap())
    }

    fn worker_args(&self, name: &str, ffmpeg: &str) -> WorkerArgs {
        WorkerArgs {
            server: self.base.clone(),
            key: KEY.into(),
            hwaccel: "none".into(),
            device: None,
            slots: 2,
            ffmpeg: ffmpeg.into(),
            name: Some(name.into()),
            work_dir: Some(self.root.join(format!("worker-{name}"))),
        }
    }

    async fn wait_for_worker(&self) {
        let t0 = Instant::now();
        while self.svc.workers().unwrap().list().is_empty() {
            assert!(
                t0.elapsed() < Duration::from_secs(20),
                "the worker never registered"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_session_is_transcoded_by_a_worker() {
    if !have("ffmpeg") || !have("ffprobe") {
        eprintln!("SKIP: ffmpeg/ffprobe not installed");
        return;
    }
    let env = Env::new("happy", 14, Env::settings()).await;
    let worker = tokio::spawn(crate::worker::run(env.worker_args("gpu-box", "ffmpeg")));
    env.wait_for_worker().await;
    let hub = env.svc.workers().unwrap().clone();
    let w = &hub.list()[0];
    assert_eq!(
        (
            w.name.as_str(),
            w.hwaccel.as_str(),
            w.slots,
            w.slots_in_use,
            w.online
        ),
        ("gpu-box", "none", 2, 0, true)
    );
    assert!(
        w.encoders.iter().any(|e| e == "libx264"),
        "{:?}",
        w.encoders
    );

    // a second transcode fits: the worker's slots add to max_transcodes = 1
    env.play("aaaaaaaaaaaaaaaaaaaaaaaa", 14).await;
    env.play("bbbbbbbbbbbbbbbbbbbbbbbb", 14).await;
    env.svc.stop("bbbbbbbbbbbbbbbbbbbbbbbb").await;

    let hls = "/hls/aaaaaaaaaaaaaaaaaaaaaaaa";
    let t0 = Instant::now();
    let (st, init) = env.get(&format!("{hls}/init.mp4")).await;
    assert_eq!(st, 200);
    let (st, seg0) = env.get(&format!("{hls}/0.m4s")).await;
    assert_eq!(st, 200);
    eprintln!(
        "WORKER time to first segment (init + 0.m4s): {} ms",
        t0.elapsed().as_millis()
    );
    let dir = env.session_dir("aaaaaaaaaaaaaaaaaaaaaaaa");
    assert!(
        !dir.join("ffmpeg.log").exists(),
        "no local ffmpeg ran: the worker did"
    );
    let info = hub.list();
    assert_eq!(info[0].slots_in_use, 1);
    assert_eq!(info[0].jobs[0].session, "aaaaaaaaaaaaaaaaaaaaaaaa");

    // segments are ordinary HLS segments on the plan's timeline
    let f = env.root.join("w0.mp4");
    std::fs::write(&f, [&init[..], &seg0[..]].concat()).unwrap();
    assert!(video_start(&f).abs() < 0.2);
    assert_decodes(&f);
    let (st, seg3) = env.get(&format!("{hls}/3.m4s")).await;
    assert_eq!(st, 200);
    let f = env.root.join("w3.mp4");
    std::fs::write(&f, [&init[..], &seg3[..]].concat()).unwrap();
    assert!(
        (video_start(&f) - 12.0).abs() < 0.3,
        "segment 3 starts at {}",
        video_start(&f)
    );
    assert_decodes(&f);
    assert!(env
        .get(&format!("{hls}/index.m3u8"))
        .await
        .1
        .starts_with(b"#EXTM3U"));

    // a seek on a fresh session starts the worker's ffmpeg at that segment
    env.play("cccccccccccccccccccccccc", 14).await;
    let (st, seg2) = env.get("/hls/cccccccccccccccccccccccc/2.m4s").await;
    assert_eq!(st, 200);
    let (_, init_c) = env.get("/hls/cccccccccccccccccccccccc/init.mp4").await;
    let f = env.root.join("w2.mp4");
    std::fs::write(&f, [&init_c[..], &seg2[..]].concat()).unwrap();
    assert!(
        (video_start(&f) - 8.0).abs() < 0.3,
        "segment 2 starts at {}",
        video_start(&f)
    );
    assert_decodes(&f);
    assert!(!env
        .session_dir("cccccccccccccccccccccccc")
        .join("ffmpeg.log")
        .exists());

    // stopping a session cancels its job and the worker cleans up
    env.svc.stop("aaaaaaaaaaaaaaaaaaaaaaaa").await;
    env.svc.stop("cccccccccccccccccccccccc").await;
    let t0 = Instant::now();
    while hub.list()[0].slots_in_use > 0
        || std::fs::read_dir(env.root.join("worker-gpu-box"))
            .map(|d| d.count())
            .unwrap_or(0)
            > 0
    {
        assert!(
            t0.elapsed() < Duration::from_secs(10),
            "worker did not stop: {:?}",
            hub.list()
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    worker.abort();
    let _ = std::fs::remove_dir_all(&env.root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn killing_the_worker_mid_job_falls_back_to_a_local_ffmpeg() {
    if !have("ffmpeg") || !have("ffprobe") {
        eprintln!("SKIP: ffmpeg/ffprobe not installed");
        return;
    }
    let mut settings = Env::settings();
    settings.worker_dead_secs = 3;
    settings.worker_stall_secs = 30;
    let env = Env::new("kill", 60, settings).await;
    // a worker whose ffmpeg runs in real time, so it is still busy when it dies
    let slow = env.root.join("slow-ffmpeg.sh");
    std::fs::write(&slow, "#!/bin/sh\nexec ffmpeg -re \"$@\"\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let worker = tokio::spawn(crate::worker::run(
        env.worker_args("doomed", slow.to_str().unwrap()),
    ));
    env.wait_for_worker().await;
    let hub = env.svc.workers().unwrap().clone();
    env.play("dddddddddddddddddddddddd", 60).await;
    let hls = "/hls/dddddddddddddddddddddddd";
    let dir = env.session_dir("dddddddddddddddddddddddd");

    let (st, init) = env.get(&format!("{hls}/init.mp4")).await;
    assert_eq!(st, 200);
    let (st, seg0) = env.get(&format!("{hls}/0.m4s")).await;
    assert_eq!(st, 200);
    assert!(
        !dir.join("ffmpeg.log").exists(),
        "the worker is producing it"
    );
    assert_eq!(hub.list()[0].slots_in_use, 1);

    // the worker dies (its ffmpeg with it)
    worker.abort();
    let _ = worker.await;
    let t0 = Instant::now();
    let (st, seg1) = env.get(&format!("{hls}/1.m4s")).await;
    assert_eq!(st, 200);
    let (st, seg2) = env.get(&format!("{hls}/2.m4s")).await;
    assert_eq!(st, 200);
    eprintln!(
        "FALLBACK segments 1-2 after the worker died: {} ms",
        t0.elapsed().as_millis()
    );
    assert!(dir.join("ffmpeg.log").exists(), "a local ffmpeg took over");
    let info = &hub.list()[0];
    assert_eq!(info.slots_in_use, 0);
    assert!(!info.online, "no heartbeats any more");
    // the segments, whoever made them, decode and sit on the timeline
    for (n, seg) in [(0, &seg0), (1, &seg1), (2, &seg2)] {
        let f = env.root.join(format!("k{n}.mp4"));
        std::fs::write(&f, [&init[..], &seg[..]].concat()).unwrap();
        assert!(
            (video_start(&f) - 4.0 * n as f64).abs() < 0.3,
            "segment {n} starts at {}",
            video_start(&f)
        );
        assert_decodes(&f);
    }
    // later transcodes start locally too: there is no live worker (and no spare slot)
    env.svc.stop("dddddddddddddddddddddddd").await;
    env.play("eeeeeeeeeeeeeeeeeeeeeeee", 60).await;
    let (st, _) = env.get("/hls/eeeeeeeeeeeeeeeeeeeeeeee/0.m4s").await;
    assert_eq!(st, 200);
    assert!(env
        .session_dir("eeeeeeeeeeeeeeeeeeeeeeee")
        .join("ffmpeg.log")
        .exists());
    env.svc.stop("eeeeeeeeeeeeeeeeeeeeeeee").await;
    let _ = std::fs::remove_dir_all(&env.root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn workers_authenticate_and_get_rewritten_arguments() {
    if !have("ffmpeg") || !have("ffprobe") {
        eprintln!("SKIP: ffmpeg/ffprobe not installed");
        return;
    }
    use reqwest::Method as M;
    let env = Env::new("auth", 12, Env::settings()).await;
    let reg = serde_json::json!({ "name": "fake", "serverUrl": "http://worker-view.invalid:8790/", "hwaccel": "none", "encoders": ["libx264", "aac"], "filters": [], "slots": 1 }).to_string();

    // ---- keys ----
    let (st, _) = env
        .call(M::POST, "register", None, reg.clone().into_bytes())
        .await;
    assert_eq!(st, 401, "no key");
    for bad in ["wrong", "", "test-worker-key-", "test-worker-ke"] {
        assert_eq!(
            env.call(M::POST, "register", Some(bad), reg.clone().into_bytes())
                .await
                .0,
            401,
            "{bad:?}"
        );
    }
    let user_token = env.tokens.issue(1, 1, chrono_now());
    assert_eq!(
        env.call(
            M::POST,
            "register",
            Some(&user_token),
            reg.clone().into_bytes()
        )
        .await
        .0,
        401,
        "a user token is not a worker key"
    );
    assert_eq!(
        env.call(M::GET, "someone/poll?wait=0", Some("wrong"), vec![])
            .await
            .0,
        401
    );
    assert_eq!(
        env.call(M::POST, "someone/heartbeat", None, vec![]).await.0,
        401
    );
    assert_eq!(
        env.call(
            M::PUT,
            "jobs/j1/segments/raw_00000.mp4",
            Some("wrong"),
            b"x".to_vec()
        )
        .await
        .0,
        401
    );
    assert_eq!(
        env.call(
            M::POST,
            "jobs/j1/finish",
            Some("wrong"),
            br#"{"ok":true}"#.to_vec()
        )
        .await
        .0,
        401
    );
    assert!(
        env.svc.workers().unwrap().list().is_empty(),
        "nothing registered with a bad key"
    );
    // the other header works too
    let r = env
        .client
        .post(format!("{}/api/v1/workers/register", env.base))
        .header("x-worker-key", KEY)
        .header("content-type", "application/json")
        .body(reg.clone())
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(
        env.call(
            M::POST,
            "register",
            Some(KEY),
            br#"{"name":"x","serverUrl":"http://h","slots":0}"#.to_vec()
        )
        .await
        .0,
        400,
        "no slots"
    );
    assert_eq!(
        env.call(M::POST, "register", Some(KEY), b"not json".to_vec())
            .await
            .0,
        400,
        "garbage body"
    );

    // registering again under the same name replaces the entry
    let (st, body) = env
        .call(M::POST, "register", Some(KEY), reg.clone().into_bytes())
        .await;
    assert_eq!(st, 200);
    let id = serde_json::from_str::<serde_json::Value>(&body).unwrap()["workerId"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(env.svc.workers().unwrap().list().len(), 1);
    assert_eq!(
        env.call(M::POST, "nobody/heartbeat", Some(KEY), vec![])
            .await
            .0,
        404
    );
    assert_eq!(
        env.call(M::GET, "nobody/poll?wait=0", Some(KEY), vec![])
            .await
            .0,
        404
    );
    assert_eq!(
        env.call(M::POST, &format!("{id}/heartbeat"), Some(KEY), vec![])
            .await
            .0,
        204
    );
    assert_eq!(
        env.call(
            M::PUT,
            "jobs/nojob/segments/raw_00000.mp4",
            Some(KEY),
            b"x".to_vec()
        )
        .await
        .0,
        404
    );

    // ---- the job message ----
    env.play("ffffffffffffffffffffffff", 12).await;
    let svc = env.svc.clone();
    let waiter = tokio::spawn(async move {
        svc.media_segment("ffffffffffffffffffffffff", 2)
            .await
            .map(|b| b.len())
    });
    let (st, body) = env
        .call(M::GET, &format!("{id}/poll?wait=10"), Some(KEY), vec![])
        .await;
    assert_eq!(st, 200);
    let msgs: Vec<serde_json::Value> = serde_json::from_str(&body).unwrap();
    assert_eq!(msgs.len(), 1, "{body}");
    let job = &msgs[0];
    assert_eq!(
        (
            job["type"].as_str(),
            job["session"].as_str(),
            job["firstSegment"].as_u64()
        ),
        (Some("job"), Some("ffffffffffffffffffffffff"), Some(2))
    );
    let job_id = job["jobId"].as_str().unwrap().to_string();
    let args: Vec<String> = job["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap().to_string())
        .collect();
    let input = &args[args.iter().position(|a| a == "-i").unwrap() + 1];
    let prefix = "http://worker-view.invalid:8790/stream/local/hevc.mkv?token=";
    assert!(
        input.starts_with(prefix),
        "input is an absolute server URL with a token: {input}"
    );
    let claims = env
        .tokens
        .verify(&input[prefix.len()..], chrono_now())
        .expect("signed stream token");
    assert_eq!(claims.user, -1, "the token opens /stream only");
    assert!(claims.expires - chrono_now() <= 2 * 3600 + 5, "short-lived");
    assert!(!args.iter().any(|a| a.contains("127.0.0.1") || a.contains(&env.root.to_string_lossy().to_string())), "nothing local leaks: {args:?}");
    assert_eq!(
        args.last().unwrap(),
        "raw_%05d.mp4",
        "relative output for the worker's scratch folder"
    );
    let pos = args
        .iter()
        .position(|a| a == "-segment_start_number")
        .unwrap();
    assert_eq!(args[pos + 1], "2");
    assert!(args.iter().any(|a| a == "libx264") && args.iter().any(|a| a == "aac"));

    // ---- uploads and cancellation ----
    let dir = env.session_dir("ffffffffffffffffffffffff");
    assert_eq!(
        env.call(
            M::PUT,
            &format!("jobs/{job_id}/segments/raw_00001.mp4"),
            Some(KEY),
            b"x".to_vec()
        )
        .await
        .0,
        400,
        "before the job's first segment"
    );
    assert_eq!(
        env.call(
            M::PUT,
            &format!("jobs/{job_id}/segments/..%2Fevil.mp4"),
            Some(KEY),
            b"x".to_vec()
        )
        .await
        .0,
        400
    );
    assert_eq!(
        env.call(
            M::PUT,
            &format!("jobs/{job_id}/segments/raw_00002.mp4"),
            Some(KEY),
            b"partial".to_vec()
        )
        .await
        .0,
        204
    );
    assert_eq!(
        std::fs::read(dir.join("raw_00002.mp4")).unwrap(),
        b"partial"
    );
    env.svc.stop("ffffffffffffffffffffffff").await;
    let (_, body) = env
        .call(M::GET, &format!("{id}/poll?wait=5"), Some(KEY), vec![])
        .await;
    assert!(
        body.contains("\"cancel\"") && body.contains(&job_id),
        "{body}"
    );
    assert_eq!(
        env.call(
            M::PUT,
            &format!("jobs/{job_id}/segments/raw_00003.mp4"),
            Some(KEY),
            b"x".to_vec()
        )
        .await
        .0,
        410,
        "cancelled jobs are told to stop"
    );
    assert!(!dir.exists() || !dir.join("raw_00003.mp4").exists());
    waiter.abort();
    // The slot is handed back by the cancelled job's own task, which may still be unwinding.
    let mut freed = false;
    for _ in 0..50 {
        if env.svc.workers().unwrap().list()[0].slots_in_use == 0 {
            freed = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(freed, "the cancelled job's slot is freed");
    let _ = std::fs::remove_dir_all(&env.root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_worker_key_the_feature_is_off() {
    if !have("ffmpeg") || !have("ffprobe") {
        eprintln!("SKIP: ffmpeg/ffprobe not installed");
        return;
    }
    let env = Env::new(
        "off",
        6,
        crate::playback::PlaybackSettings {
            worker_key: None,
            ..Default::default()
        },
    )
    .await;
    assert!(env.svc.workers().is_none());
    let (st, _) = env
        .call(reqwest::Method::POST, "register", Some(KEY), b"{}".to_vec())
        .await;
    assert_eq!(st, 404);
    let blank = crate::playback::PlaybackSettings {
        worker_key: Some("  ".into()),
        ..Default::default()
    };
    assert!(
        crate::playback::worker_settings(&blank).is_none(),
        "an empty key is off"
    );
    let _ = std::fs::remove_dir_all(&env.root);
}

fn chrono_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}
