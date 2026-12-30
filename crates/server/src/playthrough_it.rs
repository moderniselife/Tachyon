//! Plays a real file through the HLS pipeline the way a player does, and checks what comes out.
//! Ignored by default: it needs a real file. Run on the server, inside the container (its ffmpeg):
//!
//! ```text
//! TACHYON_PLAY_ROOT=/home/joseph/schrodrive \
//! TACHYON_PLAY_PATH="organized/TV/South Park (1997)/Season 28/South Park S28E02.mkv" \
//! TACHYON_PLAY_START=1119 ./tachyon-tests --ignored --nocapture plays_a_real_file
//! ```
//!
//! For each way the Apple apps play it (the picture copied, and re-encoded), it starts at
//! `TACHYON_PLAY_START` like a resume, fetches segments in order, skips ahead like a scrub and
//! keeps going, then checks that every segment starts where the one before it ended (an overlap
//! is the picture repeating, a hole is it freezing under the sound), that audio and video start
//! together, that each lasts what the playlist says, and that the whole run decodes cleanly.

use std::process::Command;
use std::sync::Arc;

use tachyon_playback::ffmpeg::FfmpegConfig;
use tachyon_playback::media::{AudioStream, MediaInfo, VideoStream};
use tachyon_playback::probe::ProbeResult;
use tachyon_playback::{ClientProfile, PlayRequest, PlaybackConfig, PlaybackService, StartRequest};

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

/// What the iPhone app sends (TachyonKit `ClientProfile` defaults).
fn apple(video: &[&str], max_height: Option<i32>) -> ClientProfile {
    ClientProfile {
        containers: vec!["mp4".into(), "mov".into()],
        video_codecs: video.iter().map(|s| s.to_string()).collect(),
        audio_codecs: vec!["aac".into(), "ac3".into(), "eac3".into()],
        max_height,
        hdr: true,
        subtitles: vec!["vtt".into(), "webvtt".into()],
        hls: true,
        ..Default::default()
    }
}

// ---- a small fMP4 reader: per track, where a segment starts and ends ----

fn be32(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap())
}

fn boxes(b: &[u8], mut s: usize, e: usize) -> Vec<([u8; 4], usize, usize)> {
    let mut out = vec![];
    while s + 8 <= e {
        let mut size = be32(b, s) as usize;
        let mut head = 8;
        if size == 1 {
            size = u64::from_be_bytes(b[s + 8..s + 16].try_into().unwrap()) as usize;
            head = 16;
        }
        if size == 0 {
            size = e - s;
        }
        if size < head || s + size > e {
            break;
        }
        out.push((b[s + 4..s + 8].try_into().unwrap(), s + head, s + size));
        s += size;
    }
    out
}

/// track id → (timescale, is video)
fn tracks(init: &[u8]) -> Vec<(u32, u32, bool)> {
    let mut out = vec![];
    for (k, s, e) in boxes(init, 0, init.len()) {
        if &k != b"moov" {
            continue;
        }
        for (k, s, e) in boxes(init, s, e) {
            if &k != b"trak" {
                continue;
            }
            let (mut id, mut ts, mut video) = (0, 0, false);
            for (k, s, e) in boxes(init, s, e) {
                if &k == b"tkhd" {
                    id = be32(init, s + if init[s] == 1 { 20 } else { 12 });
                }
                if &k == b"mdia" {
                    for (k, s, _) in boxes(init, s, e) {
                        if &k == b"mdhd" {
                            ts = be32(init, s + if init[s] == 1 { 20 } else { 12 });
                        }
                        if &k == b"hdlr" {
                            video = &init[s + 8..s + 12] == b"vide";
                        }
                    }
                }
            }
            out.push((id, ts, video));
        }
    }
    out
}

