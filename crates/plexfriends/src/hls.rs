//! HLS playlists from a friend's transcoder, rewritten so every URL points at Tachyon's own proxy:
//! the friend's address and token never reach the player.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum HlsError {
    #[error("the playlist points at another host: {0}")]
    ForeignHost(String),
    #[error("bad playlist address: {0}")]
    BadAddress(String),
}

/// The path-and-query on the friend's server a proxied URL stands for, packed into one URL segment.
pub fn encode_target(path_and_query: &str) -> String {
    URL_SAFE_NO_PAD.encode(path_and_query.as_bytes())
}

pub fn decode_target(enc: &str) -> Option<String> {
    let bytes = URL_SAFE_NO_PAD.decode(enc).ok()?;
    let s = String::from_utf8(bytes).ok()?;
    s.starts_with('/').then_some(s)
}

/// Removes the token from a query string (a friend's playlist may repeat it in its URLs).
pub fn strip_token(path_and_query: &str) -> String {
    match path_and_query.split_once('?') {
        None => path_and_query.to_owned(),
        Some((path, q)) => {
            let kept: Vec<&str> = q
                .split('&')
                .filter(|kv| {
                    !kv.is_empty() && !kv.to_ascii_lowercase().starts_with("x-plex-token=")
                })
                .collect();
            if kept.is_empty() {
                path.to_owned()
            } else {
                format!("{path}?{}", kept.join("&"))
            }
        }
    }
}

/// Resolves `reference` (as written in a playlist fetched from `playlist_path`) to a path-and-query
/// on the server at `base` (`https://host:port`).
pub fn resolve(base: &str, playlist_path: &str, reference: &str) -> Result<String, HlsError> {
    let reference = reference.trim();
    let target = if let Some(rest) = reference
        .strip_prefix("https://")
        .or_else(|| reference.strip_prefix("http://"))
    {
        let base_host = base.split_once("://").map(|x| x.1).unwrap_or(base);
        let (host, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        if !host.eq_ignore_ascii_case(base_host) {
            return Err(HlsError::ForeignHost(host.to_owned()));
        }
        path.to_owned()
    } else if reference.starts_with('/') {
        reference.to_owned()
    } else if reference.is_empty() {
        return Err(HlsError::BadAddress(reference.to_owned()));
    } else {
        let dir_path = playlist_path.split('?').next().unwrap_or("");
        let dir = &dir_path[..dir_path.rfind('/').map(|i| i + 1).unwrap_or(0)];
        let (ref_path, ref_q) = match reference.split_once('?') {
            Some((p, q)) => (p, Some(q)),
            None => (reference, None),
        };
        let mut parts: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
        for seg in ref_path.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    parts.pop();
                }
                s => parts.push(s),
            }
        }
        let mut p = format!("/{}", parts.join("/"));
        if let Some(q) = ref_q {
            p.push('?');
            p.push_str(q);
        }
        p
    };
    Ok(strip_token(&target))
}

fn proxied(prefix: &str, session: &str, target: &str) -> String {
    format!(
        "{}/{}/{}",
        prefix.trim_end_matches('/'),
        session,
        encode_target(target)
    )
}

/// Rewrites a playlist fetched from `playlist_path` on the server at `base`. `prefix` is where
/// Tachyon serves the proxy (`/api/v1/plex-remote/hls`).
pub fn rewrite_playlist(
    body: &str,
    base: &str,
    playlist_path: &str,
    prefix: &str,
    session: &str,
) -> Result<String, HlsError> {
    let mut out = String::with_capacity(body.len() + 256);
    for line in body.lines() {
        let t = line.trim_end();
        if t.is_empty() {
            out.push('\n');
        } else if let Some(tag) = t.strip_prefix('#') {
            if tag.contains("URI=\"") {
                out.push_str(&rewrite_tag(t, base, playlist_path, prefix, session)?);
            } else {
                out.push_str(t);
            }
            out.push('\n');
        } else {
            let target = resolve(base, playlist_path, t)?;
            out.push_str(&proxied(prefix, session, &target));
            out.push('\n');
        }
    }
    Ok(out)
}

