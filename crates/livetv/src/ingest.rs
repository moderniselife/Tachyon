//! "Add from a folder": reads an nginx/Apache directory index (such as `http://i.mjh.nz/au/`),
//! lists its sub-folders, and for a chosen folder finds the best playlist and guide file.

use std::time::Duration;

use serde::Serialize;

use crate::model::{TunerConfig, TunerKind};
use crate::{LiveTv, LiveTvError, Result};

/// One link of a directory index.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexEntry {
    pub name: String,
    pub url: String,
    pub is_dir: bool,
}

fn resolve(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty()
        || href.starts_with('#')
        || href.starts_with('?')
        || href.starts_with("mailto:")
        || href.starts_with("javascript:")
    {
        return None;
    }
    if href.starts_with("http://") || href.starts_with("https://") {
        return Some(href.to_string());
    }
    let base = base.split(['?', '#']).next().unwrap_or(base);
    let scheme_end = base.find("://")? + 3;
    let origin_end = base[scheme_end..]
        .find('/')
        .map_or(base.len(), |i| i + scheme_end);
    if href.starts_with('/') {
        return Some(format!("{}{href}", &base[..origin_end]));
    }
    let dir = if base.ends_with('/') {
        base.to_string()
    } else {
        base[..base
            .rfind('/')
            .filter(|i| *i >= origin_end)
            .map_or(base.len(), |i| i + 1)]
            .to_string()
    };
    let dir = if dir.ends_with('/') {
        dir
    } else {
        format!("{dir}/")
    };
    Some(format!("{dir}{href}"))
}

fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(n) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(n);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).replace("&amp;", "&")
}

/// The files and folders an autoindex page links to, below `base` (parent and sort links dropped).
pub fn parse_autoindex(html: &str, base: &str) -> Vec<IndexEntry> {
    let base_dir = if base.ends_with('/') {
        base.to_string()
    } else {
        format!("{base}/")
    };
    let mut out: Vec<IndexEntry> = vec![];
    let lower = html.to_ascii_lowercase();
    let mut pos = 0;
    while let Some(i) = lower[pos..].find("<a ") {
        let start = pos + i;
        let Some(end) = lower[start..].find('>') else {
            break;
        };
        let tag = &html[start..start + end];
        pos = start + end + 1;
        let tag_l = &lower[start..start + end];
        let Some(h) = tag_l.find("href=") else {
            continue;
        };
        let rest = &tag[h + 5..];
        let href = match rest.chars().next() {
            Some(q @ ('"' | '\'')) => rest[1..].split(q).next().unwrap_or(""),
            _ => rest
                .split(|c: char| c.is_whitespace() || c == '>')
                .next()
                .unwrap_or(""),
        };
        let Some(url) = resolve(&base_dir, href) else {
            continue;
        };
        let url = url.replace("&amp;", "&");
        if url.contains('?') || !url.starts_with(&base_dir) || url.len() == base_dir.len() {
            continue; // sort links, the parent, other hosts
        }
        let rel = &url[base_dir.len()..];
        let is_dir = rel.ends_with('/');
        // only direct children
        if rel.trim_end_matches('/').contains('/') {
            continue;
        }
        let name = unescape(rel.trim_end_matches('/'));
        if name.is_empty() || name == ".." || name == "." || out.iter().any(|e| e.url == url) {
            continue;
        }
        out.push(IndexEntry { name, url, is_dir });
    }
    out
}

fn is_playlist(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".m3u") || n.ends_with(".m3u8")
}

/// The best playlist among a folder's files: a TV list (or the radio list when `radio`), never the
/// `kodi-` / `tvh-` re-packagings of the same channels.
pub fn pick_playlist(files: &[IndexEntry], radio: bool) -> Option<&IndexEntry> {
    let cands: Vec<&IndexEntry> = files
        .iter()
        .filter(|f| !f.is_dir && is_playlist(&f.name))
        .filter(|f| {
            let n = f.name.to_ascii_lowercase();
            !n.starts_with("kodi-") && !n.starts_with("tvh-")
        })
        .collect();
    let score = |f: &&IndexEntry| -> i32 {
        let n = f.name.to_ascii_lowercase();
        let is_radio = n.contains("radio");
        if is_radio != radio {
            return -1;
        }
        let mut s = 1;
        if radio || n.contains("tv") {
            s += 2;
        }
        if n.starts_with("raw-") {
            s += 2;
        }
        s
    };
    cands
        .into_iter()
        .filter(|f| score(f) > 0)
        .max_by_key(|f| score(f))
}

