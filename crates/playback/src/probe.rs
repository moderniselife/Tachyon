//! ffprobe against the server's own stream URL.

use std::time::Duration;

use serde_json::Value;

use crate::profile::{norm_codec, norm_container};

#[derive(Debug, Clone, PartialEq)]
pub struct ProbedStream {
    pub index: i32,
    /// "video", "audio" or "subtitle".
    pub kind: String,
    pub codec: String,
    pub language: Option<String>,
    pub title: Option<String>,
    pub channels: Option<i32>,
    pub bitrate: Option<i64>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub hdr: Option<String>,
    /// ffprobe's `pix_fmt` (`yuv420p`, `yuv420p10le`, ...); video only.
    pub pix_fmt: Option<String>,
    /// ffprobe's `field_order` (`progressive`, `tt`, `bb`, `tb`, `bt`); video only.
    pub field_order: Option<String>,
    pub default: bool,
    pub forced: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProbeResult {
    pub container: String,
    pub duration_ms: Option<i64>,
    pub bitrate_kbps: Option<i64>,
    pub streams: Vec<ProbedStream>,
    pub chapters: Vec<ProbedChapter>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProbedChapter {
    pub start_ms: i64,
    pub end_ms: i64,
    pub title: Option<String>,
}

/// Chapters from ffprobe's `chapters` array, in order; empty or zero-length ones dropped.
fn parse_chapters(v: &Value) -> Vec<ProbedChapter> {
    let mut out: Vec<ProbedChapter> = v
        .get("chapters")
        .and_then(|c| c.as_array())
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let start = c.get("start_time").and_then(num::<f64>)?;
            let end = c.get("end_time").and_then(num::<f64>)?;
            let (start_ms, end_ms) = (
                (start * 1000.0).round() as i64,
                (end * 1000.0).round() as i64,
            );
            (end_ms > start_ms && start_ms >= 0).then(|| ProbedChapter {
                start_ms,
                end_ms,
                title: tag(c, "title")
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty()),
            })
        })
        .collect();
    out.sort_by_key(|c| c.start_ms);
    out.truncate(500);
    out
}

fn num<T: std::str::FromStr>(v: &Value) -> Option<T> {
    match v {
        Value::String(s) => s.parse().ok(),
        Value::Number(n) => n.to_string().parse().ok(),
        _ => None,
    }
}

fn tag<'a>(s: &'a Value, key: &str) -> Option<&'a str> {
    let tags = s.get("tags")?.as_object()?;
    tags.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .and_then(|(_, v)| v.as_str())
}

pub fn parse_ffprobe(json: &str) -> anyhow::Result<ProbeResult> {
    let v: Value = serde_json::from_str(json)?;
    let fmt = v
        .get("format")
        .ok_or_else(|| anyhow::anyhow!("no format in ffprobe output"))?;
    let container = norm_container(
        fmt.get("format_name")
            .and_then(|f| f.as_str())
            .unwrap_or("unknown"),
    );
    let duration_ms = fmt
        .get("duration")
        .and_then(num::<f64>)
        .filter(|d| *d > 0.0)
        .map(|d| (d * 1000.0).round() as i64);
    let bitrate_kbps = fmt.get("bit_rate").and_then(num::<i64>).map(|b| b / 1000);
    let mut streams = vec![];
    for s in v
        .get("streams")
        .and_then(|s| s.as_array())
        .into_iter()
        .flatten()
    {
        let kind = match s.get("codec_type").and_then(|t| t.as_str()) {
            Some("video") => "video",
            Some("audio") => "audio",
            Some("subtitle") => "subtitle",
            _ => continue,
        };
        let disp = |k: &str| {
            s.get("disposition")
                .and_then(|d| d.get(k))
                .and_then(num::<i32>)
                .unwrap_or(0)
                == 1
        };
        if kind == "video" && disp("attached_pic") {
            continue;
        }
        let hdr = if kind == "video" {
            let transfer = s
                .get("color_transfer")
                .and_then(|t| t.as_str())
                .unwrap_or("");
            let dovi = s
                .get("side_data_list")
                .and_then(|l| l.as_array())
                .is_some_and(|l| {
                    l.iter().any(|d| {
                        d.get("side_data_type")
                            .and_then(|t| t.as_str())
                            .is_some_and(|t| t.contains("DOVI"))
                    })
                });
            if dovi {
                Some("dolby-vision".to_string())
            } else if transfer == "smpte2084" {
                Some("hdr10".to_string())
            } else if transfer == "arib-std-b67" {
                Some("hlg".to_string())
            } else {
                None
            }
        } else {
            None
        };
        let bitrate = s
            .get("bit_rate")
            .and_then(num::<i64>)
            .or_else(|| tag(s, "BPS").and_then(|b| b.parse().ok()));
        streams.push(ProbedStream {
            index: s
                .get("index")
                .and_then(num::<i32>)
                .unwrap_or(streams.len() as i32),
            kind: kind.into(),
            codec: norm_codec(s.get("codec_name").and_then(|c| c.as_str()).unwrap_or("")),
            language: tag(s, "language")
                .filter(|l| *l != "und")
                .map(str::to_string),
            title: tag(s, "title").map(str::to_string),
            channels: s.get("channels").and_then(num::<i32>),
            bitrate,
            width: s.get("width").and_then(num::<i32>),
            height: s.get("height").and_then(num::<i32>),
            hdr,
            pix_fmt: (kind == "video")
                .then(|| {
                    s.get("pix_fmt")
                        .and_then(|p| p.as_str())
                        .map(str::to_string)
                })
                .flatten(),
            field_order: if kind == "video" {
                s.get("field_order")
                    .and_then(|f| f.as_str())
                    .map(str::to_string)
            } else {
                None
            },
            default: disp("default"),
            forced: disp("forced"),
        });
    }
    Ok(ProbeResult {
        container,
        duration_ms,
        bitrate_kbps,
        streams,
        chapters: parse_chapters(&v),
    })
}