fn rewrite_tag(
    line: &str,
    base: &str,
    playlist_path: &str,
    prefix: &str,
    session: &str,
) -> Result<String, HlsError> {
    let mut out = String::new();
    let mut rest = line;
    while let Some(i) = rest.find("URI=\"") {
        let (head, tail) = rest.split_at(i + 5);
        out.push_str(head);
        let Some(end) = tail.find('"') else {
            out.push_str(tail);
            return Ok(out);
        };
        let target = resolve(base, playlist_path, &tail[..end])?;
        out.push_str(&proxied(prefix, session, &target));
        rest = &tail[end..];
    }
    out.push_str(rest);
    Ok(out)
}

pub fn is_playlist(path_and_query: &str, content_type: Option<&str>) -> bool {
    let path = path_and_query.split('?').next().unwrap_or("");
    path.ends_with(".m3u8") || content_type.is_some_and(|c| c.contains("mpegurl"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "https://1-2-3-4.abc.plex.direct:32400";
    const PFX: &str = "/api/v1/plex-remote/hls";

    fn dec(line: &str) -> String {
        decode_target(line.rsplit('/').next().unwrap()).unwrap()
    }

    #[test]
    fn master_and_media_playlists_point_at_the_proxy_and_lose_the_token() {
        let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=2000000,RESOLUTION=1280x720\nsession/abc/base/index.m3u8?X-Plex-Token=SECRET&x=1\n";
        let out = rewrite_playlist(
            master,
            BASE,
            "/video/:/transcode/universal/start.m3u8?path=%2Flibrary%2Fmetadata%2F5",
            PFX,
            "s1",
        )
        .unwrap();
        assert!(!out.contains("SECRET") && !out.contains("plex.direct"));
        let l = out.lines().nth(2).unwrap();
        assert!(l.starts_with("/api/v1/plex-remote/hls/s1/"));
        assert_eq!(
            dec(l),
            "/video/:/transcode/universal/session/abc/base/index.m3u8?x=1"
        );

        let media = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:4.0,\n00000.ts\n#EXTINF:4.0,\nhttps://1-2-3-4.abc.plex.direct:32400/video/:/transcode/universal/session/abc/base/00001.ts?X-Plex-Token=SECRET\n#EXT-X-ENDLIST\n";
        let out = rewrite_playlist(
            media,
            BASE,
            "/video/:/transcode/universal/session/abc/base/index.m3u8",
            PFX,
            "s1",
        )
        .unwrap();
        assert!(!out.contains("SECRET"));
        let lines: Vec<&str> = out.lines().collect();
        assert!(lines[2].starts_with("#EXT-X-MAP:URI=\"/api/v1/plex-remote/hls/s1/"));
        assert_eq!(
            dec(lines[2].trim_end_matches('"')),
            "/video/:/transcode/universal/session/abc/base/init.mp4"
        );
        assert_eq!(
            dec(lines[4]),
            "/video/:/transcode/universal/session/abc/base/00000.ts"
        );
        assert_eq!(
            dec(lines[6]),
            "/video/:/transcode/universal/session/abc/base/00001.ts"
        );
        assert_eq!(lines[7], "#EXT-X-ENDLIST");
    }

    #[test]
    fn dot_dot_and_absolute_paths_resolve() {
        assert_eq!(
            resolve(BASE, "/a/b/c.m3u8", "../d/e.ts").unwrap(),
            "/a/d/e.ts"
        );
        assert_eq!(
            resolve(BASE, "/a/b/c.m3u8", "/x/y.ts?z=1&X-Plex-Token=t").unwrap(),
            "/x/y.ts?z=1"
        );
    }

    #[test]
    fn another_host_is_refused() {
        let e = resolve(BASE, "/a.m3u8", "https://evil.example/seg.ts").unwrap_err();
        assert_eq!(e, HlsError::ForeignHost("evil.example".into()));
        assert!(rewrite_playlist(
            "#EXTM3U\nhttp://evil.example/x.ts\n",
            BASE,
            "/a.m3u8",
            PFX,
            "s"
        )
        .is_err());
    }

    #[test]
    fn targets_round_trip_and_must_be_paths() {
        let t = "/video/:/transcode/universal/session/x/base/0.ts?a=b&c=d";
        assert_eq!(decode_target(&encode_target(t)).as_deref(), Some(t));
        assert_eq!(decode_target(&URL_SAFE_NO_PAD.encode("http://evil/")), None);
        assert_eq!(decode_target("!!!"), None);
    }
}