/// The guide file: `epg.xml.gz` over `epg.xml` over other `epg` files, then a folder's whole
/// guide (`all.xml.gz`, as i.mjh.nz names it where it has one guide per country), then any
/// other XMLTV file (`us.xml`, `za.xml`).
pub fn pick_guide(files: &[IndexEntry]) -> Option<&IndexEntry> {
    let rank = |n: &str| -> Option<i32> {
        let n = n.to_ascii_lowercase();
        match n.as_str() {
            "epg.xml.gz" => Some(8),
            "epg.xml" => Some(7),
            _ if n.contains("epg") && n.ends_with(".xml.gz") => Some(6),
            _ if n.contains("epg") && n.ends_with(".xml") => Some(5),
            "all.xml.gz" => Some(4),
            "all.xml" => Some(3),
            _ if n.ends_with(".xml.gz") => Some(2),
            _ if n.ends_with(".xml") => Some(1),
            _ => None,
        }
    };
    files
        .iter()
        .filter(|f| !f.is_dir)
        .filter_map(|f| rank(&f.name).map(|r| (r, f)))
        .max_by_key(|(r, _)| *r)
        .map(|(_, f)| f)
}

/// What a folder holds, for a tuner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Holds {
    /// A playlist of channels (a tuner can be made of it).
    Channels,
    /// More folders to look into.
    Folders,
    /// A programme guide (XMLTV) and no playlist: nothing to watch on its own.
    Guide,
    /// Data made for a Kodi add-on (`app.json`): the add-on signs in to the service and plays
    /// its streams; there are none here.
    Addon,
    /// Nothing recognised.
    Nothing,
    /// It couldn't be read.
    Unreadable,
}

/// What a folder's files hold.
pub fn holds(files: &[IndexEntry]) -> Holds {
    if pick_playlist(files, false).is_some() || pick_playlist(files, true).is_some() {
        Holds::Channels
    } else if files.iter().any(|f| f.is_dir) {
        Holds::Folders
    } else if files
        .iter()
        .any(|f| !f.is_dir && f.name.eq_ignore_ascii_case("app.json"))
    {
        Holds::Addon
    } else if pick_guide(files).is_some() {
        Holds::Guide
    } else {
        Holds::Nothing
    }
}

