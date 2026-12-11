//! Live channels passed through as the channel sends them: Tachyon serves the provider's own HLS
//! playlists, with every address in them pointing back at itself, and the player does the rest.
//!
//! FAST channels (Pluto TV and the like) stitch adverts in with a separate audio playlist and a
//! timestamp reset at every break. Repackaging that with ffmpeg lost the audio at the first break
//! and left it a minute behind the picture from then on (the picture froze); players handle it
//! natively, as VLC and Kodi do. Passing it through also lets the player choose between the
//! channel's audio languages, with the server's language marked as the default.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use reqwest::Url;

/// Addresses remembered per session: a playlist refresh names new segments every few seconds,
/// so old ones are forgotten (players only ask for what the current playlist lists).
const KEEP: usize = 4000;

#[derive(Default)]
struct Names {
    by_url: HashMap<String, u64>,
    urls: HashMap<u64, String>,
    order: VecDeque<u64>,
    next: u64,
}

/// One session's pass-through: the channel's playlist and every address handed out since.
pub struct Proxy {
    pub master: String,
    /// Request headers the playlist asks for (user agent, referer).
    pub headers: Vec<(String, String)>,
    /// The server's audio languages (ISO 639-1), first wanted first.
    pub langs: Vec<String>,
    names: Mutex<Names>,
}

impl Proxy {
    pub fn new(master: String, headers: Vec<(String, String)>, langs: Vec<String>) -> Self {
        Self {
            master,
            headers,
            langs,
            names: Mutex::new(Names::default()),
        }
    }

    /// The local file name standing in for `url` (`p_12.ts`); the same name every time.
    pub fn name_for(&self, url: &str) -> String {
        let mut n = self.names.lock().unwrap();
        let id = match n.by_url.get(url) {
            Some(id) => *id,
            None => {
                let id = n.next;
                n.next += 1;
                n.by_url.insert(url.to_string(), id);
                n.urls.insert(id, url.to_string());
                n.order.push_back(id);
                while n.order.len() > KEEP {
                    if let Some(old) = n.order.pop_front() {
                        if let Some(u) = n.urls.remove(&old) {
                            n.by_url.remove(&u);
                        }
                    }
                }
                id
            }
        };
        format!("p_{id}.{}", extension(url))
    }

    /// The address behind a name handed out by `name_for`.
    pub fn url_for(&self, name: &str) -> Option<String> {
        let id: u64 = name.strip_prefix("p_")?.split('.').next()?.parse().ok()?;
        self.names.lock().unwrap().urls.get(&id).cloned()
    }

    /// A playlist with every address in it (segments, variants, keys, audio and subtitle
    /// playlists, init segments) resolved against `base` and replaced by a local name, and the
    /// audio in the server's language made the default.
    pub fn rewrite(&self, body: &str, base: &Url) -> String {
        let mut out = String::with_capacity(body.len());
        let body = prefer_audio(body, &self.langs);
        for line in body.lines() {
            let t = line.trim();
            if t.is_empty() {
                out.push('\n');
                continue;
            }
            if t.starts_with('#') {
                out.push_str(&self.rewrite_uri_attr(t, base));
            } else {
                match base.join(t) {
                    Ok(u) => out.push_str(&self.name_for(u.as_str())),
                    Err(_) => out.push_str(t),
                }
            }
            out.push('\n');
        }
        out
    }

    fn rewrite_uri_attr(&self, line: &str, base: &Url) -> String {
        let Some(i) = line.find("URI=\"") else {
            return line.to_string();
        };
        let start = i + 5;
        let Some(len) = line[start..].find('"') else {
            return line.to_string();
        };
        let uri = &line[start..start + len];
        // data: keys and the like stay as they are
        let Ok(u) = base.join(uri) else {
            return line.to_string();
        };
        if !matches!(u.scheme(), "http" | "https") {
            return line.to_string();
        }
        format!(
            "{}{}{}",
            &line[..start],
            self.name_for(u.as_str()),
            &line[start + len..]
        )
    }
}

/// A short extension for a local name, from the address's path (`ts`, `m3u8`, `key`, ...).
fn extension(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or("");
    let last = path.rsplit('/').next().unwrap_or("");
    match last.rsplit_once('.') {
        Some((_, e))
            if (1..=5).contains(&e.len()) && e.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            e.to_ascii_lowercase()
        }
        _ => "bin".into(),
    }
}

/// Whether a name is one `name_for` hands out.
pub fn is_proxy_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("p_") else {
        return false;
    };
    let Some((id, ext)) = rest.split_once('.') else {
        return false;
    };
    !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_digit())
        && (1..=5).contains(&ext.len())
        && ext.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Whether a channel's playlist is one ffmpeg repackages badly: separate audio playlists, or
