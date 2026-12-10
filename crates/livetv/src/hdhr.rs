//! HDHomeRun tuners (real SiliconDust devices and software emulators): `/discover.json`,
//! `/lineup.json`, `/lineup_status.json`, `/status.json` and the errors a stream request can answer.

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Discover {
    pub tuner_count: Option<i32>,
    pub device_id: Option<String>,
    pub friendly_name: Option<String>,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub base_url: Option<String>,
    pub lineup_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LineupEntry {
    pub guide_number: String,
    pub guide_name: String,
    pub url: String,
    pub hd: bool,
    pub logo: Option<String>,
    pub lineup_identifier: Option<String>,
    /// `DRM: 1`: the channel is copy-protected and the tuner will not stream it.
    pub drm: bool,
    /// `Favorite: 1`: starred on the device.
    pub favorite: bool,
    /// `VideoCodec` as the device reports it (`MPEG2`, `H264`, `HEVC`), normalised to ffprobe names.
    pub video_codec: Option<String>,
    /// `AudioCodec` (`AC3`, `EAC3`, `AAC`, `MPEG`, `AC4`), normalised to ffprobe names.
    pub audio_codec: Option<String>,
}

/// Device codec names to the names ffprobe and the client profiles use.
pub fn norm_hint_codec(c: &str) -> Option<String> {
    let l = c
        .trim()
        .to_ascii_lowercase()
        .replace(['-', '_', ' ', '.'], "");
    let out = match l.as_str() {
        "" | "none" | "unknown" => return None,
        "mpeg2" | "mpeg2video" | "mpeg2v" => "mpeg2video",
        "h264" | "avc" => "h264",
        "h265" | "hevc" => "hevc",
        "ac3" | "a52" => "ac3",
        "eac3" | "ec3" | "ddp" => "eac3",
        "ac4" => "ac4",
        "aac" | "aacadts" => "aac",
        "aaclatm" | "latm" | "mp4a" => "aac_latm",
        "mpeg" | "mp2" | "mpeg1" | "mpega" | "mpeg1audio" | "mpeg2audio" => "mp2",
        "mp3" => "mp3",
        other => return Some(other.to_string()),
    };
    Some(out.to_string())
}

pub fn parse_discover(json: &str) -> anyhow::Result<Discover> {
    let v: Value = serde_json::from_str(json)?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    Ok(Discover {
        tuner_count: v
            .get("TunerCount")
            .and_then(Value::as_i64)
            .map(|n| n as i32)
            .filter(|n| *n > 0),
        device_id: s("DeviceID"),
        friendly_name: s("FriendlyName"),
        model: s("ModelNumber"),
        firmware: s("FirmwareVersion"),
        base_url: s("BaseURL"),
        lineup_url: s("LineupURL"),
    })
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(Value::String(s)) => matches!(s.as_str(), "1" | "true" | "True"),
        _ => false,
    }
}

/// Entries without a stream URL are dropped; a relative URL is resolved against `base`.
pub fn parse_lineup(json: &str, base: &str) -> anyhow::Result<Vec<LineupEntry>> {
    let v: Value = serde_json::from_str(json)?;
    let arr = v
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("lineup.json is not a list"))?;
    let base = base.trim_end_matches('/');
    let mut out = vec![];
    for e in arr {
        let s = |k: &str| {
            e.get(k)
                .and_then(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .or_else(|| v.as_i64().map(|n| n.to_string()))
                })
                .filter(|s| !s.trim().is_empty())
        };
        let Some(url) = s("URL") else { continue };
        let url = if url.starts_with("http://") || url.starts_with("https://") {
            url
        } else {
            format!("{base}/{}", url.trim_start_matches('/'))
        };
        let number = s("GuideNumber").unwrap_or_default();
        let name = s("GuideName").unwrap_or_else(|| number.clone());
        if number.is_empty() && name.is_empty() {
            continue;
        }
        out.push(LineupEntry {
            guide_number: number,
            guide_name: name,
            url,
            hd: truthy(e.get("HD")),
            logo: s("Logo").or_else(|| s("LogoURL")),
            lineup_identifier: s("lineupIdentifier").or_else(|| s("LineupIdentifier")),
            drm: truthy(e.get("DRM")),
            favorite: truthy(e.get("Favorite")),
            video_codec: s("VideoCodec").and_then(|c| norm_hint_codec(&c)),
            audio_codec: s("AudioCodec").and_then(|c| norm_hint_codec(&c)),
        });
    }
    Ok(out)
}

/// Transcode profiles an HDHomeRun EXTEND/SCRIBE model understands as `?transcode=`.
pub const DEVICE_TRANSCODE_PROFILES: &[&str] = &[
    "heavy",
    "mobile",
    "internet720",
    "internet480",
    "internet360",
    "internet240",
];