/// Why a folder can't become a tuner, in words for the admin.
pub fn why_not(h: Holds) -> &'static str {
    match h {
        Holds::Channels => "",
        Holds::Folders => "this folder only holds more folders: open it and pick from those",
        Holds::Guide => "this folder only has a programme guide, no channels to play",
        Holds::Addon => "this folder is data for a Kodi add-on that signs in to the service itself; it has no channels to play",
        Holds::Nothing | Holds::Unreadable => "no TV playlist (.m3u8) in this folder",
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub name: String,
    pub url: String,
    /// What would be used from it.
    pub playlist: Option<String>,
    pub guide: Option<String>,
    /// What it holds (looked up for each sub-folder of a listing).
    pub holds: Holds,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    /// `directory` or `playlist` (a direct M3U link).
    pub kind: &'static str,
    pub url: String,
    pub folders: Vec<Folder>,
    /// When the URL itself is a folder holding playlists: what would be used.
    pub playlist: Option<String>,
    pub radio_playlist: Option<String>,
    pub guide: Option<String>,
    /// What the URL itself holds.
    pub holds: Holds,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddResult {
    pub name: String,
    pub tuner_id: Option<String>,
    pub error: Option<String>,
}

fn looks_like_playlist_url(url: &str) -> bool {
    let u = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .to_ascii_lowercase();
    u.ends_with(".m3u") || u.ends_with(".m3u8")
}

impl LiveTv {
    async fn index_of(&self, url: &str) -> Result<(String, Vec<IndexEntry>)> {
        let res = self
            .core
            .http
            .get(url)
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|e| LiveTvError::Failed(format!("fetching {url}: {e}")))?;
        if !res.status().is_success() {
            return Err(LiveTvError::Failed(format!(
                "{url} answered {}",
                res.status().as_u16()
            )));
        }
        let final_url = res.url().to_string();
        let body = res
            .text()
            .await
            .map_err(|e| LiveTvError::Failed(e.to_string()))?;
        Ok((body.clone(), parse_autoindex(&body, &final_url)))
    }

    async fn look_into(&self, e: IndexEntry) -> Folder {
        match self.index_of(&e.url).await {
            Ok((_, files)) => Folder {
                name: e.name,
                url: e.url,
                playlist: pick_playlist(&files, false).map(|f| f.url.clone()),
                guide: pick_guide(&files).map(|f| f.url.clone()),
                holds: holds(&files),
            },
            Err(_) => Folder {
                name: e.name,
                url: e.url,
                playlist: None,
                guide: None,
                holds: Holds::Unreadable,
            },
        }
    }

    /// Lists a directory index's sub-folders (or recognises a direct playlist link).
    pub async fn list_directory(&self, url: &str) -> Result<Listing> {
        let url = url.trim();
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err(LiveTvError::Invalid(
                "url must start with http:// or https://".into(),
            ));
        }
        if looks_like_playlist_url(url) {
            return Ok(Listing {
                kind: "playlist",
                url: url.to_string(),
                folders: vec![],
                playlist: Some(url.to_string()),
                radio_playlist: None,
                guide: None,
                holds: Holds::Channels,
            });
        }
        let (body, entries) = self.index_of(url).await?;
        if body.trim_start().starts_with("#EXTM3U") {
            return Ok(Listing {
                kind: "playlist",
                url: url.to_string(),
                folders: vec![],
                playlist: Some(url.to_string()),
                radio_playlist: None,
                guide: None,
                holds: Holds::Channels,
            });
        }
        // Look into each sub-folder (a few at a time) to say what it holds before anyone picks it.
        use futures::StreamExt;
        let dirs: Vec<IndexEntry> = entries.iter().filter(|e| e.is_dir).cloned().collect();
        let mut looks = Vec::with_capacity(dirs.len());
        for e in dirs {
            looks.push(Box::pin(self.look_into(e))
                as std::pin::Pin<
                    Box<dyn std::future::Future<Output = Folder> + Send + '_>,
                >);
        }
        let folders: Vec<Folder> = futures::stream::iter(looks).buffered(6).collect().await;
        Ok(Listing {
            kind: "directory",
            url: url.to_string(),
            folders,
            playlist: pick_playlist(&entries, false).map(|e| e.url.clone()),
            radio_playlist: pick_playlist(&entries, true).map(|e| e.url.clone()),
            guide: pick_guide(&entries).map(|e| e.url.clone()),
            holds: holds(&entries),
        })
    }

    async fn add_from_folder(
        &self,
        folder_url: &str,
        name: &str,
        radio: bool,
    ) -> std::result::Result<(i64, String), String> {
        let (_, files) = self.index_of(folder_url).await.map_err(|e| e.to_string())?;
        let mk = |radio: bool, display: String| -> Option<TunerConfig> {
            let playlist = pick_playlist(&files, radio)?;
            Some(TunerConfig {
                name: display,
                kind: TunerKind::M3u,
                url: playlist.url.clone(),
                xmltv_url: pick_guide(&files).map(|g| g.url.clone()),
                tuner_count: None,
                device_transcode: None,
            })
        };
        let tv = mk(false, name.to_string()).ok_or_else(|| why_not(holds(&files)).to_string());
        let mut last = None;
        match tv {
            Ok(cfg) => last = Some(self.add_dir_tuner(cfg, folder_url).await?),
            Err(e) if !radio => return Err(e),
            Err(_) => {}
        }
        if radio {
            if let Some(cfg) = mk(true, format!("{name} radio")) {
                last = Some(self.add_dir_tuner(cfg, folder_url).await?);
            } else if last.is_none() {
                return Err(why_not(holds(&files)).to_string());
            }
        }
        last.ok_or_else(|| "nothing to add".to_string())
    }

    async fn add_dir_tuner(
        &self,
        cfg: TunerConfig,
        dir: &str,
    ) -> std::result::Result<(i64, String), String> {
        let t = self.create_tuner(cfg).await.map_err(|e| e.to_string())?;
        let id = t.id;
        self.core
            .store
            .set_tuner_source_dir(id, Some(dir))
            .await
            .map_err(|e| e.to_string())?;
        Ok((id, t.name))
    }

    /// Creates an M3U tuner per chosen folder (named after it; with `radio`, also a "<name> radio"
    /// one), or one tuner for a direct playlist link.
    pub async fn add_from_directory(
        &self,
        url: &str,
        folders: &[String],
        radio: bool,
        name: Option<&str>,
    ) -> Result<Vec<AddResult>> {
        let _forget = self.forget_channels_after();
        let url = url.trim();
        let mut out = vec![];
        if folders.is_empty() {
            let listing = self.list_directory(url).await?;
            if listing.kind == "playlist" {
                let n = name
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| name_from_url(url));
                let cfg = TunerConfig {
                    name: n.clone(),
                    kind: TunerKind::M3u,
                    url: url.to_string(),
                    xmltv_url: None,
                    tuner_count: None,
                    device_transcode: None,
                };
                let r = self.create_tuner(cfg).await;
                out.push(AddResult {
                    name: n,
                    tuner_id: r.as_ref().ok().map(|t| t.id.to_string()),
                    error: r.err().map(|e| e.to_string()),
                });
            } else {
                // the URL is itself the folder
                let n = name
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| name_from_url(url));
                let r = self.add_from_folder(url, &n, radio).await;
                out.push(AddResult {
                    name: n,
                    tuner_id: r.as_ref().ok().map(|(i, _)| i.to_string()),
                    error: r.err(),
                });
            }
            return Ok(out);
        }
        for f in folders {
            let n = name_from_url(f);
            let r = self.add_from_folder(f, &n, radio).await;
            out.push(AddResult {
                name: n,
                tuner_id: r.as_ref().ok().map(|(i, _)| i.to_string()),
                error: r.err(),
            });
        }
        Ok(out)
    }

    /// Looks the tuner's source folder up again and points it at the best playlist and guide now there.
    /// Returns whether anything changed.
    pub async fn recheck_directory(&self, id: i64) -> Result<bool> {
        let _forget = self.forget_channels_after();
        let t = self
            .core
            .store
            .tuner(id)
            .await?
            .ok_or(LiveTvError::NotFound("tuner"))?;
        let dir = t
            .source_dir
            .clone()
            .ok_or_else(|| LiveTvError::Invalid("this tuner wasn't added from a folder".into()))?;
        if t.origin == "config" {
            return Err(LiveTvError::Conflict(
                "this tuner is defined in the config file".into(),
            ));
        }
        let (_, files) = self.index_of(&dir).await?;
        let radio = t.name.ends_with(" radio");
        let playlist = pick_playlist(&files, radio)
            .ok_or_else(|| LiveTvError::Failed("the folder no longer has a playlist".into()))?;
        let guide = pick_guide(&files).map(|g| g.url.clone());
        let changed = playlist.url != t.url || guide != t.xmltv_url;
        if changed {
            self.update_tuner(
                id,
                crate::TunerPatch {
                    url: Some(playlist.url.clone()),
                    xmltv_url: Some(guide.unwrap_or_default()),
                    ..Default::default()
                },
            )
            .await?;
            self.refresh_in_background(Some(id));
        }
        Ok(changed)
    }
}

