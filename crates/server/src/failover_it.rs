//! End-to-end failover test: three copies of one film made with ffmpeg at test time. Sources
//! `a` and `b` are HTTP sources served by a small throttled test server that can be "killed"
//! (the file disappears and open reads are cut), `c` is a local folder with a different encode
//! (another size, same edition, same duration). An HLS session on `a` is killed mid-way and
//! must keep producing segments from `b` (identical copy) or `c` (re-encoded), and record the
//! switch. Skipped when ffmpeg or ffprobe is missing.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use axum::{
    body::Body,
    extract::{Path as AxPath, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use bytes::Bytes;
use tachyon_playback::ffmpeg::FfmpegConfig;
use tachyon_playback::media::{AudioStream, MediaInfo, VideoStream};
use tachyon_playback::probe::ProbeResult;
use tachyon_playback::{
    AltKind, Backend, ClientProfile, FileFacts, Method, PlayRequest, PlaybackConfig,
    PlaybackService, Siblings, StartRequest,
};

fn bin(name: &str) -> Option<String> {
    let local = format!("/usr/local/bin/{name}");
    [local.as_str(), name]
        .iter()
        .find(|b| {
            Command::new(b)
                .arg("-version")
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        })
        .map(|b| b.to_string())
}

fn ffmpeg(dir: &Path, ffmpeg: &str, name: &str, args: &[&str]) -> PathBuf {
    let out = dir.join(name);
    let o = Command::new(ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .arg(&out)
        .output()
        .expect("ffmpeg runs");
    assert!(
        o.status.success(),
        "ffmpeg {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    out
}

// ---- the test provider: files per source name, throttled, killable ----

struct Provider {
    root: PathBuf,
    dead: HashMap<String, AtomicBool>,
    /// Answers 500 to everything (a failing provider, as opposed to a deleted file).
    broken: HashMap<String, AtomicBool>,
    /// Delay per 16 KiB chunk (ms), per source; `a` is made slow once the session starts, so it is still pulling when `a` dies.
    pace_ms: HashMap<String, AtomicU64>,
}

async fn serve(
    State(p): State<Arc<Provider>>,
    AxPath((src, path)): AxPath<(String, String)>,
    headers: HeaderMap,
) -> Response {
    if p.broken.get(&src).is_some_and(|d| d.load(Ordering::SeqCst)) {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    if p.dead.get(&src).is_none_or(|d| d.load(Ordering::SeqCst)) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(data) = std::fs::read(p.root.join(&src).join(&path)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let total = data.len() as u64;
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("bytes="))
        .and_then(|r| {
            let (a, b) = r.split_once('-')?;
            let start: u64 = a.parse().ok()?;
            let end = if b.is_empty() {
                total - 1
            } else {
                b.parse::<u64>().ok()?.min(total - 1)
            };
            Some((start, end))
        });
    let (status, start, end) = match range {
        Some((s, e)) if s <= e && s < total => (StatusCode::PARTIAL_CONTENT, s, e),
        Some(_) => {
            return (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{total}"))],
            )
                .into_response()
        }
        None => (StatusCode::OK, 0, total - 1),
    };
    let pace = Duration::from_millis(p.pace_ms.get(&src).map_or(0, |v| v.load(Ordering::SeqCst)));
    let body = Bytes::from(data).slice(start as usize..=end as usize);
    let p2 = p.clone();
    let stream = async_stream::stream! {
        let mut off = 0;
        while off < body.len() {
            if p2.dead.get(&src).is_none_or(|d| d.load(Ordering::SeqCst)) {
                yield Err(std::io::Error::other("source died"));
                return;
            }
            let n = (body.len() - off).min(16 * 1024);
            yield Ok::<Bytes, std::io::Error>(body.slice(off..off + n));
            off += n;
            if !pace.is_zero() {
                tokio::time::sleep(pace).await;
            }
        }
    };
    let mut res = Response::builder()
        .status(status)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, end - start + 1);
    if status == StatusCode::PARTIAL_CONTENT {
        res = res.header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{end}/{total}"),
        );
    }
    res.body(Body::from_stream(stream)).unwrap()
}

// ---- the backend: the real loopback one, with the title's versions given ----

struct TestBackend {
    inner: crate::playback::LoopbackBackend,
    siblings: Siblings,
}

#[async_trait]
impl Backend for TestBackend {
    fn loopback_url(&self, source: &str, path: &str) -> String {
        self.inner.loopback_url(source, path)
    }
    async fn keyframes(&self, source: &str, path: &str) -> Option<Vec<f64>> {
        self.inner.keyframes(source, path).await
    }
    async fn list_dir(&self, _source: &str, _dir: &str) -> Option<Vec<String>> {
        None
    }
    async fn fetch(&self, source: &str, path: &str, max_bytes: usize) -> anyhow::Result<Bytes> {
        self.inner.fetch(source, path, max_bytes).await
    }
    async fn prepare(&self, source: &str, path: &str) -> Option<u64> {
        self.inner.prepare(source, path).await
    }
    async fn siblings(&self, _source: &str, _path: &str) -> Option<Siblings> {
        Some(self.siblings.clone())
    }
    async fn input_trouble(&self, source: &str, path: &str) -> Option<String> {
        self.inner.input_trouble(source, path).await
    }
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
            _ => {}
        }
    }
    m
}

