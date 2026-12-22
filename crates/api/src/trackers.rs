//! Private torrent trackers, searched next to the indexer: anything with a Torznab feed (which is
//! what Prowlarr and Jackett give for each tracker), UNIT3D sites and Gazelle music sites.
//!
//! What they find is never sent on as a magnet or a link. Tachyon fetches the `.torrent` file
//! itself and hands that to the download client, so the passkey in it reaches nobody else:
//! SchroDrive only ever downloads private torrents itself, never through a debrid service.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use reqwest::header::{ACCEPT, AUTHORIZATION, USER_AGENT};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::releases::Release;

/// What a torrent has to be seeded for: `ratio`, `minutes`, or both when `both` is set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Need {
    pub ratio: Option<f64>,
    pub minutes: Option<u64>,
    pub both: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Tracker {
    pub id: String,
    pub name: String,
    /// `torznab`, `unit3d` or `gazelle`.
    pub kind: String,
    pub url: String,
    pub api_key: String,
    pub enabled: bool,
    /// Compete with the indexer's results. Off: only used when nothing else fits.
    pub always: bool,
    /// The tracker's rules for every torrent, passed to SchroDrive, which keeps them.
    pub ratio: Option<f64>,
    pub hours: Option<f64>,
    pub both: bool,
    /// Overall ratio to stay above.
    pub keep_ratio: Option<f64>,
}

impl Default for Tracker {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            kind: String::new(),
            url: String::new(),
            api_key: String::new(),
            enabled: true,
            always: false,
            ratio: None,
            hours: None,
            both: false,
            keep_ratio: None,
        }
    }
}

const KINDS: [&str; 3] = ["torznab", "unit3d", "gazelle"];
/// Shortest time between two requests to one tracker: they ban accounts that hammer them.
const GAP: Duration = Duration::from_secs(2);
/// The same search again (picking a release by hand repeats it) is answered from memory.
const KEEP: Duration = Duration::from_secs(600);
const MAX_TORRENT: usize = 16 * 1024 * 1024;

impl Tracker {
    pub fn ready(&self) -> bool {
        self.enabled && !self.url.is_empty() && KINDS.contains(&self.kind.as_str())
    }

    /// For the admin panel: everything but the key.
    pub fn public(&self) -> Value {
        json!({
            "id": self.id, "name": self.name, "kind": self.kind, "url": self.url, "hasKey": !self.api_key.is_empty(),
            "enabled": self.enabled, "always": self.always, "ratio": self.ratio, "hours": self.hours, "both": self.both,
            "keepRatio": self.keep_ratio,
        })
    }

    /// Its rules as SchroDrive takes them, or `None` when none were filled in (so rules set in
    /// SchroDrive itself are left alone).
    fn rules(&self) -> Option<Value> {
        (self.ratio.is_some() || self.hours.is_some() || self.keep_ratio.is_some()).then(|| {
            json!({
                "name": self.name, "ratio": self.ratio, "minutes": self.hours.map(|h| (h * 60.0).ceil()),
                "both": self.both, "keep_ratio": self.keep_ratio,
            })
        })
    }

    fn need(&self) -> Need {
        Need {
            ratio: self.ratio,
            minutes: self.hours.map(|h| (h * 60.0).ceil() as u64),
            both: self.both,
        }
    }
}