/// Probes `url` (a loopback stream URL). Small analysis limits: the open index is cached, so
/// the header is all that is read.
pub async fn run_ffprobe(
    ffprobe: &str,
    url: &str,
    timeout: Duration,
) -> anyhow::Result<ProbeResult> {
    run_ffprobe_with(ffprobe, url, &[], timeout).await
}

/// `run_ffprobe` with extra input options (HTTP headers such as `-user_agent`) before the URL.
pub async fn run_ffprobe_with(
    ffprobe: &str,
    url: &str,
    input_args: &[String],
    timeout: Duration,
) -> anyhow::Result<ProbeResult> {
    let child = tokio::process::Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-probesize",
            "5000000",
            "-analyzeduration",
            "3000000",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            "-show_chapters",
        ])
        .args(input_args)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(timeout, child)
        .await
        .map_err(|_| anyhow::anyhow!("ffprobe timed out"))??;
    anyhow::ensure!(
        out.status.success(),
        "ffprobe failed: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    parse_ffprobe(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(test)]
mod tests {
    #[test]
    fn chapters_are_parsed() {
        let p = super::parse_ffprobe(r#"{"format": {"format_name": "matroska,webm", "duration": "1300.0"}, "streams": [],
            "chapters": [{"start_time": "90.000000", "end_time": "1200.500000", "tags": {"title": "Part A"}},
                         {"start_time": "0.000000", "end_time": "90.000000", "tags": {"title": " Opening "}},
                         {"start_time": "5.0", "end_time": "5.0"}]}"#).unwrap();
        assert_eq!(p.chapters.len(), 2);
        assert_eq!(
            (
                p.chapters[0].start_ms,
                p.chapters[0].end_ms,
                p.chapters[0].title.as_deref()
            ),
            (0, 90_000, Some("Opening"))
        );
        assert_eq!(p.chapters[1].end_ms, 1_200_500);
    }

    use super::*;

    const SAMPLE: &str = r#"{
      "streams": [
        {"index":0,"codec_name":"hevc","codec_type":"video","width":3840,"height":2160,"color_transfer":"smpte2084","disposition":{"default":1,"attached_pic":0},"tags":{"BPS":"45000000"}},
        {"index":1,"codec_name":"truehd","codec_type":"audio","channels":8,"disposition":{"default":1},"tags":{"language":"eng","title":"Atmos"}},
        {"index":2,"codec_name":"ac3","codec_type":"audio","channels":6,"bit_rate":"640000","disposition":{"default":0},"tags":{"language":"jpn"}},
        {"index":3,"codec_name":"hdmv_pgs_subtitle","codec_type":"subtitle","disposition":{"forced":1},"tags":{"language":"eng"}},
        {"index":4,"codec_name":"subrip","codec_type":"subtitle","disposition":{},"tags":{"language":"und"}},
        {"index":5,"codec_name":"mjpeg","codec_type":"video","disposition":{"attached_pic":1}}
      ],
      "format": {"format_name":"matroska,webm","duration":"7260.500000","bit_rate":"48000000"}
    }"#;

    #[test]
    fn parses_ffprobe_json() {
        let r = parse_ffprobe(SAMPLE).unwrap();
        assert_eq!(r.container, "mkv");
        assert_eq!(r.duration_ms, Some(7_260_500));
        assert_eq!(r.bitrate_kbps, Some(48_000));
        assert_eq!(r.streams.len(), 5, "cover art is skipped");
        let v = &r.streams[0];
        assert_eq!(
            (v.codec.as_str(), v.height, v.hdr.as_deref(), v.bitrate),
            ("hevc", Some(2160), Some("hdr10"), Some(45_000_000))
        );
        let a = &r.streams[1];
        assert_eq!(
            (
                a.codec.as_str(),
                a.channels,
                a.default,
                a.language.as_deref(),
                a.title.as_deref()
            ),
            ("truehd", Some(8), true, Some("eng"), Some("Atmos"))
        );
        assert_eq!(r.streams[2].bitrate, Some(640_000));
        assert!(r.streams[3].forced);
        assert_eq!(r.streams[4].language, None, "und is not a language");
    }

    #[test]
    fn dolby_vision_side_data() {
        let j = r#"{"streams":[{"index":0,"codec_name":"hevc","codec_type":"video","width":1920,"height":1080,"side_data_list":[{"side_data_type":"DOVI configuration record"}],"disposition":{}}],"format":{"format_name":"mov,mp4,m4a,3gp,3g2,mj2"}}"#;
        let r = parse_ffprobe(j).unwrap();
        assert_eq!(r.container, "mp4");
        assert_eq!(r.streams[0].hdr.as_deref(), Some("dolby-vision"));
        assert_eq!(r.duration_ms, None);
    }

    #[test]
    fn rejects_garbage() {
        assert!(parse_ffprobe("not json").is_err());
        assert!(parse_ffprobe("{}").is_err());
    }
}