/// ad breaks marked as discontinuities. `media` is its first variant's playlist, when fetched.
pub fn wants_pass_through(master: &str, media: Option<&str>) -> bool {
    let demuxed_audio = master
        .lines()
        .any(|l| l.starts_with("#EXT-X-MEDIA:") && l.contains("TYPE=AUDIO") && l.contains("URI="));
    let breaks = master.contains("#EXT-X-DISCONTINUITY")
        || media.is_some_and(|m| m.contains("#EXT-X-DISCONTINUITY"));
    (demuxed_audio || breaks) && codecs_playable(master)
}

/// Every codec the playlist declares is one every player handles (H.264 and AAC); a playlist
/// that declares none is taken to be those.
fn codecs_playable(master: &str) -> bool {
    master
        .lines()
        .filter(|l| l.starts_with("#EXT-X-STREAM-INF:"))
        .filter_map(|l| attr(l, "CODECS"))
        .all(|c| {
            c.split(',')
                .map(str::trim)
                .all(|c| c.starts_with("avc1") || c.starts_with("mp4a"))
        })
}

/// The first variant a master playlist lists, resolved against `base`.
pub fn first_variant(master: &str, base: &Url) -> Option<Url> {
    let mut after_inf = false;
    for l in master.lines().map(str::trim) {
        if l.starts_with("#EXT-X-STREAM-INF:") {
            after_inf = true;
        } else if after_inf && !l.is_empty() && !l.starts_with('#') {
            return base.join(l).ok();
        }
    }
    None
}

fn attr<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let i = line.find(&format!("{key}=\""))? + key.len() + 2;
    let len = line[i..].find('"')?;
    Some(&line[i..i + len])
}

/// Three-letter names the common languages go by in playlists.
fn matches_lang(tag: &str, want: &str) -> bool {
    let tag = tag.trim().to_ascii_lowercase();
    let base = tag.split(['-', '_']).next().unwrap_or("");
    if base == want {
        return true;
    }
    let three: &[&str] = match want {
        "en" => &["eng"],
        "es" => &["spa"],
        "pt" => &["por"],
        "fr" => &["fre", "fra"],
        "de" => &["ger", "deu"],
        "it" => &["ita"],
        "nl" => &["dut", "nld"],
        "ja" => &["jpn"],
        "zh" => &["chi", "zho"],
        _ => &[],
    };
    three.contains(&base)
}