/// The list as the admin panel sends it, checked. A tracker without an `apiKey` keeps its saved one.
pub fn merged(cur: &[Tracker], v: &Value) -> Result<Vec<Tracker>, String> {
    let list = v.as_array().ok_or("trackers must be a list")?;
    if list.len() > 50 {
        return Err("50 trackers at most".into());
    }
    let mut out: Vec<Tracker> = vec![];
    for item in list {
        let mut t: Tracker = serde_json::from_value(item.clone())
            .map_err(|_| "a tracker has a field of the wrong type".to_string())?;
        t.name = t.name.trim().chars().take(80).collect();
        t.url = t.url.trim().to_string();
        t.api_key = t.api_key.trim().to_string();
        if t.name.is_empty() {
            return Err("give every tracker a name".into());
        }
        let who = t.name.clone();
        if !KINDS.contains(&t.kind.as_str()) {
            return Err(format!("{who}: kind must be torznab, unit3d or gazelle"));
        }
        let parsed = reqwest::Url::parse(&t.url)
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
            .ok_or_else(|| format!("{who}: the address must start with http:// or https://"))?;
        for (what, n) in [
            ("ratio", t.ratio),
            ("hours", t.hours),
            ("overall ratio", t.keep_ratio),
        ] {
            if n.is_some_and(|n| !(0.0..=100_000.0).contains(&n)) {
                return Err(format!("{who}: {what} can't be negative"));
            }
        }
        for n in [&mut t.ratio, &mut t.hours, &mut t.keep_ratio] {
            *n = n.filter(|n| *n > 0.0);
        }
        // A copied feed address often has the key in it; it belongs with the secrets
        if let Some((_, k)) = parsed
            .query_pairs()
            .find(|(k, _)| k.eq_ignore_ascii_case("apikey"))
        {
            if t.api_key.is_empty() {
                t.api_key = k.into_owned();
            }
            let rest: Vec<(String, String)> = parsed
                .query_pairs()
                .filter(|(k, _)| !k.eq_ignore_ascii_case("apikey"))
                .map(|(k, v)| (k.into_owned(), v.into_owned()))
                .collect();
            let mut u = parsed.clone();
            u.set_query(None);
            if !rest.is_empty() {
                u.query_pairs_mut().extend_pairs(rest);
            }
            t.url = u.to_string();
        }
        t.url = t.url.trim_end_matches('/').to_string();
        match cur.iter().find(|c| !t.id.is_empty() && c.id == t.id) {
            Some(old) => {
                if t.api_key.is_empty() {
                    // A saved key only ever goes to the place it was given for
                    if host(&old.url) != host(&t.url) {
                        return Err(format!(
                            "{who}: enter its key again, as the address changed"
                        ));
                    }
                    t.api_key = old.api_key.clone();
                }
            }
            None => t.id = format!("{:016x}", rand::random::<u64>()),
        }
        if out.iter().any(|o| o.id == t.id) {
            return Err(format!("{who} is listed twice"));
        }
        out.push(t);
    }
    Ok(out)
}

fn host(u: &str) -> Option<(String, Option<u16>)> {
    let u = reqwest::Url::parse(u).ok()?;
    Some((u.host_str()?.to_lowercase(), u.port_or_known_default()))
}

fn http() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())
}

const AGENT: &str = concat!("Tachyon/", env!("CARGO_PKG_VERSION"));

/// Waits for this tracker's turn, so requests to it never come closer together than `GAP`.
async fn turn(url: &str) {
    type Turns = Mutex<HashMap<String, Arc<Mutex<Option<Instant>>>>>;
    static TURNS: LazyLock<Turns> = LazyLock::new(Default::default);
    let key = host(url)
        .map(|(h, p)| format!("{h}:{p:?}"))
        .unwrap_or_default();
    let slot = TURNS.lock().await.entry(key).or_default().clone();
    let mut last = slot.lock().await;
    if let Some(wait) = last.and_then(|l| GAP.checked_sub(l.elapsed())) {
        tokio::time::sleep(wait).await;
    }
    *last = Some(Instant::now());
}