/// Per track: (earliest presentation time of any sample, latest presentation end), in the track's units.
/// And every sample's (decode time, presentation time, duration) per track.
#[allow(clippy::type_complexity)]
fn span_and_times(
    seg: &[u8],
) -> (
    std::collections::HashMap<u32, (i64, i64)>,
    std::collections::HashMap<u32, Vec<(i64, i64, i64)>>,
) {
    let mut out = std::collections::HashMap::new();
    let mut times: std::collections::HashMap<u32, Vec<(i64, i64, i64)>> =
        std::collections::HashMap::new();
    for (k, s, e) in boxes(seg, 0, seg.len()) {
        if &k != b"moof" {
            continue;
        }
        for (k, s, e) in boxes(seg, s, e) {
            if &k != b"traf" {
                continue;
            }
            let (mut id, mut tfdt, mut dur, mut default_dur) = (0u32, 0i64, 0i64, 0i64);
            let (mut lo, mut hi) = (i64::MAX, i64::MIN);
            for (k, s, _) in boxes(seg, s, e) {
                match &k {
                    b"tfhd" => {
                        id = be32(seg, s + 4);
                        let flags = u32::from_be_bytes([0, seg[s + 1], seg[s + 2], seg[s + 3]]);
                        let mut p = s + 8;
                        if flags & 1 != 0 {
                            p += 8;
                        }
                        if flags & 2 != 0 {
                            p += 4;
                        }
                        if flags & 8 != 0 {
                            default_dur = be32(seg, p) as i64;
                        }
                    }
                    b"tfdt" => {
                        tfdt = if seg[s] == 1 {
                            u64::from_be_bytes(seg[s + 4..s + 12].try_into().unwrap()) as i64
                        } else {
                            be32(seg, s + 4) as i64
                        }
                    }
                    b"trun" => {
                        let v = seg[s];
                        let flags = u32::from_be_bytes([0, seg[s + 1], seg[s + 2], seg[s + 3]]);
                        let n = be32(seg, s + 4);
                        let mut p = s + 8;
                        if flags & 1 != 0 {
                            p += 4;
                        }
                        if flags & 4 != 0 {
                            p += 4;
                        }
                        for _ in 0..n {
                            let mut d = default_dur;
                            if flags & 0x100 != 0 {
                                d = be32(seg, p) as i64;
                                p += 4;
                            }
                            if flags & 0x200 != 0 {
                                p += 4;
                            }
                            if flags & 0x400 != 0 {
                                p += 4;
                            }
                            let mut c = 0;
                            if flags & 0x800 != 0 {
                                let raw = be32(seg, p);
                                c = if v >= 1 {
                                    raw as i32 as i64
                                } else {
                                    raw as i64
                                };
                                p += 4;
                            }
                            times
                                .entry(id)
                                .or_default()
                                .push((tfdt + dur, tfdt + dur + c, d));
                            lo = lo.min(tfdt + dur + c);
                            hi = hi.max(tfdt + dur + c + d);
                            dur += d;
                        }
                    }
                    _ => {}
                }
            }
            let e = out.entry(id).or_insert((lo, hi));
            e.0 = e.0.min(lo);
            e.1 = e.1.max(hi);
        }
    }
    (out, times)
}

/// Presentation times of a stream's packets in the source file (seconds).
fn source_pts(ffprobe: &str, root: &str, path: &str, sel: &str, intervals: &str) -> Vec<f64> {
    let o = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-read_intervals",
            intervals,
            "-select_streams",
            sel,
            "-show_entries",
            "packet=pts_time",
            "-of",
            "csv=p=0",
        ])
        .arg(format!("{root}/{path}"))
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter_map(|l| l.trim().trim_end_matches(',').parse().ok())
        .collect()
}

fn extinf(playlist: &str) -> Vec<f64> {
    playlist
        .lines()
        .filter_map(|l| l.strip_prefix("#EXTINF:"))
        .map(|l| {
            l.trim_end_matches(',')
                .split(',')
                .next()
                .unwrap()
                .parse()
                .unwrap()
        })
        .collect()
}

struct Run<'a> {
    label: &'a str,
    problems: Vec<String>,
}

impl Run<'_> {
    fn bad(&mut self, msg: String) {
        eprintln!("  PROBLEM {msg}");
        self.problems.push(msg);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore]