fn browser() -> ClientProfile {
    ClientProfile {
        containers: vec!["mp4".into(), "webm".into()],
        video_codecs: vec!["h264".into()],
        audio_codecs: vec!["aac".into()],
        max_height: Some(1080),
        subtitles: vec!["vtt".into()],
        hls: true,
        ..Default::default()
    }
}

fn facts(source: &str, size: u64, edition: Option<&str>) -> FileFacts {
    FileFacts {
        source: source.into(),
        path: "film.mkv".into(),
        size: size as i64,
        duration_ms: Some(120_000),
        edition: edition.map(Into::into),
        down: false,
    }
}

struct Rig {
    root: PathBuf,
    svc: Arc<PlaybackService>,
    provider: Arc<Provider>,
    app: Arc<crate::App>,
    port: u16,
    sizes: (u64, u64),
}

impl Rig {
    fn kill(&self, source: &str) {
        self.provider.dead[source].store(true, Ordering::SeqCst);
    }

    async fn start(&self, id: &str) -> tachyon_playback::Started {
        let probe = self.svc.probe("a", "film.mkv").await.expect("probe");
        // forget what probing read ahead, then slow `a` down
        self.app.open.lock().unwrap().clear();
        self.provider.pace_ms["a"].store(40, Ordering::SeqCst);
        self.svc
            .start(StartRequest {
                id: id.into(),
                source: "a".into(),
                path: "film.mkv".into(),
                media: media_info(&probe),
                request: PlayRequest {
                    profile: Some(browser()),
                    ..Default::default()
                },
                start_ms: 0,
                loudness_lufs: None,
            })
            .await
            .expect("start")
    }

    /// Init segment plus one media segment, decodable on its own.
    fn check_segment(&self, name: &str, init: &[u8], seg: &[u8], ffmpeg: &str) {
        let f = self.root.join(format!("{name}.mp4"));
        std::fs::write(&f, [init, seg].concat()).unwrap();
        let o = Command::new(ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&f)
            .args(["-f", "null", "-"])
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "{name}: decode failed: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        // frames came out
        let o = Command::new(ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&f)
            .args(["-map", "0:v:0", "-f", "framecrc", "-"])
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .filter(|l| !l.starts_with('#'))
                .count()
                >= 24,
            "{name}: too few frames"
        );
    }
}

