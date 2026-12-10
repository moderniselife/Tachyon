//! M3U (`#EXTINF`) playlist parsing, as Tunarr and IPTV providers produce.

#[derive(Debug, Clone, PartialEq, Default)]
pub struct M3uEntry {
    pub name: String,
    pub url: String,
    pub tvg_id: Option<String>,
    pub tvg_name: Option<String>,
    pub logo: Option<String>,
    /// `tvg-chno` (or `channel-number`).
    pub number: Option<String>,
    pub group: Option<String>,
}

/// Splits `-1 key="v" key2="v, 2",Display Name` into attributes and the display name.
fn split_extinf(rest: &str) -> (Vec<(String, String)>, String) {
    let mut attrs = vec![];
    let b = rest.as_bytes();
    let mut i = 0;
    // duration
    while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b',' {
        i += 1;
    }
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            return (attrs, String::new());
        }
        if b[i] == b',' {
            return (attrs, rest[i + 1..].trim().to_string());
        }
        let ks = i;
        while i < b.len() && b[i] != b'=' && b[i] != b',' && !b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() || b[i] != b'=' {
            // a bare word: skip it
            continue;
        }
        let key = rest[ks..i].to_ascii_lowercase();
        i += 1;
        let val = if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
            let q = b[i];
            i += 1;
            let vs = i;
            while i < b.len() && b[i] != q {
                i += 1;
            }
            let v = rest[vs..i].to_string();
            i = (i + 1).min(b.len());
            v
        } else {
            let vs = i;
            while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b',' {
                i += 1;
            }
            rest[vs..i].to_string()
        };
        attrs.push((key, val));
    }
}

/// Request headers a playlist asks for, per channel.
pub type Headers = Vec<(String, String)>;