#[allow(clippy::needless_range_loop)]
async fn plays_a_real_file() {
    let (Ok(root), Ok(path)) = (
        std::env::var("TACHYON_PLAY_ROOT"),
        std::env::var("TACHYON_PLAY_PATH"),
    ) else {
        eprintln!("SKIP: set TACHYON_PLAY_ROOT and TACHYON_PLAY_PATH");
        return;
    };
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new("tachyon_playback=debug"))
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .try_init();
    let start_s: f64 = std::env::var("TACHYON_PLAY_START")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(600.0);
    let ffmpeg = std::env::var("TACHYON_FFMPEG").unwrap_or_else(|_| "ffmpeg".into());
    let ffprobe = std::env::var("TACHYON_FFPROBE").unwrap_or_else(|_| "ffprobe".into());
    let work = std::env::temp_dir().join(format!("tachyon-playthrough-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();

    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let cfg = work.join("tachyon.toml");
    std::fs::write(&cfg, format!("listen = \"127.0.0.1:{port}\"\ncache_dir = {:?}\nauto_index = false\n\n[[sources]]\nname = \"m\"\nkind = \"local\"\nroot = {root:?}\n", work.join("cache").to_str().unwrap())).unwrap();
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
    let backend = crate::playback::LoopbackBackend {
        app: app.clone(),
        port,
        tokens: None,
    };
    let mut pc = PlaybackConfig::new(
        FfmpegConfig::software(&ffmpeg),
        ffprobe.clone(),
        work.join("transcode"),
    );
    pc.wait_secs = 120;
    let svc = PlaybackService::new(pc, Arc::new(backend));
    let probe = svc.probe("m", &path).await.expect("probe");
    let media = media_info(&probe);
    eprintln!(
        "{path}: {:?}, audio {:?}",
        media.video.as_ref().map(|v| (&v.codec, v.height)),
        media.audio.iter().map(|a| &a.codec).collect::<Vec<_>>()
    );

    let mut all = vec![];
    // As the iPhone plays it (HEVC allowed: the picture is copied), and as a device without HEVC
    // (the picture re-encoded, small to keep it quick, the audio still copied).
    for (label, profile) in [
        ("copied picture", apple(&["h264", "hevc"], None)),
        ("re-encoded picture", apple(&["h264"], Some(360))),
    ] {
        let mut run = Run {
            label,
            problems: vec![],
        };
        let id = format!("play{:0>20}", all.len());
        let started = svc
            .start(StartRequest {
                id: id.clone(),
                source: "m".into(),
                path: path.clone(),
                media: media.clone(),
                request: PlayRequest {
                    profile: Some(profile),
                    ..Default::default()
                },
                start_ms: (start_s * 1000.0) as i64,
                loudness_lufs: None,
            })
            .await
            .expect("start");
        let playlist = svc.media_playlist(&id).unwrap();
        let durs = extinf(&playlist);
        let first = durs.iter().scan(0.0, |t, d| {
            let s = *t;
            *t += d;
            Some(s)
        });
        let first = first
            .enumerate()
            .filter(|(_, s)| *s <= start_s)
            .map(|(i, _)| i)
            .last()
            .unwrap_or(0);
        eprintln!("\n== {label}: {:?} / video {:?} / audio {:?}, {} segments, resume at {start_s} s = segment {first}", started.decision.method, started.decision.video, started.decision.audio, durs.len());

        let init = svc.init_segment(&id).await.expect("init");
        if init.windows(4).any(|w| w == b"edts") {
            run.bad(format!("{label}: the init segment carries edit lists"));
        }
        let tr = tracks(&init);
        // a resume, played on; then a scrub forward, played on
        let stretches = [
            (first, 30usize),
            ((first + 120).min(durs.len().saturating_sub(20)), 20usize),
        ];
        let cum: Vec<f64> = std::iter::once(0.0)
            .chain(durs.iter().scan(0.0, |t, d| {
                *t += d;
                Some(*t)
            }))
            .collect();
        let intervals = stretches
            .iter()
            .map(|(f, c)| {
                format!(
                    "{:.3}%{:.3}",
                    (cum[*f] - 15.0).max(0.0),
                    cum[(*f + c).min(durs.len())] + 15.0
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let copied = matches!(started.decision.video, tachyon_playback::VideoPlan::Copy);
        // copied audio keeps the source's packet times; re-encoded audio has its own
        let src_audio = matches!(started.decision.audio, tachyon_playback::AudioPlan::Copy)
            .then(|| source_pts(&ffprobe, &root, &path, "a:0", &intervals));
        let src_video = source_pts(&ffprobe, &root, &path, "v:0", &intervals);
        eprintln!(
            "  source: {} video and {} audio packets around the stretches",
            src_video.len(),
            src_audio.as_ref().map_or(0, |a| a.len())
        );
        for (si, (from, count)) in stretches.iter().enumerate() {
            let mut file = init.to_vec();
            let mut prev: Option<std::collections::HashMap<u32, (i64, i64)>> = None;
            let mut prev_times: Option<Vec<(i64, i64, i64)>> = None;
            let mut listed = 0.0;
            for n in *from..(*from + count).min(durs.len()) {
                let seg = match svc.media_segment(&id, n).await {
                    Ok(s) => s,
                    Err(e) => {
                        run.bad(format!("{label}: segment {n} failed: {e}"));
                        break;
                    }
                };
                let (sp, times) = span_and_times(&seg);
                let secs = |id: u32, v: i64| {
                    v as f64 / tr.iter().find(|t| t.0 == id).map(|t| t.1).unwrap_or(1) as f64
                };
                let video = tr.iter().find(|t| t.2).map(|t| t.0);
                let audio = tr.iter().find(|t| !t.2).map(|t| t.0);
                if let (Some(v), Some(a)) = (video, audio) {
                    let (vs, ve) = (secs(v, sp[&v].0), secs(v, sp[&v].1));
                    let (as_, ae) = (secs(a, sp[&a].0), secs(a, sp[&a].1));
                    eprintln!("  seg {n:>4}: video {vs:>9.3} -> {ve:>9.3} ({:>6.3} s, playlist {:>6.3})  audio {as_:>9.3} -> {ae:>9.3}", ve - vs, durs[n]);
                    // In sync means at the source's own times: the first sound of the segment is
                    // a packet of the original audio, at that packet's time.
                    let near = |list: &[f64], t: f64| {
                        list.iter().map(|p| (p - t).abs()).fold(f64::MAX, f64::min)
                    };
                    if let Some(src) = &src_audio {
                        let off = near(src, as_);
                        if off > 0.005 {
                            run.bad(format!("{label}: segment {n}: sound starts at {as_:.3}, {off:.3} s off the source's packets"));
                        }
                    }
                    if copied {
                        let off = near(&src_video, vs);
                        if off > 0.005 {
                            run.bad(format!("{label}: segment {n}: picture starts at {vs:.3}, {off:.3} s off the source's frames"));
                        }
                    }
                    // an open GOP's leading frames move a little picture across a cut
                    if ((ve - vs) - durs[n]).abs() > 0.3 {
                        run.bad(format!("{label}: segment {n}: {:.3} s of picture where the playlist says {:.3}", ve - vs, durs[n]));
                    }
                    if let Some(p) = &prev {
                        let gap_v = vs - secs(v, p[&v].1);
                        let gap_a = secs(a, sp[&a].0) - secs(a, p[&a].1);
                        // the previous segment's last frame ends where this one's first starts
                        if gap_v.abs() > 0.06 {
                            run.bad(format!(
                                "{label}: segment {n}: picture {} {:.3} s",
                                if gap_v > 0.0 { "skips" } else { "repeats" },
                                gap_v.abs()
                            ));
                            let show = |t: &[(i64, i64, i64)]| {
                                t.iter()
                                    .map(|(d, p, du)| {
                                        format!(
                                            "dts {:.3} pts {:.3} dur {:.3}",
                                            secs(v, *d),
                                            secs(v, *p),
                                            secs(v, *du)
                                        )
                                    })
                                    .collect::<Vec<_>>()
                            };
                            if let Some(pt) = &prev_times {
                                eprintln!(
                                    "    previous ends:\n      {}",
                                    show(&pt[pt.len().saturating_sub(6)..]).join("\n      ")
                                );
                            }
                            eprintln!(
                                "    this begins:\n      {}",
                                show(&times[&v][..times[&v].len().min(8)]).join("\n      ")
                            );
                        }
                        if gap_a.abs() > 0.06 {
                            run.bad(format!(
                                "{label}: segment {n}: sound {} {:.3} s",
                                if gap_a > 0.0 { "skips" } else { "repeats" },
                                gap_a.abs()
                            ));
                        }
                    }
                }
                // decode times only go up, within a segment and across the join
                if let Some(v) = video {
                    let mut last = prev_times.as_ref().and_then(|t| t.last()).map(|t| t.0);
                    for (i, (d, p, du)) in times.get(&v).into_iter().flatten().enumerate() {
                        if last.is_some_and(|l| *d <= l) {
                            run.bad(format!("{label}: segment {n} sample {i}: decode time {:.4} after {:.4} (pts {:.4}, duration {:.4})", secs(v, *d), secs(v, last.unwrap()), secs(v, *p), secs(v, *du)));
                            break;
                        }
                        last = Some(*d);
                    }
                }
                listed += durs[n];
                prev = Some(sp);
                prev_times = video.and_then(|v| times.get(&v).cloned());
                file.extend_from_slice(&seg);
            }
            // decode the stretch as one stream, as the player does
            let f = work.join(format!("{}-{si}.mp4", label.replace(' ', "-")));
            std::fs::write(&f, &file).unwrap();
            let o = Command::new(&ffmpeg)
                .args(["-v", "error", "-xerror", "-i"])
                .arg(&f)
                // as the player does: by the stream's own timestamps (by default ffmpeg rounds
                // them onto a guessed frame rate, and 23.976 fps on a 1/24 s grid collides at
                // some offsets: Focker In Law from 3257.8 s)
                .args([
                    "-fps_mode",
                    "passthrough",
                    "-enc_time_base:v",
                    "demux",
                    "-f",
                    "null",
                    "-",
                ])
                .output()
                .unwrap();
            if !o.status.success() || !o.stderr.is_empty() {
                run.bad(format!(
                    "{label}: stretch {si} doesn't decode cleanly: {}",
                    String::from_utf8_lossy(&o.stderr)
                        .lines()
                        .take(3)
                        .collect::<Vec<_>>()
                        .join(" | ")
                ));
                let p = Command::new(&ffprobe)
                    .args([
                        "-v",
                        "error",
                        "-select_streams",
                        "v:0",
                        "-show_entries",
                        "packet=pts_time,dts_time,duration_time,flags",
                        "-of",
                        "csv=p=0",
                    ])
                    .arg(&f)
                    .output()
                    .unwrap();
                eprintln!(
                    "    how it reads:\n      {}",
                    String::from_utf8_lossy(&p.stdout)
                        .lines()
                        .take(10)
                        .collect::<Vec<_>>()
                        .join("\n      ")
                );
                let p = Command::new(&ffprobe)
                    .args([
                        "-v",
                        "error",
                        "-show_entries",
                        "stream=index,start_time:format=start_time",
                        "-of",
                        "csv=p=0",
                    ])
                    .arg(&f)
                    .output()
                    .unwrap();
                eprintln!(
                    "    starts: {}",
                    String::from_utf8_lossy(&p.stdout)
                        .lines()
                        .collect::<Vec<_>>()
                        .join(" / ")
                );
            }
            let dur = |sel: &str| -> f64 {
                let o = Command::new(&ffprobe)
                    .args([
                        "-v",
                        "error",
                        "-select_streams",
                        sel,
                        "-show_entries",
                        "packet=pts_time,duration_time",
                        "-of",
                        "csv=p=0",
                    ])
                    .arg(&f)
                    .output()
                    .unwrap();
                let rows: Vec<(f64, f64)> = String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter_map(|l| l.split_once(','))
                    .filter_map(|(a, b)| Some((a.parse().ok()?, b.parse().unwrap_or(0.0))))
                    .collect();
                let lo = rows.iter().map(|r| r.0).fold(f64::MAX, f64::min);
                let hi = rows.iter().map(|r| r.0 + r.1).fold(f64::MIN, f64::max);
                hi - lo
            };
            let (dv, da) = (dur("v:0"), dur("a:0"));
            eprintln!(
                "  stretch {si}: {listed:.3} s listed, {dv:.3} s of picture, {da:.3} s of sound"
            );
            if (dv - listed).abs() > 0.5 || (da - listed).abs() > 0.5 {
                run.bad(format!("{label}: stretch {si}: {listed:.3} s listed but {dv:.3} s of picture and {da:.3} s of sound"));
            }
        }
        eprintln!(
            "  ffmpeg started {} times",
            svc.ffmpeg_starts(&id).unwrap_or(0)
        );
        svc.stop(&id).await;
        all.push(run);
    }
    let problems: Vec<String> = all.iter().flat_map(|r| r.problems.clone()).collect();
    if problems.is_empty() {
        let _ = std::fs::remove_dir_all(&work);
    } else {
        eprintln!("kept {} for a look", work.display());
    }
    for r in &all {
        eprintln!(
            "{}: {}",
            r.label,
            if r.problems.is_empty() {
                "clean".to_string()
            } else {
                format!("{} problems", r.problems.len())
            }
        );
    }
    assert!(
        problems.is_empty(),
        "{} problems:\n{}",
        problems.len(),
        problems.join("\n")
    );
}