/// Sends a request to a tracker. Errors never contain the address, which can hold a key.
async fn ask(t: &Tracker, req: reqwest::RequestBuilder) -> Result<Vec<u8>, String> {
    turn(&t.url).await;
    let mut res = req
        .header(USER_AGENT, AGENT)
        .send()
        .await
        .map_err(|e| format!("{} can't be reached: {}", t.name, e.without_url()))?;
    let st = res.status();
    match st.as_u16() {
        200..=299 => {}
        401 | 403 => return Err(format!("{} refused the API key", t.name)),
        429 => return Err(format!("{} says we're asking too often; try later", t.name)),
        _ => return Err(format!("{} answered {st}", t.name)),
    }
    let mut out = vec![];
    while let Some(c) = res
        .chunk()
        .await
        .map_err(|e| format!("{}: {}", t.name, e.without_url()))?
    {
        out.extend_from_slice(&c);
        if out.len() > MAX_TORRENT {
            return Err(format!("{} sent far more than expected", t.name));
        }
    }
    Ok(out)
}

/// Every ready tracker's answer to a search in Newznab categories. One that fails is logged and
/// left out: the others' results are still good.
pub async fn search_all(trackers: &[Tracker], q: &str, cats: &[&str]) -> Vec<Release> {
    let asked = trackers.iter().filter(|t| t.ready()).map(|t| async move {
        match search(t, q, cats).await {
            Ok(rs) => rs,
            Err(e) => {
                tracing::warn!("private tracker search: {e}");
                vec![]
            }
        }
    });
    futures::future::join_all(asked)
        .await
        .into_iter()
        .flatten()
        .collect()
}

pub async fn search(t: &Tracker, q: &str, cats: &[&str]) -> Result<Vec<Release>, String> {
    type Seen = Mutex<HashMap<String, (Instant, Vec<Release>)>>;
    static SEEN: LazyLock<Seen> = LazyLock::new(Default::default);
    let music = cats
        .iter()
        .any(|c| c.starts_with('3') || c.starts_with('7'));
    if t.kind == "gazelle" && !music {
        return Ok(vec![]);
    }
    // Everything about the tracker is in the key, so changed settings aren't answered from memory
    let key = format!(
        "{}\n{q}\n{}",
        serde_json::to_string(t).unwrap_or_default(),
        cats.join(",")
    );
    if let Some((at, rs)) = SEEN.lock().await.get(&key) {
        if at.elapsed() < KEEP {
            return Ok(rs.clone());
        }
    }
    let mut rs = match t.kind.as_str() {
        "torznab" => torznab(t, q, cats).await?,
        "unit3d" => unit3d(t, q).await?,
        "gazelle" => gazelle(t, q).await?,
        other => return Err(format!("unknown tracker kind {other:?}")),
    };
    for r in &mut rs {
        r.tracker = Some(t.id.clone());
        r.indexer = Some(t.name.clone());
        r.last = !t.always;
        // Never a magnet: it would go to debrid, and a private torrent has no peers without its file
        r.magnet = None;
    }
    let mut seen = SEEN.lock().await;
    seen.retain(|_, (at, _)| at.elapsed() < KEEP);
    seen.insert(key, (Instant::now(), rs.clone()));
    Ok(rs)
}

/// Prowlarr's per-tracker address is `…/1/api`; Jackett's copied feed ends in `/torznab`, before `/api`.
fn torznab_url(url: &str) -> String {
    let base = url.trim_end_matches('/');
    if base.ends_with("/torznab") {
        format!("{base}/api")
    } else {
        base.to_string()
    }
}

async fn torznab(t: &Tracker, q: &str, cats: &[&str]) -> Result<Vec<Release>, String> {
    let cat = cats.join(",");
    let mut params = vec![
        ("t", "search"),
        ("q", q),
        ("extended", "1"),
        ("limit", "100"),
    ];
    if !cat.is_empty() {
        params.push(("cat", &cat));
    }
    if !t.api_key.is_empty() {
        params.push(("apikey", &t.api_key));
    }
    let body = ask(t, http()?.get(torznab_url(&t.url)).query(&params)).await?;
    parse_torznab(&body).map_err(|e| format!("{}: {e}", t.name))
}