/// `url` with the device-side transcode profile added (HDHomeRun stream URLs take `?transcode=`).
pub fn with_transcode(url: &str, profile: &str) -> String {
    if url.contains("transcode=") {
        return url.to_string();
    }
    format!(
        "{url}{}transcode={profile}",
        if url.contains('?') { '&' } else { '?' }
    )
}

/// Why a tuner would not stream a channel.
#[derive(Debug, Clone, PartialEq)]
pub enum TunerError {
    /// Every tuner of the device is taken (HTTP 503; `X-HDHomeRun-Error` 805, 806, 807).
    Busy(String),
    /// Anything else the device said.
    Failed(String),
}

/// Maps a failed stream request (status, `X-HDHomeRun-Error` header, body) to what to tell the user.
/// `None` when the status is a success.
pub fn map_tuner_error(status: u16, hdhr_error: Option<&str>, body: &str) -> Option<TunerError> {
    if (200..300).contains(&status) {
        return None;
    }
    let text = hdhr_error
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .or_else(|| Some(body.trim()).filter(|b| !b.is_empty() && b.len() < 200));
    let code: Option<u32> = text
        .and_then(|t| {
            t.split(|c: char| !c.is_ascii_digit())
                .find(|p| p.len() == 3)
        })
        .and_then(|p| p.parse().ok());
    let lower = text.unwrap_or("").to_ascii_lowercase();
    let busy_text =
        lower.contains("in use") || lower.contains("all tuners") || lower.contains("locked");
    Some(match code {
        Some(805) => TunerError::Busy(
            "All tuners of this device are in use. Stop another stream or recording and try again."
                .into(),
        ),
        Some(806) => TunerError::Busy(
            "This tuner is in use by another device. Try again when it is free.".into(),
        ),
        Some(807) => TunerError::Busy(
            "This tuner is locked by another client. Try again when it is free.".into(),
        ),
        Some(801) => {
            TunerError::Failed("The tuner didn't understand the request (801 Bad Request).".into())
        }
        Some(802) => TunerError::Failed("The tuner has no such channel (802).".into()),
        Some(803) => TunerError::Failed(
            "The tuner can't tune this channel: no signal or no subscription (803).".into(),
        ),
        Some(c @ 800..=899) => TunerError::Failed(format!(
            "The tuner refused the stream ({c}){}.",
            text.map(
                |t| t.trim_start_matches(|ch: char| ch.is_ascii_digit() || ch == ' ' || ch == '-')
            )
            .filter(|t| !t.is_empty())
            .map(|t| format!(": {t}"))
            .unwrap_or_default()
        )),
        _ if status == 503 && (busy_text || text.is_none()) => TunerError::Busy(
            "All tuners of this device are in use. Stop another stream or recording and try again."
                .into(),
        ),
        _ if status == 503 => TunerError::Failed(format!(
            "The tuner is unavailable (503: {}).",
            text.unwrap_or_default()
        )),
        _ if status == 404 => {
            TunerError::Failed("The tuner has no such channel (404). Refresh the lineup.".into())
        }
        _ => TunerError::Failed(format!("The tuner answered HTTP {status}.")),
    })
}

/// One tuner's progress of a channel scan (`/lineup_status.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScanStatus {
    pub scanning: bool,
    /// 0 to 100.
    pub progress: Option<i32>,
    pub found: Option<i32>,
    pub source: Option<String>,
    pub sources: Vec<String>,
}

pub fn parse_lineup_status(json: &str) -> anyhow::Result<ScanStatus> {
    let v: Value = serde_json::from_str(json)?;
    let int = |k: &str| {
        v.get(k)
            .and_then(|x| {
                x.as_i64()
                    .or_else(|| x.as_str().and_then(|s| s.parse().ok()))
            })
            .map(|n| n as i32)
    };
    Ok(ScanStatus {
        scanning: int("ScanInProgress").unwrap_or(0) != 0,
        progress: int("Progress").map(|p| p.clamp(0, 100)),
        found: int("Found"),
        source: v.get("Source").and_then(Value::as_str).map(str::to_string),
        sources: v
            .get("SourceList")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
    })
}

/// The scan source the device understands for `Antenna` / `Cable` (case-insensitive).
pub fn scan_source(s: &str) -> Option<&'static str> {
    match s.trim().to_ascii_lowercase().as_str() {
        "antenna" => Some("Antenna"),
        "cable" => Some("Cable"),
        _ => None,
    }
}