/// `http://i.mjh.nz/au/Sydney/` to `Sydney`; a playlist file to its name without extension.
pub fn name_from_url(url: &str) -> String {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .trim_end_matches('/');
    let last = path.rsplit('/').next().unwrap_or(path);
    let last = unescape(last);
    let last = last.trim_end_matches(".m3u8").trim_end_matches(".m3u");
    if last.is_empty() || last.contains("://") {
        "IPTV".into()
    } else {
        last.to_string()
    }
}

/// A name for a playlist link: its file name, or when that says nothing (`playlist.m3u8`,
/// `raw-tv.m3u8`) the nearest folder that does (`Free-TV/IPTV/master/playlist.m3u8` → IPTV,
/// `i.mjh.nz/au/Sydney/raw-tv.m3u8` → Sydney), else the host.
pub fn playlist_name(url: &str) -> String {
    const SAYS_NOTHING: &[&str] = &[
        "playlist",
        "index",
        "list",
        "tv",
        "raw",
        "raw-tv",
        "channels",
        "iptv-list",
        "live",
        "master",
        "main",
        "stream",
        "streams",
        "m3u",
        "m3u8",
        "kodi",
        "kodi-tv",
        "tvh",
        "tvh-tv",
        "all",
        "raw",
        "refs",
        "heads",
        "blob",
        "download",
        "get",
    ];
    let no_query = url.split(['?', '#']).next().unwrap_or(url);
    let Some(rest) = no_query.split_once("://").map(|(_, r)| r) else {
        return "IPTV".into();
    };
    let mut parts = rest.split('/').filter(|p| !p.is_empty());
    let host = parts
        .next()
        .unwrap_or("")
        .trim_start_matches("www.")
        .to_string();
    let segments: Vec<String> = parts.map(unescape).collect();
    for (i, seg) in segments.iter().enumerate().rev() {
        let stem = if i + 1 == segments.len() {
            seg.trim_end_matches(".m3u8")
                .trim_end_matches(".m3u")
                .trim_end_matches(".txt")
        } else {
            seg.as_str()
        };
        let lower = stem.to_ascii_lowercase();
        if !stem.is_empty() && !SAYS_NOTHING.contains(&lower.as_str()) {
            return stem.to_string();
        }
    }
    if host.is_empty() {
        "IPTV".into()
    } else {
        host
    }
}

