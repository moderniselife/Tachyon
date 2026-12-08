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

pub fn parse_m3u(text: &str) -> Vec<M3uEntry> {
    let mut out = vec![];
    let mut pending: Option<M3uEntry> = None;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            let (attrs, name) = split_extinf(rest);
            let get = |k: &str| attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.trim().to_string()).filter(|v| !v.is_empty());
            pending = Some(M3uEntry {
                name: if name.is_empty() { get("tvg-name").unwrap_or_default() } else { name },
                url: String::new(),
                tvg_id: get("tvg-id"),
                tvg_name: get("tvg-name"),
                logo: get("tvg-logo").or_else(|| get("logo")),
                number: get("tvg-chno").or_else(|| get("channel-number")),
                group: get("group-title"),
            });
        } else if line.starts_with('#') {
            continue;
        } else if let Some(mut e) = pending.take() {
            e.url = line.to_string();
            if e.name.is_empty() {
                e.name = e.tvg_id.clone().unwrap_or_else(|| e.url.clone());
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
        assert_eq!(e[0], M3uEntry { name: "Sitcoms 24/7".into(), url: "http://t/channels/1/stream.m3u8".into(), tvg_id: Some("c1".into()), tvg_name: None, logo: Some("http://t/1.png".into()), number: Some("1".into()), group: Some("Tunarr".into()) });
        assert_eq!(e[1].name, "Movie, Channel");
        assert_eq!(e[1].group.as_deref(), Some("Movies, Classic"));
        assert_eq!(e[1].tvg_id.as_deref(), Some("c2"));
        assert_eq!(e[2].tvg_id, None);
        assert_eq!(e[2].name, "Bare");
    }
}