/// One tuner of a device in `/status.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TunerSignal {
    /// `tuner0`
    pub resource: String,
    pub channel: Option<String>,
    pub channel_name: Option<String>,
    pub frequency_hz: Option<i64>,
    pub signal_strength: Option<i32>,
    pub signal_quality: Option<i32>,
    pub symbol_quality: Option<i32>,
    pub bitrate_bps: Option<i64>,
    /// The client the tuner is streaming to.
    pub target: Option<String>,
    pub in_use: bool,
}

/// Tuners without a `Resource` of the `tunerN` form (e.g. `mc`, `t0`) are skipped.
pub fn parse_status(json: &str) -> anyhow::Result<Vec<TunerSignal>> {
    let v: Value = serde_json::from_str(json)?;
    let arr = v
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("status.json is not a list"))?;
    let mut out = vec![];
    for e in arr {
        let s = |k: &str| {
            e.get(k)
                .and_then(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .or_else(|| v.as_i64().map(|n| n.to_string()))
                })
                .filter(|s| !s.trim().is_empty())
        };
        let n = |k: &str| {
            e.get(k).and_then(|v| {
                v.as_i64()
                    .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
            })
        };
        let Some(resource) = s("Resource").filter(|r| r.starts_with("tuner")) else {
            continue;
        };
        let target = s("TargetIP");
        let channel = s("VctNumber");
        out.push(TunerSignal {
            in_use: target.is_some() || channel.is_some() || n("Frequency").is_some_and(|f| f > 0),
            resource,
            channel,
            channel_name: s("VctName"),
            frequency_hz: n("Frequency"),
            signal_strength: n("SignalStrengthPercent").map(|x| x as i32),
            signal_quality: n("SignalQualityPercent").map(|x| x as i32),
            symbol_quality: n("SymbolQualityPercent").map(|x| x as i32),
            bitrate_bps: n("NetworkRate"),
            target,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discover_and_lineup() {
        let d = parse_discover(r#"{"FriendlyName":"10 Play","DeviceID":"ABCD1234","TunerCount":2,"BaseURL":"http://x"}"#).unwrap();
        assert_eq!(
            d,
            Discover {
                tuner_count: Some(2),
                device_id: Some("ABCD1234".into()),
                friendly_name: Some("10 Play".into()),
                base_url: Some("http://x".into()),
                ..Default::default()
            }
        );
        let l = parse_lineup(
            r#"[{"GuideNumber":"10","GuideName":"10 HD","URL":"http://h:5005/auto/v10","HD":1,"Logo":"http://l/10.png","lineupIdentifier":"10.au"},
                {"GuideNumber":"11","GuideName":"10 Bold","URL":"/auto/v11","HD":false},
                {"GuideNumber":"12","GuideName":"No url"},
                {"GuideNumber":13,"GuideName":"Numeric","URL":"http://h/13","HD":"1"}]"#,
            "http://h:5005/",
        )
        .unwrap();
        assert_eq!(l.len(), 3);
        assert!(
            l[0].hd && l[0].lineup_identifier.as_deref() == Some("10.au") && l[0].logo.is_some()
        );
        assert_eq!(l[1].url, "http://h:5005/auto/v11");
        assert!(!l[1].hd);
        assert_eq!(l[2].guide_number, "13");
        assert!(l[2].hd);
        assert!(parse_lineup("{}", "http://h").is_err());
    }

    const REAL_LINEUP: &str = r#"[
      {"GuideNumber":"2.1","GuideName":"ABC HD","VideoCodec":"MPEG2","AudioCodec":"AC3","HD":1,"Favorite":1,"URL":"http://192.168.1.50:5004/auto/v2.1"},
      {"GuideNumber":"7.1","GuideName":"Seven","VideoCodec":"H264","AudioCodec":"AAC","HD":1,"URL":"http://192.168.1.50:5004/auto/v7.1"},
      {"GuideNumber":"9.1","GuideName":"Nine 4K","VideoCodec":"HEVC","AudioCodec":"AC-4","HD":1,"URL":"http://192.168.1.50:5004/auto/v9.1"},
      {"GuideNumber":"11.1","GuideName":"Protected","VideoCodec":"MPEG2","AudioCodec":"AC3","DRM":1,"URL":"http://192.168.1.50:5004/auto/v11.1"},
      {"GuideNumber":"12.1","GuideName":"Radio","AudioCodec":"MPEG","URL":"http://192.168.1.50:5004/auto/v12.1"}
    ]"#;

    #[test]
    fn real_device_lineup_hints() {
        let l = parse_lineup(REAL_LINEUP, "http://192.168.1.50").unwrap();
        assert_eq!(l.len(), 5);
        assert_eq!(
            (
                l[0].video_codec.as_deref(),
                l[0].audio_codec.as_deref(),
                l[0].favorite,
                l[0].drm
            ),
            (Some("mpeg2video"), Some("ac3"), true, false)
        );
        assert_eq!(
            (l[1].video_codec.as_deref(), l[1].audio_codec.as_deref()),
            (Some("h264"), Some("aac"))
        );
        assert_eq!(
            (l[2].video_codec.as_deref(), l[2].audio_codec.as_deref()),
            (Some("hevc"), Some("ac4"))
        );
        assert!(l[3].drm && !l[3].favorite);
        assert_eq!(
            (l[4].video_codec.as_deref(), l[4].audio_codec.as_deref()),
            (None, Some("mp2"))
        );
    }

    #[test]
    fn real_device_discover_json() {
        let d = parse_discover(r#"{"FriendlyName":"HDHomeRun FLEX 4K","ModelNumber":"HDFX-4K","FirmwareName":"hdhomerun_dvr_atsc3","FirmwareVersion":"20240101","DeviceID":"1080ABCD","TunerCount":4,"BaseURL":"http://192.168.1.50:80","LineupURL":"http://192.168.1.50:80/lineup.json"}"#).unwrap();
        assert_eq!(
            (d.model.as_deref(), d.firmware.as_deref(), d.tuner_count),
            (Some("HDFX-4K"), Some("20240101"), Some(4))
        );
        assert_eq!(
            d.lineup_url.as_deref(),
            Some("http://192.168.1.50:80/lineup.json")
        );
    }

    #[test]
    fn tuner_errors_are_mapped() {
        assert_eq!(map_tuner_error(200, None, ""), None);
        for (code, hdr) in [
            (805, "805 - All Tuners In Use"),
            (806, "806 - Tuner In Use"),
            (807, "807 - Tuner Locked"),
        ] {
            let e = map_tuner_error(503, Some(hdr), "").unwrap();
            assert!(matches!(e, TunerError::Busy(_)), "{code}");
        }
        assert!(matches!(
            map_tuner_error(503, None, "All Tuners In Use"),
            Some(TunerError::Busy(_))
        ));
        assert!(matches!(
            map_tuner_error(503, None, ""),
            Some(TunerError::Busy(_))
        ));
        let TunerError::Failed(m) =
            map_tuner_error(503, Some("803 - Channel not found"), "").unwrap()
        else {
            panic!()
        };
        assert!(m.contains("803"));
        let TunerError::Failed(m) = map_tuner_error(503, Some("808 - Weird"), "").unwrap() else {
            panic!()
        };
        assert!(m.contains("808") && m.contains("Weird"));
        assert!(matches!(
            map_tuner_error(404, None, ""),
            Some(TunerError::Failed(_))
        ));
        assert!(matches!(
            map_tuner_error(500, None, "boom"),
            Some(TunerError::Failed(_))
        ));
    }

    #[test]
    fn scan_status_and_signal() {
        let s = parse_lineup_status(r#"{"ScanInProgress":1,"Progress":42,"Found":7,"Source":"Antenna","SourceList":["Antenna","Cable"]}"#).unwrap();
        assert!(
            s.scanning
                && s.progress == Some(42)
                && s.found == Some(7)
                && s.sources == ["Antenna", "Cable"]
        );
        let s = parse_lineup_status(r#"{"ScanInProgress":0,"Source":"Cable"}"#).unwrap();
        assert!(!s.scanning && s.progress.is_none());
        assert_eq!(scan_source("antenna"), Some("Antenna"));
        assert_eq!(scan_source("satellite"), None);
        let st = parse_status(
            r#"[{"Resource":"tuner0","VctNumber":"7.1","VctName":"Seven","Frequency":177500000,"SignalStrengthPercent":92,"SignalQualityPercent":100,"SymbolQualityPercent":100,"NetworkRate":19392000,"TargetIP":"192.168.1.20"},
                {"Resource":"tuner1"},{"Resource":"mc"}]"#,
        )
        .unwrap();
        assert_eq!(st.len(), 2);
        assert!(
            st[0].in_use
                && st[0].signal_strength == Some(92)
                && st[0].target.as_deref() == Some("192.168.1.20")
        );
        assert!(!st[1].in_use);
    }

    #[test]
    fn transcode_param() {
        assert_eq!(
            with_transcode("http://h:5004/auto/v7.1", "mobile"),
            "http://h:5004/auto/v7.1?transcode=mobile"
        );
        assert_eq!(
            with_transcode("http://h/auto/v7.1?duration=5", "heavy"),
            "http://h/auto/v7.1?duration=5&transcode=heavy"
        );
    }
}