/// One line of "Add M3U playlists": a playlist URL, any words before it as the name, and a
/// guide URL after it (`Kids https://h/kids.m3u8 https://h/kids.xml`). None: no URL on the line.
pub fn parse_playlist_line(line: &str) -> Option<PlaylistItem> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let words: Vec<&str> = line.split_whitespace().collect();
    let is_url = |w: &str| w.starts_with("http://") || w.starts_with("https://");
    let first = words.iter().position(|w| is_url(w))?;
    let name = words[..first]
        .join(" ")
        .trim_end_matches([':', '|', '-', '='])
        .trim()
        .to_string();
    let url = words[first].to_string();
    let guide = words[first + 1..]
        .iter()
        .find(|w| is_url(w))
        .map(|w| w.to_string());
    Some(PlaylistItem {
        url,
        name: (!name.is_empty()).then_some(name),
        guide,
    })
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistItem {
    pub url: String,
    #[serde(default)]
    pub name: Option<String>,
    /// XMLTV guide URL; without one, the playlist's own header guide (`x-tvg-url`) is used.
    #[serde(default)]
    pub guide: Option<String>,
}

impl LiveTv {
    /// Is it an M3U playlist? Reads only the start of it.
    async fn is_playlist(&self, url: &str) -> std::result::Result<(), String> {
        let mut res = self
            .core
            .http
            .get(url)
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|e| format!("couldn't fetch it: {e}"))?;
        if !res.status().is_success() {
            return Err(format!("it answered {}", res.status().as_u16()));
        }
        let mut head = Vec::new();
        while head.len() < 64 {
            match res.chunk().await {
                Ok(Some(c)) => head.extend_from_slice(&c),
                Ok(None) => break,
                Err(e) => return Err(format!("couldn't read it: {e}")),
            }
        }
        let text = String::from_utf8_lossy(&head);
        if text
            .trim_start_matches('\u{feff}')
            .trim_start()
            .starts_with("#EXTM3U")
        {
            Ok(())
        } else {
            Err("it isn't an M3U playlist (no #EXTM3U at the start)".into())
        }
    }

    /// Adds an M3U tuner for each playlist link, after checking each is one. A link already a
    /// tuner is left alone; a name in use gets a number.
    pub async fn add_playlists(&self, items: &[PlaylistItem]) -> Result<Vec<AddResult>> {
        let _forget = self.forget_channels_after();
        if items.len() > 100 {
            return Err(LiveTvError::Invalid(
                "at most 100 playlists at a time".into(),
            ));
        }
        let mut out = Vec::with_capacity(items.len());
        let mut tuners = self.core.store.tuners().await?;
        for it in items {
            let url = it.url.trim().to_string();
            let name = it
                .name
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| playlist_name(&url));
            let mut res = AddResult {
                name: name.clone(),
                tuner_id: None,
                error: None,
            };
            let guide = it.guide.as_deref().map(str::trim).filter(|g| !g.is_empty());
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                res.error = Some("the link must start with http:// or https://".into());
            } else if guide
                .is_some_and(|g| !(g.starts_with("http://") || g.starts_with("https://")))
            {
                res.error = Some("the guide link must start with http:// or https://".into());
            } else if let Some(t) = tuners.iter().find(|t| t.url == url) {
                res.error = Some(format!("already added, as {}", t.name));
            } else if let Err(e) = self.is_playlist(&url).await {
                res.error = Some(e);
            } else {
                let mut unique = name.clone();
                let mut n = 2;
                while tuners.iter().any(|t| t.name.eq_ignore_ascii_case(&unique)) {
                    unique = format!("{name} {n}");
                    n += 1;
                }
                let cfg = TunerConfig {
                    name: unique.clone(),
                    kind: TunerKind::M3u,
                    url: url.clone(),
                    xmltv_url: guide.map(str::to_string),
                    tuner_count: None,
                    device_transcode: None,
                };
                match self.create_tuner(cfg).await {
                    Ok(t) => {
                        res.name = unique;
                        res.tuner_id = Some(t.id.to_string());
                        tuners.push(t);
                    }
                    Err(e) => res.error = Some(e.to_string()),
                }
            }
            out.push(res);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playlist_names_say_something() {
        assert_eq!(
            playlist_name("https://raw.githubusercontent.com/Free-TV/IPTV/master/playlist.m3u8"),
            "IPTV"
        );
        assert_eq!(
            playlist_name("https://i.mjh.nz/au/Sydney/raw-tv.m3u8"),
            "Sydney"
        );
        assert_eq!(playlist_name("http://h/Kids%20TV.m3u?x=1"), "Kids TV");
        assert_eq!(
            playlist_name("http://iptv.example.com/playlist.m3u"),
            "iptv.example.com"
        );
        assert_eq!(playlist_name("https://www.example.com/"), "example.com");
        assert_eq!(playlist_name("not a url"), "IPTV");
    }

    #[test]
    fn reads_a_line_of_playlists() {
        assert_eq!(parse_playlist_line("  "), None);
        assert_eq!(parse_playlist_line("# a note"), None);
        assert_eq!(parse_playlist_line("no link here"), None);
        assert_eq!(
            parse_playlist_line("https://h/a.m3u8"),
            Some(PlaylistItem {
                url: "https://h/a.m3u8".into(),
                name: None,
                guide: None
            })
        );
        assert_eq!(
            parse_playlist_line("Kids TV: https://h/kids.m3u8 https://h/kids.xml.gz"),
            Some(PlaylistItem {
                url: "https://h/kids.m3u8".into(),
                name: Some("Kids TV".into()),
                guide: Some("https://h/kids.xml.gz".into())
            })
        );
        assert_eq!(
            parse_playlist_line("News | http://h/n.m3u"),
            Some(PlaylistItem {
                url: "http://h/n.m3u".into(),
                name: Some("News".into()),
                guide: None
            })
        );
    }

    const ROOT: &str = r#"<html><head><title>Index of /au/</title></head><body><h1>Index of /au/</h1><hr><pre><a href="../">../</a>