/// Reads a Torznab answer: an RSS feed, or `<error description="…"/>`.
pub fn parse_torznab(xml: &[u8]) -> Result<Vec<Release>, String> {
    use quick_xml::events::{BytesStart, Event};
    let text = String::from_utf8_lossy(xml);
    let mut rd = quick_xml::Reader::from_str(&text);
    let attr = |e: &BytesStart, name: &str| -> Option<String> {
        e.attributes().flatten().find_map(|a| {
            (a.key.local_name().as_ref() == name.as_bytes())
                .then(|| a.unescape_value().ok().map(|v| v.into_owned()))
                .flatten()
        })
    };
    let bad = || "that address doesn't answer like a Torznab feed".to_string();
    let mut out = vec![];
    let mut item: Option<Release> = None;
    let mut factor = 1.0f64;
    let mut inside = String::new();
    let mut feed = false;
    loop {
        match rd.read_event().map_err(|_| bad())? {
            Event::Eof => break,
            Event::Start(e) if e.local_name().as_ref() == b"item" => {
                item = Some(Release::default());
                factor = 1.0;
            }
            Event::End(e) if e.local_name().as_ref() == b"item" => {
                if let Some(mut r) = item.take() {
                    r.freeleech = factor == 0.0;
                    if !r.title.is_empty()
                        && r.link.as_deref().is_some_and(|l| l.starts_with("http"))
                    {
                        out.push(r);
                    }
                }
            }
            Event::Start(e) | Event::Empty(e) => {
                let name = String::from_utf8_lossy(e.local_name().as_ref()).into_owned();
                if name == "error" {
                    let why = attr(&e, "description").unwrap_or_default();
                    return Err(if why.is_empty() {
                        "the feed answered with an error".into()
                    } else {
                        why.chars().take(200).collect()
                    });
                }
                feed |= name == "rss" || name == "channel";
                if let Some(r) = &mut item {
                    if name == "enclosure" {
                        if let Some(u) = attr(&e, "url") {
                            r.link = Some(u);
                        }
                        if let Some(n) = attr(&e, "length").and_then(|l| l.parse().ok()) {
                            if r.size == 0 {
                                r.size = n;
                            }
                        }
                    } else if name == "attr" {
                        let v = attr(&e, "value").unwrap_or_default();
                        let num = v.trim().parse::<f64>().ok().filter(|n| *n >= 0.0);
                        match (attr(&e, "name").as_deref(), num) {
                            (Some("seeders"), Some(n)) => r.seeders = n as u32,
                            (Some("size"), Some(n)) => r.size = n as u64,
                            (Some("downloadvolumefactor"), Some(n)) => factor = n,
                            (Some("minimumratio"), Some(n)) if n > 0.0 => {
                                r.need.get_or_insert_default().ratio = Some(n)
                            }
                            (Some("minimumseedtime"), Some(n)) if n > 0.0 => {
                                r.need.get_or_insert_default().minutes =
                                    Some((n / 60.0).ceil() as u64)
                            }
                            _ => {}
                        }
                    }
                }
                inside = name;
            }
            Event::End(_) => inside.clear(),
            ev @ (Event::Text(_) | Event::CData(_)) => {
                let Some(r) = &mut item else { continue };
                let s = match &ev {
                    Event::Text(x) => x.unescape().map_err(|_| bad())?.trim().to_string(),
                    Event::CData(x) => String::from_utf8_lossy(x).trim().to_string(),
                    _ => continue,
                };
                match inside.as_str() {
                    "title" => r.title.push_str(&s),
                    "size" => r.size = s.parse().unwrap_or(r.size),
                    // The enclosure is the file; a bare link can be the web page about it
                    "link" if r.link.is_none() => r.link = Some(s),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if feed {
        Ok(out)
    } else {
        Err(bad())
    }
}

async fn unit3d(t: &Tracker, q: &str) -> Result<Vec<Release>, String> {
    let req = http()?
        .get(format!(
            "{}/api/torrents/filter",
            t.url.trim_end_matches('/')
        ))
        .query(&[("name", q), ("perPage", "50")])
        .header(ACCEPT, "application/json")
        .bearer_auth(&t.api_key);
    let v: Value = serde_json::from_slice(&ask(t, req).await?)
        .map_err(|_| format!("{} didn't answer like a UNIT3D site", t.name))?;
    Ok(parse_unit3d(&v))
}

pub fn parse_unit3d(v: &Value) -> Vec<Release> {
    let num = |v: &Value| v.as_f64().or_else(|| v.as_str()?.parse().ok());
    v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|d| {
            let a = &d["attributes"];
            Some(Release {
                title: a["name"].as_str().filter(|n| !n.is_empty())?.to_string(),
                size: num(&a["size"]).unwrap_or(0.0) as u64,
                seeders: num(&a["seeders"]).unwrap_or(0.0) as u32,
                link: Some(
                    a["download_link"]
                        .as_str()
                        .filter(|l| l.starts_with("http"))?
                        .to_string(),
                ),
                // "100%"
                freeleech: a["freeleech"]
                    .as_str()
                    .is_some_and(|f| f.trim_end_matches('%') == "100"),
                ..Default::default()
            })
        })
        .collect()
}

/// Gazelle sites disagree on how the key is sent: Redacted wants it bare, Orpheus after "token".
async fn gazelle_ask(t: &Tracker, params: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    let c = http()?;
    let req = |key: String| {
        c.get(format!("{}/ajax.php", t.url.trim_end_matches('/')))
            .query(params)
            .header(AUTHORIZATION, key)
    };
    let refused = format!("{} refused the API key", t.name);
    match ask(t, req(t.api_key.clone())).await {
        Err(e) if e == refused => ask(t, req(format!("token {}", t.api_key))).await,
        r => r,
    }
}

async fn gazelle(t: &Tracker, q: &str) -> Result<Vec<Release>, String> {
    // Tachyon adds the format it wants to the words; here every format comes back in one answer
    let words = q
        .trim()
        .trim_end_matches(" flac")
        .trim_end_matches(" 320")
        .trim();
    let body = gazelle_ask(t, &[("action", "browse"), ("searchstr", words)]).await?;
    let v: Value = serde_json::from_slice(&body)
        .map_err(|_| format!("{} didn't answer like a Gazelle site", t.name))?;
    if v["status"].as_str() != Some("success") {
        return Err(format!(
            "{}: {}",
            t.name,
            v["error"].as_str().unwrap_or("the search failed")
        ));
    }
    Ok(parse_gazelle(&v["response"], t.url.trim_end_matches('/')))
}

pub fn parse_gazelle(v: &Value, base: &str) -> Vec<Release> {
    // Ids are numbers on Redacted and text on Orpheus
    let num = |v: &Value| v.as_u64().or_else(|| v.as_str()?.parse().ok());
    let text = |v: &Value| {
        let s = v.as_str().unwrap_or_default();
        quick_xml::escape::unescape(s)
            .map(|x| x.into_owned())
            .unwrap_or_else(|_| s.replace("&amp;", "&"))
    };
    let free = |v: &Value| {
        ["isFreeleech", "isPersonalFreeleech", "isFreeload"]
            .iter()
            .any(|k| v[*k].as_bool() == Some(true))
    };
    let mut out = vec![];
    for g in v["results"].as_array().into_iter().flatten() {
        let name = [text(&g["artist"]), text(&g["groupName"])]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" - ");
        let year = num(&g["groupYear"])
            .map(|y| format!(" ({y})"))
            .unwrap_or_default();
        let link = |id: u64| Some(format!("{base}/ajax.php?action=download&id={id}"));
        if let Some(ts) = g["torrents"].as_array() {
            out.extend(ts.iter().filter_map(|x| {
                let f = [&x["media"], &x["format"], &x["encoding"]].map(&text);
                Some(Release {
                    title: format!("{name}{year} [{}]", f.join(" ")),
                    size: num(&x["size"]).unwrap_or(0),
                    seeders: num(&x["seeders"]).unwrap_or(0) as u32,
                    link: link(num(&x["torrentId"])?),
                    freeleech: free(x),
                    ..Default::default()
                })
            }));
        } else if let Some(id) = num(&g["torrentId"]) {
            // E-books and audiobooks have no editions
            out.push(Release {
                title: format!("{name}{year} [{}]", text(&g["category"])),
                size: num(&g["size"]).unwrap_or(0),
                seeders: num(&g["seeders"]).unwrap_or(0) as u32,
                link: link(id),
                freeleech: free(g),
                ..Default::default()
            });
        }
    }
    out
}

/// The `.torrent` file of a release this tracker found.
pub async fn fetch(t: &Tracker, r: &Release) -> Result<Vec<u8>, String> {
    let link = r
        .link
        .as_deref()
        .ok_or("the release has no download link")?;
    let body = if t.kind == "gazelle" {
        let id = link.rsplit("id=").next().unwrap_or_default();
        gazelle_ask(t, &[("action", "download"), ("id", id)]).await?
    } else {
        ask(t, http()?.get(link)).await?
    };
    // A sign-in page or an error is also a 200 on many sites
    let torrent = body.first() == Some(&b'd') && body.windows(6).any(|w| w == b"4:info");
    if !torrent {
        return Err(format!(
            "{} didn't send a .torrent file for it (a download limit, or the key isn't allowed to download)",
            t.name
        ));
    }
    Ok(body)
}

/// What SchroDrive is sent: the file, and what the tracker asks for.
pub fn for_schrodrive(t: &Tracker, r: &Release, file: &[u8], category: Option<&str>) -> Value {
    use base64::Engine;
    json!({
        "torrent": base64::engine::general_purpose::STANDARD.encode(file),
        "name": r.title,
        "category": category.unwrap_or("tachyon"),
        "need": r.need,
        "tracker": t.rules(),
    })
}

/// qBittorrent's upload form. It stops at whichever limit comes first, so when both are needed, or
/// nothing is known, it is told never to stop by itself.
pub fn for_qbittorrent(t: &Tracker, r: &Release, file: &[u8], category: &str) -> (String, Vec<u8>) {
    let own = t.need();
    let need = if own.ratio.is_some() || own.minutes.is_some() {
        own
    } else {
        r.need.unwrap_or_default()
    };
    let (ratio, minutes) = if need.both {
        (None, None)
    } else {
        (need.ratio, need.minutes)
    };
    // Trackers count a little behind the client
    let ratio = ratio.map_or("-1".into(), |x| format!("{:.2}", x * 1.05));
    let minutes = minutes.map_or("-1".into(), |m| (m + m / 20 + 1).to_string());
    let edge = format!("tachyon{:032x}", rand::random::<u128>());
    let mut body = vec![];
    for (k, v) in [
        ("category", category),
        ("ratioLimit", &ratio),
        ("seedingTimeLimit", &minutes),
    ] {
        if !v.is_empty() {
            body.extend(
                format!("--{edge}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n")
                    .into_bytes(),
            );
        }
    }
    body.extend(format!("--{edge}\r\nContent-Disposition: form-data; name=\"torrents\"; filename=\"release.torrent\"\r\nContent-Type: application/x-bittorrent\r\n\r\n").into_bytes());
    body.extend_from_slice(file);
    body.extend(format!("\r\n--{edge}--\r\n").into_bytes());
    (format!("multipart/form-data; boundary={edge}"), body)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEED: &str = r#"<?xml version="1.0"?><rss version="2.0" xmlns:torznab="http://torznab.com/schemas/2015/feed"><channel>
      <title>Tracker</title>
      <item><title>Film &amp; Co 2024 1080p WEB-DL</title><link>https://t.example/details/7</link><size>4000000000</size>
        <enclosure url="https://t.example/dl/7?passkey=k&amp;x=1" length="1" type="application/x-bittorrent"/>
        <torznab:attr name="seeders" value="12"/><torznab:attr name="downloadvolumefactor" value="0"/>
        <torznab:attr name="minimumratio" value="1.1"/><torznab:attr name="minimumseedtime" value="259200"/></item>
      <item><title><![CDATA[Other <Film> 2020]]></title><link>https://t.example/dl/8</link><enclosure url="" length=""/></item>
      <item><title>No file</title></item></channel></rss>"#;

    #[test]
    fn a_torznab_feed_is_read_with_what_the_tracker_asks_for() {
        let rs = parse_torznab(FEED.as_bytes()).unwrap();
        assert_eq!(rs.len(), 1, "an empty enclosure is no file either: {rs:?}");
        let r = &rs[0];
        assert_eq!(r.title, "Film & Co 2024 1080p WEB-DL");
        assert_eq!(
            r.link.as_deref(),
            Some("https://t.example/dl/7?passkey=k&x=1")
        );
        assert_eq!((r.size, r.seeders, r.freeleech), (4_000_000_000, 12, true));
        assert_eq!(
            r.need,
            Some(Need {
                ratio: Some(1.1),
                minutes: Some(4320),
                both: false
            })
        );
    }

    #[test]
    fn a_feed_that_refuses_or_isnt_one_says_so() {
        let e = parse_torznab(
            br#"<?xml version="1.0"?><error code="100" description="Invalid API Key"/>"#,
        );
        assert_eq!(e.unwrap_err(), "Invalid API Key");
        assert!(parse_torznab(b"<html><body>Sign in</body></html>").is_err());
        assert!(parse_torznab(b"").is_err());
    }

    #[test]
    fn unit3d_results() {
        let rs = parse_unit3d(&json!({ "data": [
            { "type": "torrent", "id": "1", "attributes": { "name": "Film 2024 1080p", "size": 5e9, "seeders": 3, "freeleech": "100%", "download_link": "https://u.example/torrent/download/1.key" } },
            { "attributes": { "name": "No link", "size": 1 } }
        ]}));
        assert_eq!(rs.len(), 1);
        assert_eq!(
            (rs[0].size, rs[0].seeders, rs[0].freeleech),
            (5_000_000_000, 3, true)
        );
    }

    #[test]
    fn gazelle_results_name_the_format_the_music_picker_looks_for() {
        let v = json!({ "results": [
            { "groupId": "9", "groupName": "Songs &amp; More", "artist": "The Band", "groupYear": 2020, "torrents": [
                { "torrentId": "31", "media": "CD", "format": "FLAC", "encoding": "Lossless", "size": 5, "seeders": 4, "isFreeleech": true },
                { "torrentId": 32, "media": "WEB", "format": "MP3", "encoding": "320", "size": 2, "seeders": 9 } ] },
            { "groupId": 1, "groupName": "A Book", "torrentId": 33, "category": "E-Books", "size": 1, "seeders": 1 }
        ]});
        let rs = parse_gazelle(&v, "https://g.example");
        assert_eq!(
            rs[0].title,
            "The Band - Songs & More (2020) [CD FLAC Lossless]"
        );
        assert_eq!(
            rs[0].link.as_deref(),
            Some("https://g.example/ajax.php?action=download&id=31")
        );
        assert!(rs[0].freeleech && !rs[1].freeleech);
        assert_eq!(rs[2].title, "A Book [E-Books]");
        let (r, _) = crate::music_requests::pick(&rs, "The Band", "Songs & More", &[]).unwrap();
        assert_eq!(r.title, rs[0].title);
    }

    fn t(id: &str, url: &str, key: &str) -> Tracker {
        Tracker {
            id: id.into(),
            name: "T".into(),
            kind: "torznab".into(),
            url: url.into(),
            api_key: key.into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_saved_key_stays_unless_the_address_goes_elsewhere() {
        let cur = [t("a", "https://t.example/api", "secret")];
        let edit =
            |url: &str| json!([{ "id": "a", "name": "New name", "kind": "torznab", "url": url }]);
        let kept = merged(&cur, &edit("https://t.example/2/api/")).unwrap();
        assert_eq!(
            (kept[0].api_key.as_str(), kept[0].url.as_str()),
            ("secret", "https://t.example/2/api")
        );
        assert!(merged(&cur, &edit("https://evil.example/api"))
            .unwrap_err()
            .contains("enter its key again"));
        assert!(kept[0].public().to_string().contains("\"hasKey\":true"));
        assert!(!kept[0].public().to_string().contains("secret"));
    }

    #[test]
    fn a_key_in_a_pasted_address_is_moved_out_of_it() {
        let v = json!([{ "name": "T", "kind": "torznab", "url": "http://p:9696/1/api?apikey=k1&x=2", "ratio": 0, "hours": 72 }]);
        let got = merged(&[], &v).unwrap();
        assert_eq!(
            (got[0].api_key.as_str(), got[0].url.as_str()),
            ("k1", "http://p:9696/1/api?x=2")
        );
        assert_eq!(
            (got[0].ratio, got[0].hours, got[0].id.len()),
            (None, Some(72.0), 16)
        );
        assert!(merged(
            &[],
            &json!([{ "name": "T", "kind": "torznab", "url": "ftp://x" }])
        )
        .is_err());
        assert!(merged(
            &[],
            &json!([{ "name": "T", "kind": "other", "url": "http://x" }])
        )
        .is_err());
    }

    #[test]
    fn jacketts_copied_feed_address_works_as_it_is() {
        assert_eq!(
            torznab_url("http://j:9117/api/v2.0/indexers/x/results/torznab/"),
            "http://j:9117/api/v2.0/indexers/x/results/torznab/api"
        );
        assert_eq!(torznab_url("http://p:9696/1/api"), "http://p:9696/1/api");
    }

    #[test]
    fn qbittorrent_is_never_told_to_stop_too_early() {
        let form = |t: &Tracker, need| {
            let r = Release {
                need,
                ..Default::default()
            };
            String::from_utf8(for_qbittorrent(t, &r, b"d4:infoe", "tv").1).unwrap()
        };
        let has = |b: &str, k: &str, v: &str| b.contains(&format!("name=\"{k}\"\r\n\r\n{v}\r\n"));
        let mut x = t("a", "https://t.example", "");
        let b = form(&x, None);
        assert!(
            has(&b, "ratioLimit", "-1")
                && has(&b, "seedingTimeLimit", "-1")
                && b.contains("d4:infoe")
        );
        x.hours = Some(1.0);
        x.ratio = Some(1.0);
        let b = form(&x, None);
        assert!(has(&b, "ratioLimit", "1.05") && has(&b, "seedingTimeLimit", "64"));
        x.both = true;
        assert!(has(&form(&x, None), "ratioLimit", "-1"));
    }

    #[test]
    fn a_private_release_only_wins_when_nothing_else_fits() {
        use crate::releases::{pick, Quality, Want};
        let r = |title: &str, seeders, last| Release {
            title: title.into(),
            size: 4_000_000_000,
            seeders,
            last,
            link: Some("https://t.example/dl/1".into()),
            ..Default::default()
        };
        let want = Want::Movie {
            title: "Film".into(),
            year: Some(2024),
            alt: vec![],
        };
        let rs = [
            r("Film.2024.1080p.WEB", 500, true),
            r("Film.2024.720p.WEB", 1, false),
        ];
        let q = Quality::default();
        let got = pick(&rs, &want, &q, &[]);
        assert_eq!(got.0.map(|r| r.seeders), Some(1), "{:?}", got.1);
        assert_eq!(pick(&rs[..1], &want, &q, &[]).0.unwrap().seeders, 500);
    }
}