/// `a`'s file is 120 s of testsrc; `b` is an identical copy; `c` another encode of the same
/// film. `a` is read slowly so a session is still pulling when it is killed.
async fn rig(tag: &str, ffmpeg_bin: &str, with: &[&str]) -> Rig {
    let root =
        std::env::temp_dir().join(format!("tachyon-failover-it-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let served = root.join("served");
    for d in ["a", "b", "c"] {
        std::fs::create_dir_all(served.join(d)).unwrap();
    }
    let input = [
        "-f",
        "lavfi",
        "-i",
        "testsrc=size=320x180:rate=24:duration=120",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=120",
    ];
    let a = ffmpeg(
        &served.join("a"),
        ffmpeg_bin,
        "film.mkv",
        &[
            &input[..],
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
    std::fs::copy(&a, served.join("b/film.mkv")).unwrap();
    ffmpeg(
        &served.join("c"),
        ffmpeg_bin,
        "film.mkv",
        &[
            &input[..],
            &[
                "-c:v", "libx264", "-preset", "veryfast", "-crf", "32", "-g", "60", "-c:a", "aac",
                "-b:a", "64k", "-f", "matroska",
            ],
        ]
        .concat(),
    );
    let size = |d: &str| {
        std::fs::metadata(served.join(d).join("film.mkv"))
            .unwrap()
            .len()
    };
    assert_ne!(size("a"), size("c"));
    let sizes = (size("a"), size("c"));

    let provider = Arc::new(Provider {
        root: served.clone(),
        dead: ["a", "b"]
            .iter()
            .map(|s| (s.to_string(), AtomicBool::new(false)))
            .collect(),
        broken: ["a", "b"]
            .iter()
            .map(|s| (s.to_string(), AtomicBool::new(false)))
            .collect(),
        pace_ms: [("a".to_string(), AtomicU64::new(0))].into(),
    });
    let tp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tport = tp.local_addr().unwrap().port();
    let router = Router::new()
        .route("/:src/*path", get(serve))
        .with_state(provider.clone());
    tokio::spawn(async move { axum::serve(tp, router).await.unwrap() });

    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let cache = root.join("cache");
    let cfg = root.join("tachyon.toml");
    std::fs::write(
        &cfg,
        format!(
            "listen = \"127.0.0.1:{port}\"\ncache_dir = {:?}\nauto_index = false\n\n\
             [[sources]]\nname = \"a\"\nkind = \"http\"\nbase_url = \"http://127.0.0.1:{tport}/a\"\n\n\
             [[sources]]\nname = \"b\"\nkind = \"http\"\nbase_url = \"http://127.0.0.1:{tport}/b\"\n\n\
             [[sources]]\nname = \"c\"\nkind = \"local\"\nroot = {:?}\n",
            cache.to_str().unwrap(),
            served.join("c").to_str().unwrap()
        ),
    )
    .unwrap();
    let app = crate::load(&cfg).unwrap();
    let router = crate::stream_router(app.clone());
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

    let mut others = vec![];
    for w in with {
        others.push(match *w {
            "b" => facts("b", sizes.0, None),
            "c" => facts("c", sizes.1, None),
            o => panic!("{o}"),
        });
    }
    let backend = TestBackend {
        inner: crate::playback::LoopbackBackend {
            app: app.clone(),
            port,
            tokens: None,
        },
        siblings: Siblings {
            current: facts("a", sizes.0, None),
            others,
        },
    };
    let ffprobe = bin("ffprobe").unwrap();
    let mut pc = PlaybackConfig::new(
        FfmpegConfig::software(ffmpeg_bin),
        ffprobe,
        cache.join("transcode"),
    );
    pc.wait_secs = 40;
    pc.stall_secs = 4;
    let svc = PlaybackService::new(pc, Arc::new(backend));
    Rig {
        root,
        svc,
        provider,
        app,
        port,
        sizes,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_hls_session_survives_its_source_dying() {
    let (Some(ff), Some(_)) = (bin("ffmpeg"), bin("ffprobe")) else {
        eprintln!("SKIP: ffmpeg/ffprobe not installed");
        return;
    };
    // three independent rigs, run side by side
    tokio::join!(
        identical_copy_takes_over(&ff),
        another_version_takes_over(&ff),
        gives_up_when_nothing_is_left(&ff),
        a_seek_does_not_start_a_restart_war(&ff),
        a_resume_and_the_init_do_not_fight(&ff),
        a_finished_run_is_not_restarted(&ff)
    );
}

/// A request still waiting for the segment before a seek must not restart ffmpeg back at its
/// own segment while the request after the seek restarts it forward: that took turns every
/// 300 ms on a real server (400 ffmpeg starts in a few minutes, nothing ever served).
async fn a_seek_does_not_start_a_restart_war(ff: &str) {
    let r = rig("seekwar", ff, &[]).await;
    let id = "id444444444444444444444";
    r.start(id).await;
    r.svc.init_segment(id).await.expect("init");
    let total = r.svc.media_playlist(id).unwrap().matches("#EXTINF").count();
    // a request for a segment far ahead that ffmpeg will take a while to reach, then a seek
    let svc = r.svc.clone();
    let behind = tokio::spawn(async move { svc.media_segment(id, 12).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let far = total - 2;
    r.svc
        .media_segment(id, far)
        .await
        .unwrap_or_else(|e| panic!("segment {far} after the seek: {e}"));
    let _ = behind.await;
    let starts = r.svc.ffmpeg_starts(id).unwrap();
    assert!(starts <= 3, "ffmpeg was started {starts} times");
    r.svc.stop(id).await;
    let _ = std::fs::remove_dir_all(&r.root);
}

/// A player resuming far in asks for the init and a late segment at once. The init used to
/// force a run from the start segment, the segment request forced one from its own place, and
/// the two took turns restarting ffmpeg twice a second until the player failed (a real server:
/// segment 0 and segment 275, 50 restarts in 20 s).
async fn a_resume_and_the_init_do_not_fight(ff: &str) {
    let r = rig("resume", ff, &[]).await;
    let id = "id555555555555555555555";
    r.start(id).await;
    let total = r.svc.media_playlist(id).unwrap().matches("#EXTINF").count();
    let far = total - 3;
    let svc = r.svc.clone();
    let seg = tokio::spawn(async move { svc.media_segment(id, far).await });
    let init = r.svc.init_segment(id).await.expect("init");
    let media = seg
        .await
        .unwrap()
        .unwrap_or_else(|e| panic!("segment {far}: {e}"));
    r.check_segment("resumed", &init, &media, ff);
    let starts = r.svc.ffmpeg_starts(id).unwrap();
    assert!(starts <= 2, "ffmpeg was started {starts} times");
    r.svc.stop(id).await;
    let _ = std::fs::remove_dir_all(&r.root);
}

/// A remux writes the rest of a file in seconds and exits. Every request after the first one
/// that saw it exit used to start ffmpeg again, from that segment, deleting what was written:
/// a real server restarted 4 s into playback, and the restarts landed on keyframes whose
/// leading frames came out broken (the picture repeated and froze).
async fn a_finished_run_is_not_restarted(ff: &str) {
    let r = rig("finished", ff, &[]).await;
    let id = "id666666666666666666666";
    let s = r.start(id).await;
    assert_eq!(s.decision.method, Method::Remux, "{:?}", s.decision.reasons);
    r.provider.pace_ms["a"].store(0, Ordering::SeqCst);
    let init = r.svc.init_segment(id).await.expect("init");
    let total = r.svc.media_playlist(id).unwrap().matches("#EXTINF").count();
    r.svc.media_segment(id, 0).await.expect("segment 0");
    // let it write everything and exit
    for _ in 0..200 {
        if r.root
            .join("cache/transcode/sessions")
            .join(id)
            .join(format!("raw_{:05}.mp4", total - 1))
            .exists()
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    for n in 1..total {
        let seg = r
            .svc
            .media_segment(id, n)
            .await
            .unwrap_or_else(|e| panic!("segment {n}: {e}"));
        if n == total / 2 {
            r.check_segment("after the run ended", &init, &seg, ff);
        }
    }
    assert_eq!(
        r.svc.ffmpeg_starts(id).unwrap(),
        1,
        "ffmpeg was started again after it finished"
    );
    r.svc.stop(id).await;
    let _ = std::fs::remove_dir_all(&r.root);
}

/// An identical copy on `b` takes over.
async fn identical_copy_takes_over(ff: &str) {
    let r = rig("identical", ff, &["b", "c"]).await;
    let id = "id111111111111111111111";
    let s = r.start(id).await;
    assert_eq!(s.decision.method, Method::Remux, "{:?}", s.decision.reasons);
    let init = r.svc.init_segment(id).await.expect("init");
    for n in 0..3 {
        r.svc
            .media_segment(id, n)
            .await
            .unwrap_or_else(|e| panic!("segment {n}: {e}"));
    }
    assert!(
        r.svc.failover_report(id).unwrap().switches.is_empty(),
        "nothing failed yet"
    );
    r.kill("a");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let total = r.svc.media_playlist(id).unwrap().matches("#EXTINF").count();
    assert!(total >= 25, "{total} segments");
    let mut served = vec![];
    // the next few segments, then the last one (a seek to the end)
    for n in (3..9).chain([total - 1]) {
        served.push(
            r.svc
                .media_segment(id, n)
                .await
                .unwrap_or_else(|e| panic!("segment {n} after the source died: {e}")),
        );
    }
    let report = r.svc.failover_report(id).unwrap();
    assert_eq!(report.switches.len(), 1, "{report:?}");
    let sw = &report.switches[0];
    assert_eq!(
        (sw.kind, sw.to_source.as_str(), sw.to_path.as_str()),
        (AltKind::Identical, "b", "film.mkv")
    );
    assert_eq!(sw.from_source, "a");
    assert!(
        sw.summary()
            .starts_with("switched from a:film.mkv to b:film.mkv because "),
        "{}",
        sw.summary()
    );
    assert!(!report.exhausted);
    assert_eq!(report.current.0, "b");
    // the segments before the switch and after it decode and sit on the same timeline
    r.check_segment(
        "early",
        &init,
        &r.svc.media_segment(id, 1).await.unwrap(),
        ff,
    );
    r.check_segment("late", &init, served.last().unwrap(), ff);
    r.svc.stop(id).await;
    let _ = std::fs::remove_dir_all(&r.root);
}

/// No identical copy: another version of the same edition, re-encoded from the current segment.
async fn another_version_takes_over(ff: &str) {
    let r = rig("version", ff, &["c"]).await;
    let id = "ve111111111111111111111";
    let s = r.start(id).await;
    assert_eq!(s.decision.method, Method::Remux);
    let init = r.svc.init_segment(id).await.expect("init");
    let seg0 = r.svc.media_segment(id, 0).await.unwrap();
    r.svc.media_segment(id, 1).await.unwrap();
    r.kill("a");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let total = r.svc.media_playlist(id).unwrap().matches("#EXTINF").count();
    let mut after = vec![];
    for n in (2..8).chain([total - 1]) {
        after.push(
            r.svc
                .media_segment(id, n)
                .await
                .unwrap_or_else(|e| panic!("segment {n} after the source died: {e}")),
        );
    }
    let report = r.svc.failover_report(id).unwrap();
    assert_eq!(report.switches.len(), 1, "{report:?}");
    assert_eq!(
        (
            report.switches[0].kind,
            report.switches[0].to_source.as_str()
        ),
        (AltKind::Version, "c"),
        "{report:?}"
    );
    assert_eq!(report.current.0, "c");
    // what was served before the switch is untouched; the new segments decode with the same init
    r.check_segment("v-early", &init, &seg0, ff);
    r.check_segment("v-late", &init, after.last().unwrap(), ff);
    r.svc.stop(id).await;
    let _ = std::fs::remove_dir_all(&r.root);
}

/// Everything dies: each input is tried once, then the session gives up.
async fn gives_up_when_nothing_is_left(ff: &str) {
    let r = rig("giveup", ff, &["b"]).await;
    let id = "gu111111111111111111111";
    r.start(id).await;
    r.svc.init_segment(id).await.expect("init");
    r.svc.media_segment(id, 0).await.unwrap();
    r.kill("a");
    r.kill("b");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let t = std::time::Instant::now();
    let mut failed = None;
    for n in 1..30 {
        if let Err(e) = r.svc.media_segment(id, n).await {
            failed = Some((n, e));
            break;
        }
    }
    let (_, err) = failed.expect("the session gives up");
    assert!(
        t.elapsed() < Duration::from_secs(30),
        "gave up in {:?}",
        t.elapsed()
    );
    let report = r.svc.failover_report(id).unwrap();
    assert!(report.exhausted, "{report:?}");
    assert!(
        report.switches.len() <= 1,
        "each input is tried once: {report:?}"
    );
    assert!(
        err.to_string().contains("no other copy or version"),
        "{err}"
    );
    // and it stays given up (no new ffmpeg restarts loop)
    assert!(r.svc.media_segment(id, 20).await.is_err());
    r.svc.stop(id).await;
    let _ = std::fs::remove_dir_all(&r.root);
}

// ---- direct play: /stream continues from an identical copy, or says 503 ----

struct TestDb {
    cat: tachyon_catalog::Catalog,
    admin: sqlx::PgPool,
    name: String,
}

impl TestDb {
    async fn new() -> Option<Self> {
        use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
        use std::str::FromStr;
        let url = std::env::var("TACHYON_TEST_DATABASE_URL")
            .ok()
            .filter(|u| !u.is_empty())?;
        let opts = PgConnectOptions::from_str(&url).ok()?;
        let admin = PgPoolOptions::new()
            .max_connections(2)
            .acquire_timeout(Duration::from_secs(5))
            .connect_with(opts.clone())
            .await
            .ok()?;
        let name = format!("tachyon_failover_{}", std::process::id());
        sqlx::query(&format!("CREATE DATABASE {name}"))
            .execute(&admin)
            .await
            .ok()?;
        let pool = PgPoolOptions::new()
            .max_connections(8)
            .connect_with(opts.database(&name))
            .await
            .ok()?;
        let cat = tachyon_catalog::Catalog::from_pool(pool);
        cat.migrate().await.ok()?;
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn direct_streams_continue_from_an_identical_copy_or_answer_503() {
    use tachyon_catalog::{NewTitle, SourceKind};
    let Some(ff) = bin("ffmpeg") else {
        eprintln!("SKIP: ffmpeg not installed");
        return;
    };
    let Some(db) = TestDb::new().await else {
        eprintln!("SKIP: no test database");
        return;
    };
    let r = rig("direct", &ff, &[]).await;
    // the catalog: one film with a copy on each source (a and b identical, c another encode)
    let c = db.cat.clone();
    let title = c
        .upsert_movie(&NewTitle::new("Failover Film"))
        .await
        .unwrap();
    for (name, kind, size) in [
        ("a", SourceKind::Http, r.sizes.0),
        ("b", SourceKind::Http, r.sizes.0),
        ("c", SourceKind::Local, r.sizes.1),
    ] {
        let src = c
            .upsert_source(name, kind, &serde_json::json!({}))
            .await
            .unwrap();
        let f = c
            .upsert_file(
                src,
                "film.mkv",
                size as i64,
                None,
                None,
                &serde_json::json!({}),
            )
            .await
            .unwrap();
        c.attach_file_to_title(f, title).await.unwrap();
    }
    let _ = r.app.catalog.set(c.clone());

    // the siblings the HLS sessions get: the same title's other files, with live health
    let backend = crate::playback::LoopbackBackend {
        app: r.app.clone(),
        port: r.port,
        tokens: None,
    };
    let sib = backend.siblings("a", "film.mkv").await.expect("siblings");
    assert_eq!(
        (
            sib.current.source.as_str(),
            sib.current.size as u64,
            sib.current.down
        ),
        ("a", r.sizes.0, false)
    );
    let mut others: Vec<(String, i64)> = sib
        .others
        .iter()
        .map(|o| (o.source.clone(), o.size))
        .collect();
    others.sort();
    assert_eq!(
        others,
        vec![
            ("b".to_string(), r.sizes.0 as i64),
            ("c".to_string(), r.sizes.1 as i64)
        ]
    );
    assert!(backend.siblings("a", "nothing.mkv").await.is_none());

    let original = std::fs::read(r.root.join("served/a/film.mkv")).unwrap();
    let url = format!("http://127.0.0.1:{}/stream/a/film.mkv", r.port);
    let client = reqwest::Client::new();

    // alive: the file itself
    let res = client
        .get(&url)
        .header("range", "bytes=100-199")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 206);
    assert_eq!(&res.bytes().await.unwrap()[..], &original[100..200]);

    // killed in the middle of a whole-file read: the rest comes from `b`, byte for byte
    let mut res = client.get(&url).send().await.unwrap();
    assert_eq!(res.status(), 200);
    let mut got: Vec<u8> = vec![];
    while got.len() < 600_000 {
        got.extend_from_slice(&res.chunk().await.unwrap().expect("body"));
    }
    r.kill("a");
    while let Some(chunk) = res
        .chunk()
        .await
        .expect("the body continues from another copy")
    {
        got.extend_from_slice(&chunk);
    }
    assert_eq!(got.len(), original.len());
    assert!(got == original, "bytes differ after the switch");

    // a fresh request for the dead file is served from the copy too
    let res = client
        .get(&url)
        .header("range", "bytes=-1000")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 206);
    assert_eq!(
        &res.bytes().await.unwrap()[..],
        &original[original.len() - 1000..]
    );
    let res = client
        .get(&url)
        .header("range", "bytes=2000000-2000999")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 206, "a range nobody has read yet");
    assert_eq!(
        &res.bytes().await.unwrap()[..],
        &original[2_000_000..2_001_000]
    );

    // every identical copy failing (and nothing cached): a clear 503 with Retry-After, not a hang
    r.provider.broken["b"].store(true, Ordering::SeqCst);
    r.app.open.lock().unwrap().clear();
    let t = std::time::Instant::now();
    let res = client
        .get(&url)
        .header("range", "bytes=3000000-3000999")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 503);
    let wait: u64 = res
        .headers()
        .get("retry-after")
        .expect("Retry-After")
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(wait, 30, "the circuit of the failing source is open");
    assert!(res.text().await.unwrap().contains("no other copy"));
    assert!(
        t.elapsed() < Duration::from_secs(25),
        "answered in {:?}",
        t.elapsed()
    );
    // with the circuit open the next ask answers at once
    let t = std::time::Instant::now();
    let res = client
        .get(&url)
        .header("range", "bytes=3000000-3000999")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 503);
    assert!(
        t.elapsed() < Duration::from_secs(2),
        "answered in {:?}",
        t.elapsed()
    );
    // a file that is gone everywhere is a plain 404
    let res = client
        .get(format!("http://127.0.0.1:{}/stream/a/missing.mkv", r.port))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 404);

    let _ = std::fs::remove_dir_all(&r.root);
    db.finish().await;
}