<a href="Adelaide/">Adelaide/</a>                                        09-Dec-2026 01:00       -
<a href="Brisbane/">Brisbane/</a>                                        09-Dec-2026 01:00       -
<a href="Sydney/">Sydney/</a>                                        09-Dec-2026 01:00       -
<a href="all/">all/</a>                                        09-Dec-2026 01:00       -
<a href="README.md">README.md</a>   1K
</pre><hr></body></html>"#;

    const SYDNEY: &str = r#"<html><body><h1>Index of /au/Sydney/</h1><pre>
<a href="?C=N;O=D">Name</a> <a href="?C=M;O=A">Last modified</a>
<a href="/au/">Parent Directory</a>
<a href="epg.xml">epg.xml</a>
<a href="epg.xml.gz">epg.xml.gz</a>
<a href="kodi-tv.m3u8">kodi-tv.m3u8</a>
<a href="raw-radio.m3u8">raw-radio.m3u8</a>
<a href="raw-tv.m3u8">raw-tv.m3u8</a>
<a href="tv.json">tv.json</a>
<a href="tvh-tv.m3u8">tvh-tv.m3u8</a>
<a href="tvh-radio.m3u8">tvh-radio.m3u8</a>
</pre></body></html>"#;

    #[test]
    fn lists_subfolders_only() {
        let e = parse_autoindex(ROOT, "http://i.mjh.nz/au/");
        let dirs: Vec<&str> = e
            .iter()
            .filter(|e| e.is_dir)
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(dirs, ["Adelaide", "Brisbane", "Sydney", "all"]);
        assert_eq!(
            e.iter().find(|e| e.name == "Sydney").unwrap().url,
            "http://i.mjh.nz/au/Sydney/"
        );
        assert!(e.iter().any(|e| e.name == "README.md" && !e.is_dir));
        assert!(!e.iter().any(|e| e.name.contains("..")));
    }

    #[test]
    fn picks_the_tv_playlist_and_the_gzipped_guide() {
        let e = parse_autoindex(SYDNEY, "http://i.mjh.nz/au/Sydney/");
        assert_eq!(e.len(), 8, "sort links and the parent are skipped");
        assert_eq!(pick_playlist(&e, false).unwrap().name, "raw-tv.m3u8");
        assert_eq!(pick_playlist(&e, true).unwrap().name, "raw-radio.m3u8");
        assert_eq!(pick_guide(&e).unwrap().name, "epg.xml.gz");
        let no_gz: Vec<IndexEntry> = e
            .iter()
            .filter(|f| f.name != "epg.xml.gz")
            .cloned()
            .collect();
        assert_eq!(pick_guide(&no_gz).unwrap().name, "epg.xml");
        let only_kodi: Vec<IndexEntry> = e
            .iter()
            .filter(|f| f.name == "kodi-tv.m3u8" || f.name == "tvh-tv.m3u8")
            .cloned()
            .collect();
        assert!(pick_playlist(&only_kodi, false).is_none());
    }

    fn files(names: &[&str]) -> Vec<IndexEntry> {
        names
            .iter()
            .map(|n| IndexEntry {
                name: n.trim_end_matches('/').to_string(),
                url: format!("http://i.mjh.nz/x/{n}"),
                is_dir: n.ends_with('/'),
            })
            .collect()
    }

    #[test]
    fn says_what_each_i_mjh_nz_folder_holds() {
        // au/Sydney, nz, world: channels
        assert_eq!(
            holds(&parse_autoindex(SYDNEY, "http://i.mjh.nz/au/Sydney/")),
            Holds::Channels
        );
        // au: cities
        assert_eq!(
            holds(&files(&["Adelaide/", "Sydney/", "all/"])),
            Holds::Folders
        );
        // PlutoTV, SamsungTVPlus, Plex: a guide per country, no playlists (taken down)
        let pluto = files(&["all.xml", "all.xml.gz", "us.xml", "us.xml.gz", "gb.xml"]);
        assert_eq!(holds(&pluto), Holds::Guide);
        assert_eq!(pick_guide(&pluto).unwrap().name, "all.xml.gz");
        // DStv: one country guide
        assert_eq!(
            pick_guide(&files(&["za.xml", "za.xml.gz"])).unwrap().name,
            "za.xml.gz"
        );
        // Foxtel, Kayo, Binge, frndly_tv: Kodi add-on data
        assert_eq!(
            holds(&files(&[
                "app.json",
                "app.json.gz",
                "epg.xml",
                "epg.xml.gz"
            ])),
            Holds::Addon
        );
        assert_eq!(holds(&files(&["app.json", "app.json.gz"])), Holds::Addon);
        // MeTV, SkyGo: a guide alone
        assert_eq!(holds(&files(&["epg.xml", "epg.xml.gz"])), Holds::Guide);
        assert_eq!(holds(&files(&["README.md"])), Holds::Nothing);
        assert!(why_not(Holds::Guide).contains("programme guide"));
        assert!(why_not(Holds::Addon).contains("Kodi"));
    }

    #[test]
    fn resolves_relative_and_absolute_links() {
        let html = r#"<a href='/au/Perth/'>Perth</a><a href="http://i.mjh.nz/au/Hobart/">h</a><a href="Dark%20Side/">d</a><a href="http://elsewhere/x/">x</a>"#;
        let e = parse_autoindex(html, "http://i.mjh.nz/au");
        assert_eq!(
            e.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            ["Perth", "Hobart", "Dark Side"]
        );
    }

    #[test]
    fn names_from_urls() {
        assert_eq!(name_from_url("http://i.mjh.nz/au/Sydney/"), "Sydney");
        assert_eq!(
            name_from_url("https://i.mjh.nz/au/Sydney/raw-tv.m3u8?x=1"),
            "raw-tv"
        );
        assert_eq!(name_from_url("http://h/Dark%20Side"), "Dark Side");
    }
}
