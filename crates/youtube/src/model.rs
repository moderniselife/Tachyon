//! What yt-dlp's JSON becomes: list entries (feeds, search, channels) and a video with the streams
//! chosen for playing it.

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub channel: Option<String>,
    #[serde(rename = "channelId")]
    pub channel_id: Option<String>,
    /// Seconds; none for live streams and some feed entries.
    pub duration: Option<f64>,
    pub thumbnail: String,
    #[serde(rename = "viewCount")]
    pub view_count: Option<i64>,
    /// Unix seconds, when YouTube gives it.
    pub timestamp: Option<i64>,
    pub live: bool,
    pub upcoming: bool,
    pub short: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ChannelInfo {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
    pub banner: Option<String>,
    pub subscribers: Option<i64>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Listing {
    pub title: Option<String>,
    pub channel: Option<ChannelInfo>,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Chapter {
    pub start: f64,
    pub end: f64,
    pub title: String,
}

/// One stream address with the headers YouTube expects on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub size: Option<u64>,
    pub height: Option<i64>,
    pub vcodec: Option<String>,
    pub acodec: Option<String>,
    pub protocol: String,
}

impl Stream {
    pub fn is_hls(&self) -> bool {
        self.protocol.starts_with("m3u8")
    }
    pub fn h264(&self) -> bool {
        self.vcodec
            .as_deref()
            .is_some_and(|c| c.starts_with("avc1") || c.starts_with("h264"))
    }
    pub fn aac(&self) -> bool {
        self.acodec
            .as_deref()
            .is_some_and(|c| c.starts_with("mp4a") || c.starts_with("aac"))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Streams {
    /// Picture and sound as separate files (YouTube's usual 720p and up).
    Split { video: Stream, audio: Stream },
    /// One file or one HLS playlist with both.
    Muxed(Stream),
}

#[derive(Debug, Clone, Serialize)]
pub struct Video {
    pub id: String,
    pub title: String,
    pub channel: Option<String>,
    #[serde(rename = "channelId")]
    pub channel_id: Option<String>,
    pub duration: Option<f64>,
    pub description: Option<String>,
    pub thumbnail: String,
    #[serde(rename = "viewCount")]
    pub view_count: Option<i64>,
    #[serde(rename = "likeCount")]
    pub like_count: Option<i64>,
    /// `2024-05-01`.
    #[serde(rename = "uploadDate")]
    pub upload_date: Option<String>,
    pub live: bool,
    pub chapters: Vec<Chapter>,
    /// Picture height that will be played.
    pub height: Option<i64>,
    #[serde(skip)]
    pub streams: Option<Streams>,
}

pub fn valid_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A channel id (`UC…`) or handle (`@name`).
/// A playlist id: letters, digits, `-` and `_`, 10 to 64 long.
pub fn valid_playlist_id(id: &str) -> bool {
    (10..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn valid_channel(id: &str) -> bool {
    let ok = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    (id.starts_with("UC") && id.len() == 24 && ok(id))
        || (id.starts_with('@') && id.len() <= 100 && ok(&id[1..]))
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(Value::as_str)
        .map(str::to_string)
        .filter(|s| !s.is_empty())
}

fn i(v: &Value, k: &str) -> Option<i64> {
    v.get(k)
        .and_then(|x| x.as_i64().or_else(|| x.as_f64().map(|f| f as i64)))
}

/// The best 16:9 thumbnail in a yt-dlp `thumbnails` list (the 4:3 ones carry black bars).
pub fn pick_thumbnail(v: &Value, video_id: Option<&str>) -> Option<String> {
    let mut best: Option<(i64, String)> = None;
    if let Some(list) = v.get("thumbnails").and_then(Value::as_array) {
        for t in list {
            let Some(url) = s(t, "url") else { continue };
            let (w, h) = (i(t, "width").unwrap_or(0), i(t, "height").unwrap_or(0));
            let wide = h > 0 && (w as f64 / h as f64) > 1.6;
            let score = if wide { w } else { w / 3 };
            if best.as_ref().is_none_or(|(b, _)| score > *b) {
                best = Some((score, url));
            }
        }
    }
    best.map(|(_, u)| u)
        .or_else(|| s(v, "thumbnail"))
        .or_else(|| video_id.map(|id| format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg")))
}

/// A feed or search entry; none for things that aren't videos (channel or playlist rows).
pub fn entry(v: &Value) -> Option<Entry> {
    let id = s(v, "id")?;
    if !valid_video_id(&id) {
        return None;
    }
    let url = s(v, "url").unwrap_or_default();
    let live_status = s(v, "live_status").unwrap_or_default();
    Some(Entry {
        title: s(v, "title").unwrap_or_else(|| "Untitled".into()),
        channel: s(v, "channel").or_else(|| s(v, "uploader")),
        channel_id: s(v, "channel_id"),
        duration: v
            .get("duration")
            .and_then(Value::as_f64)
            .filter(|d| *d > 0.0),
        thumbnail: pick_thumbnail(v, Some(&id))?,
        view_count: i(v, "view_count"),
        timestamp: i(v, "timestamp").or_else(|| i(v, "release_timestamp")),
        live: live_status == "is_live",
        upcoming: live_status == "is_upcoming",
        short: url.contains("/shorts/"),
        id,
    })
}

/// A flat playlist (feed, search, channel tab) from `yt-dlp -J --flat-playlist`.
pub fn listing(v: &Value, channel_page: bool) -> Listing {
    let entries = v
        .get("entries")
        .and_then(Value::as_array)
        .map(|e| e.iter().filter_map(entry).collect())
        .unwrap_or_default();
    let channel = channel_page
        .then(|| {
            let id = s(v, "channel_id")?;
            let mut avatar = None;
            let mut banner = None;
            if let Some(list) = v.get("thumbnails").and_then(Value::as_array) {
                for t in list {
                    let tid = s(t, "id").unwrap_or_default();
                    if tid == "avatar_uncropped" {
                        avatar = s(t, "url");
                    } else if tid == "banner_uncropped" {
                        banner = s(t, "url");
                    }
                }
            }
            Some(ChannelInfo {
                name: s(v, "channel")
                    .or_else(|| s(v, "uploader"))
                    .unwrap_or_else(|| id.clone()),
                id,
                avatar,
                banner,
                subscribers: i(v, "channel_follower_count"),
                description: s(v, "description"),
            })
        })
        .flatten();
    Listing {
        title: s(v, "title"),
        channel,
        entries,
    }
}

fn stream(f: &Value) -> Option<Stream> {
    let url = s(f, "url")?;
    let headers = f
        .get("http_headers")
        .and_then(Value::as_object)
        .map(|h| {
            h.iter()
                .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string())))
                .collect()
        })
        .unwrap_or_default();
    let codec = |k: &str| s(f, k).filter(|c| c != "none");
    // googlevideo addresses carry the length; yt-dlp's filesize is sometimes missing
    let clen = url
        .split(['?', '&'])
        .find_map(|p| p.strip_prefix("clen="))
        .and_then(|n| n.parse::<u64>().ok());
    Some(Stream {
        size: clen.or_else(|| f.get("filesize").and_then(Value::as_u64)),
        height: i(f, "height"),
        vcodec: codec("vcodec"),
        acodec: codec("acodec"),
        protocol: s(f, "protocol").unwrap_or_else(|| "https".into()),
        headers,
        url,
    })
}

/// A video from `yt-dlp -J -f …`, with the streams yt-dlp picked.
pub fn video(v: &Value) -> Option<Video> {
    let id = s(v, "id")?;
    let streams = match v.get("requested_formats").and_then(Value::as_array) {
        Some(r) if r.len() == 2 => {
            let (a, b) = (stream(&r[0])?, stream(&r[1])?);
            let (video, audio) = if a.vcodec.is_some() { (a, b) } else { (b, a) };
            Some(Streams::Split { video, audio })
        }
        _ => stream(v).map(Streams::Muxed),
    };
    let height = match &streams {
        Some(Streams::Split { video, .. }) => video.height,
        Some(Streams::Muxed(m)) => m.height,
        None => None,
    };
    let chapters = v
        .get("chapters")
        .and_then(Value::as_array)
        .map(|c| {
            c.iter()
                .filter_map(|c| {
                    Some(Chapter {
                        start: c.get("start_time")?.as_f64()?,
                        end: c.get("end_time")?.as_f64()?,
                        title: s(c, "title").unwrap_or_default(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let upload_date = s(v, "upload_date")
        .filter(|d| d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit()))
        .map(|d| format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..]));
    Some(Video {
        title: s(v, "title").unwrap_or_else(|| "Untitled".into()),
        channel: s(v, "channel").or_else(|| s(v, "uploader")),
        channel_id: s(v, "channel_id"),
        duration: v
            .get("duration")
            .and_then(Value::as_f64)
            .filter(|d| *d > 0.0),
        description: s(v, "description"),
        thumbnail: pick_thumbnail(v, Some(&id)).unwrap_or_default(),
        view_count: i(v, "view_count"),
        like_count: i(v, "like_count"),
        upload_date,
        live: v.get("is_live").and_then(Value::as_bool).unwrap_or(false),
        chapters,
        height,
        streams,
        id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ids() {
        assert!(valid_video_id("aqz-KE-bpKQ"));
        assert!(!valid_video_id("aqz-KE-bpK"));
        assert!(!valid_video_id("aqz-KE-bp/Q"));
        assert!(valid_channel("UCSJ4gkVC6NrvII8umztf0Ow"));
        assert!(valid_channel("@LinusTechTips"));
        assert!(!valid_channel("@bad/../x"));
        assert!(!valid_channel("UCshort"));
    }

    #[test]
    fn entries_pick_wide_thumbnails_and_skip_non_videos() {
        let v = json!({"entries": [
            {"id": "aqz-KE-bpKQ", "title": "Bunny", "channel": "Blender", "duration": 635.0, "view_count": 9,
             "url": "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
             "thumbnails": [{"url": "https://i.ytimg.com/vi/aqz-KE-bpKQ/hqdefault.jpg?sqp=abc", "width": 480, "height": 360},
                            {"url": "https://i.ytimg.com/vi/aqz-KE-bpKQ/hq720.jpg?sqp=xyz", "width": 1280, "height": 720}]},
            {"id": "UCSJ4gkVC6NrvII8umztf0Ow", "title": "a channel"},
            {"id": "abcdefghijk", "title": "Short", "url": "https://www.youtube.com/shorts/abcdefghijk", "live_status": "is_live"}
        ]});
        let l = listing(&v, false);
        assert_eq!(l.entries.len(), 2);
        assert_eq!(
            l.entries[0].thumbnail,
            "https://i.ytimg.com/vi/aqz-KE-bpKQ/hq720.jpg?sqp=xyz"
        );
        assert_eq!(l.entries[0].duration, Some(635.0));
        assert!(l.entries[1].short && l.entries[1].live);
        assert_eq!(
            l.entries[1].thumbnail,
            "https://i.ytimg.com/vi/abcdefghijk/mqdefault.jpg"
        );
    }

    #[test]
    fn video_with_split_streams() {
        let v = json!({
            "id": "aqz-KE-bpKQ", "title": "Bunny", "duration": 635, "upload_date": "20140110", "is_live": false,
            "chapters": [{"start_time": 0.0, "end_time": 10.0, "title": "Intro"}],
            "requested_formats": [
                {"url": "https://rr1.googlevideo.com/videoplayback?itag=299&clen=282209171&x=1", "vcodec": "avc1.64002A", "acodec": "none",
                 "height": 1080, "protocol": "https", "http_headers": {"User-Agent": "UA"}},
                {"url": "https://rr1.googlevideo.com/videoplayback?itag=140&clen=10", "vcodec": "none", "acodec": "mp4a.40.2", "protocol": "https", "filesize": 99}
            ]
        });
        let got = video(&v).unwrap();
        assert_eq!(got.upload_date.as_deref(), Some("2014-01-10"));
        assert_eq!(got.height, Some(1080));
        assert_eq!(got.chapters.len(), 1);
        match got.streams.unwrap() {
            Streams::Split { video, audio } => {
                assert_eq!(video.size, Some(282209171));
                assert!(video.h264() && audio.aac());
                assert_eq!(audio.size, Some(10));
                assert_eq!(
                    video.headers,
                    vec![("User-Agent".to_string(), "UA".to_string())]
                );
            }
            s => panic!("{s:?}"),
        }
    }

    #[test]
    fn live_video_is_one_hls_stream() {
        let v = json!({"id": "aqz-KE-bpKQ", "title": "Live", "is_live": true,
                       "url": "https://manifest.googlevideo.com/x.m3u8", "protocol": "m3u8_native",
                       "vcodec": "avc1.4d401f", "acodec": "mp4a.40.2", "height": 720});
        let got = video(&v).unwrap();
        assert!(got.live);
        match got.streams.unwrap() {
            Streams::Muxed(m) => assert!(m.is_hls() && m.h264() && m.aac()),
            s => panic!("{s:?}"),
        }
    }
}
