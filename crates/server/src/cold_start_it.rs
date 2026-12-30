//! Cold-start cost on a slow remote source: an axum mock that answers every NEW range request
//! after a delay (like a debrid WebDAV bridge, 11 s in production, 500 ms here) and serves real
//! mkv/mp4 files made with ffmpeg (mkv with its cues at the end, mp4 with its moov at the end).
//! What a cold start costs is the number of requests in a row, so these count requests and time.
//! Skipped when ffmpeg or ffprobe is missing.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tachyon_playback::media::{AudioStream, MediaInfo, VideoStream};
use tachyon_playback::{ClientProfile, Method, PlayRequest, PlaybackService, StartRequest};

const DELAY_MS: u64 = 500;

fn have(bin: &str) -> bool {
    Command::new(bin)
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn make(dir: &Path, name: &str, vcodec: &[&str], acodec: &[&str], fmt: &[&str]) -> PathBuf {
    let out = dir.join(name);
    // noise, so the file is big enough for its head and its tail to be different requests
    let args = [
        &[
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:size=320x240:rate=24:duration=12,geq=random(1)*255:128:128",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=12",
        ][..],
        vcodec,
        &["-g", "48", "-keyint_min", "48", "-sc_threshold", "0"],
        acodec,
        fmt,
    ]
    .concat();
    let o = Command::new("ffmpeg")
        .args(&args)
        .arg(&out)
        .output()
        .expect("ffmpeg runs");
    assert!(
        o.status.success(),
        "ffmpeg: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    out
}

struct Mock {
    port: u16,
    /// New range requests, with their Range header.
    log: Arc<Mutex<Vec<String>>>,
}

impl Mock {
    async fn start(dir: PathBuf, delay: Duration) -> Mock {
        use axum::{extract::State, http::HeaderMap, routing::get, Router};
        type St = (PathBuf, Duration, Arc<Mutex<Vec<String>>>);
        async fn serve(
            State((dir, delay, log)): State<St>,
            axum::extract::Path(name): axum::extract::Path<String>,
            h: HeaderMap,
        ) -> axum::response::Response {
            let range = h
                .get("range")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("bytes=0-")
                .to_string();
            log.lock().unwrap().push(range.clone());
            tokio::time::sleep(delay).await;
            let Ok(data) = std::fs::read(dir.join(name)) else {
                return axum::response::Response::builder()
                    .status(404)
                    .body(axum::body::Body::empty())
                    .unwrap();
            };
            let (a, b) = range.trim_start_matches("bytes=").split_once('-').unwrap();
            let a: usize = a.parse().unwrap();
            let b: usize = if b.is_empty() {
                data.len() - 1
            } else {
                b.parse::<usize>().unwrap().min(data.len() - 1)
            };
            axum::response::Response::builder()
                .status(206)
                .header("content-range", format!("bytes {a}-{b}/{}", data.len()))
                .body(axum::body::Body::from(data[a..=b].to_vec()))
                .unwrap()
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let app = Router::new()
            .route("/*name", get(serve))
            .with_state((dir, delay, log.clone()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Mock { port, log }
    }
}

struct Rig {
    app: Arc<crate::App>,
    svc: Arc<PlaybackService>,
    base: String,
    mock: Mock,
    root: PathBuf,
}

impl Rig {
    /// Files are made into the mock's folder by `make_files`; the server runs with its remote
    /// source pointing at the mock. `sizes`: files whose size the catalog would know.
    async fn new(tag: &str, make_files: impl FnOnce(&Path), known_sizes: bool) -> Rig {
        Self::with(tag, make_files, known_sizes, 2, 2).await
    }

    async fn with(
        tag: &str,
        make_files: impl FnOnce(&Path),
        known_sizes: bool,
        segment_mb: u64,
        chunk_mb: u64,
    ) -> Rig {
        let root = std::env::temp_dir().join(format!("tachyon-cold-{tag}-{}", std::process::id()));
        let media = root.join("media");
        std::fs::create_dir_all(&media).unwrap();
        make_files(&media);
        let mock = Mock::start(media.clone(), Duration::from_millis(DELAY_MS)).await;
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let cfg = root.join("tachyon.toml");
        std::fs::write(
            &cfg,
            format!(
                "listen = \"127.0.0.1:{port}\"\ncache_dir = {:?}\nauto_index = true\nsegment_mb = {segment_mb}\nstart_chunk_mb = {chunk_mb}\n\n[[sources]]\nname = \"slow\"\nkind = \"http\"\nbase_url = \"http://127.0.0.1:{}\"\nmax_connections = 6\n",
                root.join("cache").to_str().unwrap(),
                mock.port
            ),
        )
        .unwrap();
        let app = crate::load(&cfg).unwrap();
        if known_sizes {
            // what the catalog knows about every file
            for e in std::fs::read_dir(&media).unwrap().flatten() {
                app.remember_size(
                    "slow",
                    e.file_name().to_str().unwrap(),
                    e.metadata().unwrap().len(),
                );
            }
        }
        let settings = crate::playback::PlaybackSettings {
            max_transcodes: 1,
            ..Default::default()
        };
        let svc = crate::playback::build(app.clone(), &settings, &root.join("cache"), port, None)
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
        Rig {
            app,
            svc,
            base: format!("http://127.0.0.1:{port}"),
            mock,
            root,
        }
    }

    fn upstream(&self) -> u64 {
        self.mock.log.lock().unwrap().len() as u64
    }
}

fn media_info(p: &tachyon_playback::probe::ProbeResult) -> MediaInfo {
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
        hls: true,
        ..Default::default()
    }
}

const H264: &[&str] = &["-c:v", "libx264", "-preset", "ultrafast", "-crf", "8"];
const HEVC: &[&str] = &[
    "-c:v",
    "libx265",
    "-preset",
    "ultrafast",
    "-crf",
    "12",
    "-x265-params",
    "log-level=none",
];

fn make_all(d: &Path) {
    make(d, "movie.mkv", H264, &["-c:a", "aac"], &["-f", "matroska"]);
    make(d, "movie.mp4", H264, &["-c:a", "aac"], &["-f", "mp4"]);
    make(d, "hevc.mkv", HEVC, &["-c:a", "ac3"], &["-f", "matroska"]);
}

/// Probes then starts a session and fetches its first segment; (probe ms, probe requests, total ms, total requests).
async fn play(r: &Rig, id: &str, file: &str) -> (u128, u64, u128, u64, Method) {
    let (t0, q0) = (Instant::now(), r.upstream());
    let probe = r.svc.probe("slow", file).await.expect("probe");
    let (probe_ms, probe_reqs) = (t0.elapsed().as_millis(), r.upstream() - q0);
    let started = r
        .svc
        .start(StartRequest {
            id: id.into(),
            source: "slow".into(),
            path: file.into(),
            media: media_info(&probe),
            request: PlayRequest {
                profile: Some(browser()),
                ..Default::default()
            },
            start_ms: 0,
            loudness_lufs: None,
        })
        .await
        .expect("start");
    let hls = format!("{}/api/v1/hls/{id}", r.base);
    let client = reqwest::Client::new();
    let init = client.get(format!("{hls}/init.mp4")).send().await.unwrap();
    assert_eq!(init.status(), 200, "init");
    let seg = client.get(format!("{hls}/0.m4s")).send().await.unwrap();
    assert_eq!(seg.status(), 200, "segment 0");
    assert!(seg.bytes().await.unwrap().len() > 1000);
    (
        probe_ms,
        probe_reqs,
        t0.elapsed().as_millis(),
        r.upstream() - q0,
        started.decision.method,
    )
}

fn budget(requests_in_a_row: u128) -> u128 {
    // the mock's delay per request in a row, plus ffprobe, ffmpeg and the segment itself
    requests_in_a_row * DELAY_MS as u128 + 2500
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cold_remux_start_needs_one_round_trip() {
    if !have("ffmpeg") || !have("ffprobe") {
        return;
    }
    let r = Rig::new("remux", make_all, true).await;
    let (pm, pr, tm, tr, method) = play(&r, "aaaaaaaaaaaaaaaaaaaaaaaa", "movie.mkv").await;
    eprintln!("COLD mkv remux: probe {pm} ms ({pr} requests), first segment at {tm} ms ({tr} requests): {:?}", r.mock.log.lock().unwrap());
    assert_eq!(method, Method::Remux);
    assert!(pr <= 2, "probe took {pr} requests");
    assert!(
        tr <= 2,
        "cold remux start took {tr} requests: {:?}",
        r.mock.log.lock().unwrap()
    );
    assert!(tm < budget(2), "took {tm} ms");
    std::fs::remove_dir_all(&r.root).ok();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cold_mp4_with_moov_at_the_end_probes_in_one_round_trip() {
    if !have("ffmpeg") || !have("ffprobe") {
        return;
    }
    let r = Rig::new("mp4", make_all, true).await;
    let (t0, q0) = (Instant::now(), r.upstream());
    let p = r.svc.probe("slow", "movie.mp4").await.expect("probe");
    let (ms, reqs) = (t0.elapsed().as_millis(), r.upstream() - q0);
    eprintln!(
        "COLD mp4 (moov at end) probe: {ms} ms ({reqs} requests): {:?}",
        r.mock.log.lock().unwrap()
    );
    assert_eq!(p.container, "mp4");
    assert!(reqs <= 2, "probe took {reqs} requests");
    assert!(ms < budget(2), "took {ms} ms");
    std::fs::remove_dir_all(&r.root).ok();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cold_transcode_start_needs_one_round_trip() {
    if !have("ffmpeg") || !have("ffprobe") {
        return;
    }
    let r = Rig::new("transcode", make_all, true).await;
    let (pm, pr, tm, tr, method) = play(&r, "cccccccccccccccccccccccc", "hevc.mkv").await;
    eprintln!("COLD hevc transcode: probe {pm} ms ({pr} requests), first segment at {tm} ms ({tr} requests)");
    assert_eq!(method, Method::Transcode);
    assert!(
        tr <= 2,
        "cold transcode start took {tr} requests: {:?}",
        r.mock.log.lock().unwrap()
    );
    assert!(tm < budget(2) + 2000, "took {tm} ms");
    std::fs::remove_dir_all(&r.root).ok();
}

/// A player's pattern: the start, the end (the index), back to the start, then the middle.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn direct_play_reads_start_tail_then_middle() {
    if !have("ffmpeg") {
        return;
    }
    let r = Rig::new("direct", make_all, true).await;
    let size = std::fs::metadata(r.root.join("media/movie.mkv"))
        .unwrap()
        .len();
    let client = reqwest::Client::new();
    let url = format!("{}/stream/slow/movie.mkv", r.base);
    let get = |range: String| {
        let (client, url) = (client.clone(), url.clone());
        async move {
            let res = client.get(url).header("range", range).send().await.unwrap();
            assert_eq!(res.status(), 206);
            res.bytes().await.unwrap()
        }
    };
    let t0 = Instant::now();
    let head = get("bytes=0-1048575".into()).await;
    assert_eq!(&head[..4], &[0x1A, 0x45, 0xDF, 0xA3]);
    let after_head = (t0.elapsed().as_millis(), r.upstream());
    let tail = get(format!("bytes={}-", size - 1_000_000)).await;
    assert_eq!(tail.len(), 1_000_000);
    let after_tail = (t0.elapsed().as_millis(), r.upstream());
    let _ = get("bytes=0-65535".into()).await;
    let back_to_start = (t0.elapsed().as_millis(), r.upstream());
    let mid = get(format!("bytes={}-{}", size / 2, size / 2 + 1_000_000)).await;
    assert_eq!(mid.len(), 1_000_001);
    let after_mid = (t0.elapsed().as_millis(), r.upstream());
    eprintln!("DIRECT: head {after_head:?}, tail {after_tail:?}, back to start {back_to_start:?}, middle {after_mid:?}");
    // head and tail together; the tail and the return to the start cost nothing more
    assert_eq!(after_head.1, 2, "head + tail in parallel");
    assert_eq!(after_tail.1, 2, "the tail was already here");
    assert_eq!(
        back_to_start.1, 2,
        "going back to the start restarts nothing"
    );
    assert!(back_to_start.0 < budget(1), "took {} ms", back_to_start.0);
    // only a read somewhere new asks again, and the background index build adds none
    assert!(
        after_mid.1 <= 3,
        "the middle took {} requests in all",
        after_mid.1
    );
    std::fs::remove_dir_all(&r.root).ok();
}

/// A real-structure mkv (chapters, a font attachment, tags, cues at the end), big enough that
/// the head, the tail and the media are far apart, with the production settings (8 MB segments,
/// no start chunk) and its open index already built, as on the real server.
fn make_real(d: &Path) {
    std::fs::write(d.join("ch.txt"), ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=30000\ntitle=One\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=30000\nEND=60000\ntitle=Two\n").unwrap();
    let font: Vec<u8> = (0..600_000u32)
        .map(|i| (i.wrapping_mul(2654435761) >> 24) as u8)
        .collect();
    std::fs::write(d.join("f.ttf"), font).unwrap();
    let o = Command::new("ffmpeg")
        .current_dir(d)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:size=320x240:rate=24:duration=60,geq=random(1)*255:128:128",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=60",
            "-i",
            "ch.txt",
        ])
        .args([
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map_metadata",
            "2",
            "-map_chapters",
            "2",
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "14",
            "-g",
            "48",
            "-c:a",
            "aac",
            "-attach",
            "f.ttf",
            "-metadata:s:t",
            "mimetype=font/ttf",
            "-metadata",
            "title=real",
            "-f",
            "matroska",
            "real.mkv",
        ])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn probe_of_an_indexed_real_mkv_needs_at_most_two_requests() {
    if !have("ffmpeg") || !have("ffprobe") {
        return;
    }
    let r = Rig::with("real", make_real, true, 8, 0).await;
    // the index was built a moment ago (the indexer, or the play before)
    r.app.build_index("slow", "real.mkv", None).await.unwrap();
    let built = r.mock.log.lock().unwrap().len();
    eprintln!(
        "REAL index build: {built} requests {:?}",
        r.mock.log.lock().unwrap()
    );
    let (t0, q0) = (Instant::now(), r.upstream());
    let p = r.svc.probe("slow", "real.mkv").await.expect("probe");
    let log: Vec<String> = r.mock.log.lock().unwrap()[built..].to_vec();
    eprintln!(
        "REAL probe after index: {} ms, {} requests {:?}",
        t0.elapsed().as_millis(),
        r.upstream() - q0,
        log
    );
    assert_eq!(p.chapters.len(), 2);
    assert!(log.len() <= 2, "probe took {} requests: {log:?}", log.len());
    std::fs::remove_dir_all(&r.root).ok();
}

/// The indexer (or a title page warming the file) is building the index while the play probes
/// the same file: one set of requests, not two.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_probe_during_an_index_build_shares_its_requests() {
    if !have("ffmpeg") || !have("ffprobe") {
        return;
    }
    let r = Rig::with("shared", make_real, true, 8, 0).await;
    let chunk = r.app.warm_chunk("slow");
    let app = r.app.clone();
    let build = tokio::spawn(async move { app.build_index("slow", "real.mkv", Some(chunk)).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    let t0 = Instant::now();
    let p = r.svc.probe("slow", "real.mkv").await.expect("probe");
    build.await.unwrap().unwrap();
    let log = r.mock.log.lock().unwrap().clone();
    eprintln!(
        "REAL build + probe at once: {} ms, {} requests {:?}",
        t0.elapsed().as_millis(),
        log.len(),
        log
    );
    assert_eq!(p.chapters.len(), 2);
    // the build's pair, plus the run that carries on past the start chunk for the first segments
    assert!(
        log.len() <= 3 && log[..2].iter().any(|l| l.starts_with("bytes=0-")),
        "{} requests: {log:?}",
        log.len()
    );
    assert!(
        t0.elapsed() < Duration::from_millis(2 * DELAY_MS + 1500),
        "took {:?}",
        t0.elapsed()
    );
}

/// A title page warmed the file (header, a few MB of media, and the tail in one request pair):
/// pressing Play probes and starts with nothing more asked of the source.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_warmed_title_probes_without_new_requests() {
    if !have("ffmpeg") || !have("ffprobe") {
        return;
    }
    let r = Rig::with("warmed", make_real, true, 8, 0).await;
    let chunk = r.app.warm_chunk("slow");
    r.app
        .build_index("slow", "real.mkv", Some(chunk))
        .await
        .unwrap();
    let built = r.mock.log.lock().unwrap().len();
    let t0 = Instant::now();
    r.svc.probe("slow", "real.mkv").await.expect("probe");
    let log: Vec<String> = r.mock.log.lock().unwrap()[built..].to_vec();
    eprintln!(
        "REAL warmed probe: build {built} requests, probe {} ms, {} more requests {log:?}",
        t0.elapsed().as_millis(),
        log.len()
    );
    assert_eq!(built, 2);
    // nothing the probe waits for: only the run past the start chunk, started in the background
    assert!(
        log.len() <= 1 && log.iter().all(|l| l.starts_with("bytes=8388608-")),
        "{log:?}"
    );
    assert!(
        t0.elapsed() < Duration::from_millis(DELAY_MS),
        "probe waited {:?}",
        t0.elapsed()
    );
}
