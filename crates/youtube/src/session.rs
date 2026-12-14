//! Playing a video: ffmpeg copies YouTube's picture and sound (through the loopback reader) into
//! an HLS fMP4 playlist in a folder of its own, which the API serves to the player. Remuxing runs
//! far faster than real time, so the playlist (an EVENT playlist, ended when ffmpeg finishes)
//! soon covers the whole video. Live streams become a sliding-window live playlist.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use tokio::process::Child;

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub(crate) struct Session {
    pub id: String,
    pub dir: PathBuf,
    pub live: bool,
    /// Where the player starts (EXT-X-START), seconds.
    pub start_s: Mutex<f64>,
    pub tokens: Vec<String>,
    pub child: Mutex<Option<Child>>,
    pub last: AtomicI64,
    pub profile: i64,
}

impl Session {
    pub fn touch(&self) {
        self.last.store(now(), Ordering::Relaxed);
    }
    pub fn idle_secs(&self) -> i64 {
        now() - self.last.load(Ordering::Relaxed)
    }
}

pub(crate) struct Job<'a> {
    pub inputs: Vec<String>,
    /// Headers for inputs read straight from YouTube (live HLS).
    pub headers: &'a [(String, String)],
    pub live: bool,
    pub copy_video: bool,
    pub copy_audio: bool,
    /// The H.264 encoder when the picture can't be copied.
    pub encoder: &'a str,
    pub dir: &'a Path,
}

pub(crate) fn ffmpeg_args(job: &Job) -> Vec<String> {
    let mut a: Vec<String> = vec![];
    let mut push = |items: &[&str]| a.extend(items.iter().map(|s| s.to_string()));
    push(&["-hide_banner", "-loglevel", "warning", "-nostdin", "-y"]);
    for input in &job.inputs {
        if !job.headers.is_empty() && !input.starts_with("http://127.0.0.1") {
            let ua = job
                .headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("user-agent"));
            if let Some((_, ua)) = ua {
                push(&["-user_agent", ua]);
            }
            let rest: String = job
                .headers
                .iter()
                .filter(|(k, _)| !k.eq_ignore_ascii_case("user-agent"))
                .map(|(k, v)| format!("{k}: {v}\r\n"))
                .collect();
            if !rest.is_empty() {
                push(&["-headers", &rest]);
            }
        }
        if job.live {
            push(&[
                "-reconnect",
                "1",
                "-reconnect_streamed",
                "1",
                "-reconnect_delay_max",
                "5",
            ]);
        }
        push(&["-i", input]);
    }
    if job.inputs.len() == 2 {
        push(&["-map", "0:v:0", "-map", "1:a:0"]);
    } else {
        push(&["-map", "0:v:0", "-map", "0:a:0?"]);
    }
    push(&["-sn", "-dn", "-map_metadata", "-1"]);
    if job.copy_video {
        push(&["-c:v", "copy"]);
    } else {
        push(&["-c:v", job.encoder, "-pix_fmt", "yuv420p"]);
        if job.encoder == "libx264" {
            push(&["-preset", "veryfast", "-crf", "21"]);
        } else if job.encoder.ends_with("_nvenc") {
            push(&["-preset", "p4", "-rc", "vbr", "-cq", "23"]);
        }
        let seg = if job.live { 4 } else { 6 };
        push(&["-force_key_frames", &format!("expr:gte(t,n_forced*{seg})")]);
    }
    if job.copy_audio {
        push(&["-c:a", "copy"]);
    } else {
        push(&["-c:a", "aac", "-b:a", "160k", "-ac", "2"]);
    }
    let dir = job.dir.display();
    push(&[
        "-f",
        "hls",
        "-hls_segment_type",
        "fmp4",
        "-hls_fmp4_init_filename",
        "init.mp4",
    ]);
    if job.live {
        push(&[
            "-hls_time",
            "4",
            "-hls_list_size",
            "12",
            "-hls_flags",
            "delete_segments+independent_segments+temp_file",
        ]);
    } else {
        push(&[
            "-hls_time",
            "6",
            "-hls_playlist_type",
            "event",
            "-hls_flags",
            "independent_segments+temp_file",
        ]);
    }
    push(&[
        "-hls_segment_filename",
        &format!("{dir}/seg_%05d.m4s"),
        &format!("{dir}/index.m3u8"),
    ]);
    a
}