/// Makes the first audio rendition in a wanted language the default one (and no other), when
/// there is one; a playlist without one is left alone.
pub fn prefer_audio(master: &str, langs: &[String]) -> String {
    let audio: Vec<(usize, Option<&str>)> = master
        .lines()
        .enumerate()
        .filter(|(_, l)| l.starts_with("#EXT-X-MEDIA:") && l.contains("TYPE=AUDIO"))
        .map(|(i, l)| (i, attr(l, "LANGUAGE")))
        .collect();
    let Some(pick) = langs.iter().find_map(|w| {
        audio
            .iter()
            .find(|(_, l)| l.is_some_and(|l| matches_lang(l, w)))
            .map(|(i, _)| *i)
    }) else {
        return master.to_string();
    };
    let set_default = |l: &str, on: bool| -> String {
        let v = if on { "YES" } else { "NO" };
        let l = if l.contains("DEFAULT=") {
            l.replace("DEFAULT=YES", &format!("DEFAULT={v}"))
                .replace("DEFAULT=NO", &format!("DEFAULT={v}"))
        } else {
            format!("{l},DEFAULT={v}")
        };
        if on && !l.contains("AUTOSELECT=") {
            format!("{l},AUTOSELECT=YES")
        } else {
            l
        }
    };
    master
        .lines()
        .enumerate()
        .map(|(i, l)| match audio.iter().find(|(j, _)| *j == i) {
            Some(_) => set_default(l, i == pick),
            None => l.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The content type a fetched file is served with.
pub fn content_type(name: &str, upstream: Option<&str>) -> &'static str {
    match name.rsplit('.').next().unwrap_or("") {
        "m3u8" => "application/vnd.apple.mpegurl",
        "ts" => "video/mp2t",
        "aac" => "audio/aac",
        "mp4" | "m4s" => "video/mp4",
        "m4a" => "audio/mp4",
        "vtt" | "webvtt" => "text/vtt",
        _ => match upstream {
            Some(c) if c.contains("mpegurl") => "application/vnd.apple.mpegurl",
            Some(c) if c.contains("mp2t") => "video/mp2t",
            _ => "application/octet-stream",
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLUTO: &str = "#EXTM3U\n#EXT-X-VERSION:5\n#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"subs\",NAME=\"Portuguese\",DEFAULT=NO,URI=\"subtitle/subs/pt/playlist.m3u8?sid=1\",LANGUAGE=\"pt\"\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",LANGUAGE=\"pt\",NAME=\"Portuguese\",AUTOSELECT=YES,DEFAULT=YES,URI=\"audio/pt/audio.m3u8?sid=1\"\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"audio\",LANGUAGE=\"en\",NAME=\"English\",AUTOSELECT=YES,DEFAULT=NO,URI=\"audio/en/audio.m3u8?sid=1\"\n#EXT-X-STREAM-INF:PROGRAM-ID=1,BANDWIDTH=1042180,SUBTITLES=\"subs\",AUDIO=\"audio\"\n1042180/playlist.m3u8?sid=1\n";

    #[test]
    fn every_address_points_back_here() {
        let p = Proxy::new("https://x/m.m3u8".into(), vec![], vec!["en".into()]);
        let base =
            Url::parse("https://cdn.pluto.tv/stitch/hls/channel/abc/master.m3u8?a=1").unwrap();
        let out = p.rewrite(PLUTO, &base);
        assert!(!out.contains("https://") && !out.contains("sid=1"), "{out}");
        let variant = out
            .lines()
            .find(|l| l.starts_with("p_") && l.ends_with(".m3u8"))
            .unwrap();
        assert_eq!(
            p.url_for(variant).unwrap(),
            "https://cdn.pluto.tv/stitch/hls/channel/abc/1042180/playlist.m3u8?sid=1"
        );
        // the English audio is the default now, the Portuguese not
        let en = out
            .lines()
            .find(|l| l.contains("LANGUAGE=\"en\"") && l.contains("TYPE=AUDIO"))
            .unwrap();
        let pt = out
            .lines()
            .find(|l| l.contains("LANGUAGE=\"pt\"") && l.contains("TYPE=AUDIO"))
            .unwrap();
        assert!(
            en.contains("DEFAULT=YES") && pt.contains("DEFAULT=NO"),
            "{out}"
        );
        assert!(en.contains("URI=\"p_") && en.ends_with(".m3u8\""), "{en}");
        // the same address gets the same name
        assert_eq!(p.name_for("https://a/b.ts"), p.name_for("https://a/b.ts"));
        assert!(is_proxy_name(&p.name_for("https://a/b.ts?x=1")));
        assert!(
            !is_proxy_name("p_.ts") && !is_proxy_name("p_1/../x") && !is_proxy_name("index.m3u8")
        );
    }

    #[test]
    fn segments_and_keys_in_a_media_playlist() {
        let p = Proxy::new(String::new(), vec![], vec![]);
        let base = Url::parse("https://h/v/playlist.m3u8").unwrap();
        let media = "#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-KEY:METHOD=AES-128,URI=\"https://keys/k1.key\",IV=0x1\n#EXTINF:6.0,\nseg1.ts\n#EXT-X-DISCONTINUITY\n#EXT-X-KEY:METHOD=NONE\n#EXTINF:6.0,\n/ads/a1.ts?x=2\n";
        let out = p.rewrite(media, &base);
        let names: Vec<&str> = out.lines().filter(|l| l.starts_with("p_")).collect();
        assert_eq!(p.url_for(names[0]).unwrap(), "https://h/v/seg1.ts");
        assert_eq!(p.url_for(names[1]).unwrap(), "https://h/ads/a1.ts?x=2");
        assert!(out.contains("#EXT-X-DISCONTINUITY") && out.contains("METHOD=NONE"));
        let key = out
            .lines()
            .find(|l| l.starts_with("#EXT-X-KEY:METHOD=AES"))
            .unwrap();
        assert!(
            key.contains("URI=\"p_") && key.contains(".key\",IV=0x1"),
            "{key}"
        );
    }

    #[test]
    fn only_the_streams_ffmpeg_mangles_pass_through() {
        assert!(wants_pass_through(PLUTO, None), "separate audio");
        let plain =
            "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1,CODECS=\"avc1.64001f,mp4a.40.2\"\nv.m3u8\n";
        assert!(!wants_pass_through(plain, None));
        assert!(
            wants_pass_through(
                plain,
                Some("#EXTM3U\n#EXTINF:6,\na.ts\n#EXT-X-DISCONTINUITY\n#EXTINF:6,\nb.ts\n")
            ),
            "ad breaks"
        );
        let ac3 = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1,CODECS=\"avc1.64001f,ac-3\"\nv.m3u8\n";
        assert!(
            !wants_pass_through(ac3, Some("#EXT-X-DISCONTINUITY")),
            "a browser can't play AC-3"
        );
        let base = Url::parse("https://h/a/m.m3u8").unwrap();
        assert_eq!(
            first_variant(plain, &base).unwrap().as_str(),
            "https://h/a/v.m3u8"
        );
    }

    #[test]
    fn no_wanted_language_leaves_the_defaults() {
        assert_eq!(prefer_audio(PLUTO, &["fr".into()]), PLUTO);
        let eng = PLUTO.replace("LANGUAGE=\"en\"", "LANGUAGE=\"eng\"");
        assert!(prefer_audio(&eng, &["en".into()])
            .lines()
            .any(|l| l.contains("\"eng\"") && l.contains("DEFAULT=YES")));
    }
}
