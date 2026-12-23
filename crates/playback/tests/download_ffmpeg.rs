//! Runs the download command line against a real ffmpeg on a tiny synthetic (lavfi) source:
//! one MP4 with H.264 video, stereo AAC, a text subtitle track and the chapters. Skipped
//! when ffmpeg is not installed.

use std::path::PathBuf;
use std::time::Duration;

use tachyon_playback::download::{build_args, plan, text_tracks, Quality};
use tachyon_playback::ffmpeg::{FfmpegCaps, FfmpegConfig, Hwaccel};
use tachyon_playback::media::{AudioStream, MediaInfo, SubStream, VideoStream};
use tachyon_playback::probe::run_ffprobe;
use tachyon_playback::ClientProfile;

fn ffmpeg() -> Option<String> {
    for p in ["/usr/local/bin/ffmpeg", "ffmpeg"] {
        if std::process::Command::new(p)
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            return Some(p.to_string());
        }
    }
    eprintln!("SKIP: no ffmpeg");
    None
}

fn ffprobe(ff: &str) -> String {
    let sibling = ff.replace("ffmpeg", "ffprobe");
    if std::path::Path::new(&sibling).exists() {
        sibling
    } else {
        "ffprobe".into()
    }
}

fn run(ff: &str, args: &[String]) {
    let out = std::process::Command::new(ff).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[tokio::test]
async fn transcodes_a_source_into_one_small_mp4() {
    let Some(ff) = ffmpeg() else { return };
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    std::fs::write(d.join("s.srt"), "1\n00:00:00,500 --> 00:00:01,500\nHello there\n\n2\n00:00:02,000 --> 00:00:02,800\nGeneral Kenobi\n").unwrap();
    std::fs::write(
        d.join("meta.txt"),
        ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1500\ntitle=One\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=1500\nEND=3000\ntitle=Two\n",
    )
    .unwrap();
    let src = d.join("src.mkv");
    let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    run(
        &ff,
        &a(&[
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=3:size=1280x720:rate=24",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=3:sample_rate=48000",
            "-i",
            d.join("s.srt").to_str().unwrap(),
            "-i",
            d.join("meta.txt").to_str().unwrap(),
            "-map",
            "0:v",
            "-map",
            "1:a",
            "-map",
            "2:s",
            "-map_metadata",
            "3",
            "-c:v",
            "libx264",
            "-c:a",
            "ac3",
            "-ac",
            "6",
            "-c:s",
            "srt",
            "-metadata:s:s:0",
            "language=eng",
            src.to_str().unwrap(),
        ]),
    );

    // what the catalog would say about it
    let probed = run_ffprobe(
        &ffprobe(&ff),
        src.to_str().unwrap(),
        Duration::from_secs(20),
    )
    .await
    .unwrap();
    assert_eq!(probed.chapters.len(), 2);
    let mut media = MediaInfo {
        container: "mkv".into(),
        duration_ms: probed.duration_ms,
        ..Default::default()
    };
    for s in &probed.streams {
        match s.kind.as_str() {
            "video" => {
                media.video = Some(VideoStream {
                    index: s.index,
                    codec: s.codec.clone(),
                    width: s.width,
                    height: s.height,
                    bitrate_kbps: None,
                    hdr: None,
                    pix_fmt: None,
                })
            }
            "audio" => media.audio.push(AudioStream {
                index: s.index,
                codec: s.codec.clone(),
                language: s.language.clone(),
                title: None,
                channels: s.channels,
                bitrate_kbps: None,
                default: true,
            }),
            _ => media.subs.push(SubStream {
                index: s.index,
                codec: s.codec.clone(),
                language: s.language.clone(),
                title: None,
                default: false,
                forced: false,
            }),
        }
    }
    let profile = ClientProfile {
        containers: vec!["mp4".into()],
        video_codecs: vec!["h264".into()],
        audio_codecs: vec!["aac".into()],
        hls: true,
        ..Default::default()
    };
    let p = plan(&media, &profile, Quality::Low);
    assert_eq!((p.max_height, p.hevc), (480, false));
    let cfg = FfmpegConfig {
        path: ff.clone(),
        hwaccel: Hwaccel::None,
        device: None,
        caps: FfmpegCaps::detect(&ff).await,
    };
    let out: PathBuf = d.join("out.mp4");
    let args = build_args(&cfg, &p, src.to_str().unwrap(), &out, &text_tracks(&media));
    run(&ff, &args);

    let size = std::fs::metadata(&out).unwrap().len();
    assert!(
        size > 1000 && size < 400_000,
        "a 3 second 480p clip is small: {size}"
    );
    let r = run_ffprobe(
        &ffprobe(&ff),
        out.to_str().unwrap(),
        Duration::from_secs(20),
    )
    .await
    .unwrap();
    assert_eq!(r.container, "mp4");
    let v = r.streams.iter().find(|s| s.kind == "video").unwrap();
    assert_eq!(v.codec, "h264");
    assert_eq!(v.height, Some(480));
    let au = r.streams.iter().find(|s| s.kind == "audio").unwrap();
    assert_eq!((au.codec.as_str(), au.channels), ("aac", Some(2)));
    let sub = r.streams.iter().find(|s| s.kind == "subtitle").unwrap();
    assert_eq!(sub.codec, "mov_text");
    assert_eq!(sub.language.as_deref(), Some("eng"));
    assert_eq!(r.chapters.len(), 2, "chapters are kept");
    assert_eq!(r.chapters[0].title.as_deref(), Some("One"));
    assert!(r.duration_ms.unwrap() > 2500);
}