/// Seconds of media in a playlist, and whether it is finished.
pub(crate) fn produced(playlist: &str) -> (f64, bool) {
    let secs = playlist
        .lines()
        .filter_map(|l| l.strip_prefix("#EXTINF:"))
        .filter_map(|l| l.split(',').next()?.trim().parse::<f64>().ok())
        .sum();
    (secs, playlist.contains("#EXT-X-ENDLIST"))
}

/// The playlist as served: a VOD one tells the player where to start.
pub(crate) fn served_playlist(playlist: &str, live: bool, start_s: f64) -> String {
    if live || playlist.contains("#EXT-X-START") {
        return playlist.to_string();
    }
    let start = format!(
        "#EXT-X-START:TIME-OFFSET={:.3},PRECISE=YES",
        start_s.max(0.0)
    );
    match playlist.split_once('\n') {
        Some((first, rest)) if first.trim() == "#EXTM3U" => format!("{first}\n{start}\n{rest}"),
        _ => playlist.to_string(),
    }
}

/// Files a session serves: the playlist, the init segment and `seg_NNNNN.m4s`.
pub(crate) fn valid_file(name: &str) -> bool {
    name == "index.m3u8"
        || name == "init.mp4"
        || name
            .strip_prefix("seg_")
            .and_then(|r| r.strip_suffix(".m4s"))
            .is_some_and(|n| !n.is_empty() && n.len() <= 8 && n.bytes().all(|b| b.is_ascii_digit()))
}

pub(crate) fn content_type(name: &str) -> &'static str {
    if name.ends_with(".m3u8") {
        "application/vnd.apple.mpegurl"
    } else {
        "video/mp4"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job<'a>(
        inputs: Vec<String>,
        live: bool,
        copy: bool,
        headers: &'a [(String, String)],
    ) -> Job<'a> {
        Job {
            inputs,
            headers,
            live,
            copy_video: copy,
            copy_audio: copy,
            encoder: "libx264",
            dir: Path::new("/w/abc"),
        }
    }

    #[test]
    fn split_streams_are_copied_into_an_event_playlist() {
        let a = ffmpeg_args(&job(
            vec![
                "http://127.0.0.1:9/s/v".into(),
                "http://127.0.0.1:9/s/a".into(),
            ],
            false,
            true,
            &[],
        ));
        let s = a.join(" ");
        assert!(
            s.contains("-i http://127.0.0.1:9/s/v -i http://127.0.0.1:9/s/a -map 0:v:0 -map 1:a:0")
        );
        assert!(s.contains("-c:v copy") && s.contains("-c:a copy"));
        assert!(s.contains("-hls_playlist_type event"));
        assert!(s.ends_with("-hls_segment_filename /w/abc/seg_%05d.m4s /w/abc/index.m3u8"));
        assert!(!s.contains("-user_agent"));
    }

    #[test]
    fn live_hls_carries_headers_and_reencodes_when_asked() {
        let h = vec![
            ("User-Agent".to_string(), "UA x".to_string()),
            ("Accept".to_string(), "*/*".to_string()),
        ];
        let a = ffmpeg_args(&job(
            vec!["https://manifest.googlevideo.com/x.m3u8".into()],
            true,
            false,
            &h,
        ));
        let i = a.iter().position(|x| x == "-user_agent").unwrap();
        assert_eq!(a[i + 1], "UA x");
        assert!(a.contains(&"Accept: */*\r\n".to_string()));
        let s = a.join(" ");
        assert!(s.contains("-map 0:v:0 -map 0:a:0?"));
        assert!(s.contains("-c:v libx264") && s.contains("-c:a aac"));
        assert!(s.contains("delete_segments") && !s.contains("event"));
    }

    #[test]
    fn playlists() {
        let p =
            "#EXTM3U\n#EXT-X-VERSION:7\n#EXTINF:6.0,\nseg_00000.m4s\n#EXTINF:4.5,\nseg_00001.m4s\n";
        assert_eq!(produced(p), (10.5, false));
        assert!(produced(&format!("{p}#EXT-X-ENDLIST\n")).1);
        let s = served_playlist(p, false, 90.0);
        assert!(
            s.starts_with("#EXTM3U\n#EXT-X-START:TIME-OFFSET=90.000,PRECISE=YES\n#EXT-X-VERSION:7")
        );
        assert_eq!(served_playlist(p, true, 90.0), p);
    }

    #[test]
    fn file_names() {
        assert!(valid_file("index.m3u8") && valid_file("init.mp4") && valid_file("seg_00012.m4s"));
        assert!(
            !valid_file("../x")
                && !valid_file("seg_.m4s")
                && !valid_file("seg_1a.m4s")
                && !valid_file("ffmpeg.log")
        );
    }
}