fn pct_encode(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for c in v.chars() {
        match c {
            '%' | '&' | '|' | '\r' | '\n' => out.push_str(&format!("%{:02X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn pct_decode(v: &str) -> String {
    let b = v.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(n) = u8::from_str_radix(&v[i + 1..i + 3], 16) {
                out.push(n);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `User-Agent` and `Referer` are the only names written in a canonical case; others are kept as given.
fn canon_header(name: &str) -> String {
    match name.trim().to_ascii_lowercase().as_str() {
        "user-agent" | "http-user-agent" => "User-Agent".into(),
        "referer" | "referrer" | "http-referer" | "http-referrer" => "Referer".into(),
        "cookie" | "http-cookie" => "Cookie".into(),
        _ => name.trim().to_string(),
    }
}

fn push_header(h: &mut Headers, name: &str, value: &str) {
    let (n, v) = (canon_header(name), value.trim().to_string());
    if n.is_empty() || v.is_empty() {
        return; // an empty value means "none"
    }
    h.retain(|(k, _)| !k.eq_ignore_ascii_case(&n));
    h.push((n, v));
}

/// The stored form of a channel URL: `url|Name=value&Name2=value2` (Kodi's), values percent-encoded.
pub fn join_stream_url(url: &str, headers: &Headers) -> String {
    if headers.is_empty() {
        return url.to_string();
    }
    format!(
        "{url}|{}",
        headers
            .iter()
            .map(|(k, v)| format!("{k}={}", pct_encode(v)))
            .collect::<Vec<_>>()
            .join("&")
    )
}

/// Splits a stored channel URL into the plain URL and the headers its Kodi `|` suffix carries.
pub fn split_stream_url(stored: &str) -> (String, Headers) {
    let Some((url, suffix)) = stored.split_once('|') else {
        return (stored.to_string(), vec![]);
    };
    if !suffix.contains('=') || !url.contains("://") {
        return (stored.to_string(), vec![]);
    }
    let mut h = vec![];
    for pair in suffix.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            push_header(&mut h, k, &pct_decode(v));
        }
    }
    (url.to_string(), h)
}

/// ffmpeg/ffprobe input options for the headers (`-user_agent`, `-referer`, `-headers` for the rest).
/// Only headers the playlist gave are passed.
pub fn ffmpeg_header_args(headers: &Headers) -> Vec<String> {
    let mut a = vec![];
    let mut other = String::new();
    for (k, v) in headers {
        match k.as_str() {
            "User-Agent" => a.extend(["-user_agent".to_string(), v.clone()]),
            "Referer" => a.extend(["-referer".to_string(), v.clone()]),
            _ => other.push_str(&format!("{k}: {v}\r\n")),
        }
    }
    if !other.is_empty() {
        a.extend(["-headers".to_string(), other]);
    }
    a
}

/// Puts input options before the `-i` of an ffmpeg argument list.
pub fn insert_input_args(args: &mut Vec<String>, extra: Vec<String>) {
    if extra.is_empty() {
        return;
    }
    let at = args.iter().position(|a| a == "-i").unwrap_or(0);
    args.splice(at..at, extra);
}

/// The guide URL named in the `#EXTM3U` header (`x-tvg-url`, `url-tvg`, `tvg-url`); the first of a comma list.
pub fn playlist_guide_url(text: &str) -> Option<String> {
    let first = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())?;
    let rest = first.strip_prefix("#EXTM3U")?;
    let (attrs, _) = split_extinf(&format!("-1 {rest}"));
    ["x-tvg-url", "url-tvg", "tvg-url"]
        .iter()
        .find_map(|k| attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone()))
        .and_then(|v| {
            v.split(',')
                .map(str::trim)
                .find(|u| u.starts_with("http://") || u.starts_with("https://"))
                .map(str::to_string)
        })
}

/// Per-entry options between `#EXTINF` and the URL: `#EXTVLCOPT:http-user-agent=..`,
/// `#EXTHTTP:{json}`, `#KODIPROP:inputstream.adaptive.*_headers=..`.
fn apply_option_line(line: &str, h: &mut Headers) {
    if let Some(o) = line.strip_prefix("#EXTVLCOPT:") {
        if let Some((k, v)) = o.split_once('=') {
            let k = k.trim().to_ascii_lowercase();
            if matches!(
                k.as_str(),
                "http-user-agent" | "http-referrer" | "http-referer" | "http-cookie"
            ) {
                push_header(h, &k, v);
            }
        }
    } else if let Some(j) = line.strip_prefix("#EXTHTTP:") {
        if let Ok(serde_json::Value::Object(m)) = serde_json::from_str(j.trim()) {
            for (k, v) in m {
                if let Some(v) = v.as_str() {
                    push_header(h, &k, v);
                }
            }
        }
    } else if let Some(o) = line.strip_prefix("#KODIPROP:") {
        if let Some((k, v)) = o.split_once('=') {
            if k.trim().to_ascii_lowercase().ends_with("_headers") {
                for pair in v.split('&') {
                    if let Some((n, val)) = pair.split_once('=') {
                        push_header(h, n, &pct_decode(val));
                    }
                }
            }
        }
    }
}

pub fn parse_m3u(text: &str) -> Vec<M3uEntry> {
    let mut out = vec![];
    let mut pending: Option<(M3uEntry, Headers)> = None;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let (attrs, name) = split_extinf(rest);
            let get = |k: &str| {
                attrs
                    .iter()
                    .find(|(a, _)| a == k)
                    .map(|(_, v)| v.trim().to_string())
                    .filter(|v| !v.is_empty())
            };
            pending = Some((
                M3uEntry {
                    name: if name.is_empty() {
                        get("tvg-name").unwrap_or_default()
                    } else {
                        name
                    },
                    url: String::new(),
                    tvg_id: get("tvg-id").or_else(|| get("channel-id")),
                    tvg_name: get("tvg-name"),
                    logo: get("tvg-logo").or_else(|| get("logo")),
                    number: get("tvg-chno").or_else(|| get("channel-number")),
                    group: get("group-title"),
                },
                vec![],
            ));
        } else if line.starts_with('#') {
            if let Some((_, h)) = pending.as_mut() {
                apply_option_line(line, h);
            }
        } else if let Some((mut e, mut h)) = pending.take() {
            // Kodi style `url|User-Agent=..&Referer=..` on the URL line itself
            let (url, inline) = split_stream_url(line);
            for (k, v) in inline {
                push_header(&mut h, &k, &v);
            }
            e.url = join_stream_url(&url, &h);
            if e.name.is_empty() {
                e.name = e.tvg_id.clone().unwrap_or_else(|| url.clone());
            }
            out.push(e);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tunarr_style_playlist() {
        let m3u = "#EXTM3U\r\n#EXTINF:-1 tvg-id=\"c1\" tvg-chno=\"1\" tvg-logo=\"http://t/1.png\" group-title=\"Tunarr\",Sitcoms 24/7\r\nhttp://t/channels/1/stream.m3u8\r\n#EXTVLCOPT:foo\r\n#EXTINF:-1 tvg-id='c2' group-title=\"Movies, Classic\",Movie, Channel\nhttp://t/channels/2/stream.m3u8\n#EXTINF:-1,Bare\nhttp://t/3\n#EXTINF:-1,Orphan without url\n";
        let e = parse_m3u(m3u);
        assert_eq!(e.len(), 3);
        assert_eq!(
            e[0],
            M3uEntry {
                name: "Sitcoms 24/7".into(),
                url: "http://t/channels/1/stream.m3u8".into(),
                tvg_id: Some("c1".into()),
                tvg_name: None,
                logo: Some("http://t/1.png".into()),
                number: Some("1".into()),
                group: Some("Tunarr".into())
            }
        );
        assert_eq!(e[1].name, "Movie, Channel");
        assert_eq!(e[1].group.as_deref(), Some("Movies, Classic"));
        assert_eq!(e[1].tvg_id.as_deref(), Some("c2"));
        assert_eq!(e[2].tvg_id, None);
        assert_eq!(e[2].name, "Bare");
    }

    const MJH: &str = "#EXTM3U x-tvg-url=\"https://i.mjh.nz/au/Sydney/epg.xml.gz, https://other/epg.xml\"\n#EXTINF:-1 channel-id=\"mjh-10-nsw\" tvg-id=\"mjh-10-nsw\" tvg-logo=\"https://l/10.png\" tvg-chno=\"10\" group-title=\"Sydney\" , 10\n#EXTVLCOPT:http-user-agent=otg/1.5.1 (AppleTv Apple TV 4; tvOS16.0; appletv.client) libcurl/7.58.0\n#EXTVLCOPT:http-referrer=\nhttps://i.mjh.nz/.r/10-nsw.m3u8\n#EXTINF:-1 tvg-id=\"k\",Kodi\nhttp://h/k.m3u8|User-Agent=Foo%26Bar&Referer=http%3A//r/\n#EXTINF:-1,Json\n#EXTHTTP:{\"User-Agent\":\"UA\",\"Referer\":\"http://ref/\",\"Cookie\":\"a=b\"}\nhttp://h/j.m3u8\n#EXTINF:-1,Prop\n#KODIPROP:inputstream.adaptive.stream_headers=User-Agent=PropUA\nhttp://h/p.m3u8\n";

    #[test]
    fn honours_per_entry_options() {
        let e = parse_m3u(MJH);
        assert_eq!(e.len(), 4);
        assert_eq!(e[0].tvg_id.as_deref(), Some("mjh-10-nsw"));
        let (url, h) = split_stream_url(&e[0].url);
        assert_eq!(url, "https://i.mjh.nz/.r/10-nsw.m3u8");
        assert_eq!(
            h,
            vec![(
                "User-Agent".to_string(),
                "otg/1.5.1 (AppleTv Apple TV 4; tvOS16.0; appletv.client) libcurl/7.58.0"
                    .to_string()
            )],
            "empty referrer means none"
        );
        let (url, h) = split_stream_url(&e[1].url);
        assert_eq!(url, "http://h/k.m3u8");
        assert_eq!(
            h,
            vec![
                ("User-Agent".into(), "Foo&Bar".into()),
                ("Referer".into(), "http://r/".into())
            ]
        );
        let (_, h) = split_stream_url(&e[2].url);
        assert_eq!(h.len(), 3);
        assert!(h.contains(&("Cookie".into(), "a=b".into())));
        assert_eq!(
            split_stream_url(&e[3].url).1,
            vec![("User-Agent".to_string(), "PropUA".to_string())]
        );
    }

    #[test]
    fn stored_form_round_trips_and_plain_urls_are_untouched() {
        let h = vec![
            ("User-Agent".to_string(), "a&b|c%d".to_string()),
            ("Referer".to_string(), "http://x/".to_string()),
        ];
        let stored = join_stream_url("http://h/s.m3u8?a=1", &h);
        assert_eq!(
            split_stream_url(&stored),
            ("http://h/s.m3u8?a=1".to_string(), h)
        );
        assert_eq!(join_stream_url("http://h/x", &vec![]), "http://h/x");
        assert_eq!(split_stream_url("http://h/x?a=b|c").1.len(), 0);
    }

    #[test]
    fn ffmpeg_gets_only_the_given_headers() {
        let h = vec![
            ("User-Agent".to_string(), "UA".to_string()),
            ("Cookie".to_string(), "a=b".to_string()),
        ];
        assert_eq!(
            ffmpeg_header_args(&h),
            ["-user_agent", "UA", "-headers", "Cookie: a=b\r\n"]
        );
        assert!(ffmpeg_header_args(&vec![]).is_empty());
        let mut args: Vec<String> = ["-y", "-i", "u", "out"].map(String::from).to_vec();
        insert_input_args(&mut args, ffmpeg_header_args(&h[..1].to_vec()));
        assert_eq!(args, ["-y", "-user_agent", "UA", "-i", "u", "out"]);
    }

    #[test]
    fn guide_url_from_the_header() {
        assert_eq!(
            playlist_guide_url(MJH).as_deref(),
            Some("https://i.mjh.nz/au/Sydney/epg.xml.gz")
        );
        assert_eq!(playlist_guide_url("#EXTM3U\n#EXTINF:-1,x\nhttp://a"), None);
        assert_eq!(
            playlist_guide_url("#EXTM3U url-tvg=\"http://g/e.xml\"").as_deref(),
            Some("http://g/e.xml")
        );
    }
}
