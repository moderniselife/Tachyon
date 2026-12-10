//! Refreshing a tuner: its lineup, then its guide.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use chrono::Utc;
use serde::Serialize;

use crate::hdhr::{parse_discover, parse_lineup};
use crate::m3u::{parse_m3u, playlist_guide_url};
use crate::matching::{match_channels, LineupChannel};
use crate::model::{number_sort, Tuner};
use crate::store::{ChannelHint, NewChannel};
use crate::xmltv::{fill_missing_stops, parse_xmltv, Item, XmltvChannel, XmltvProgramme};
use crate::Core;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RefreshReport {
    pub tuner: String,
    pub channels: usize,
    pub matched: usize,
    pub programmes: usize,
    pub error: Option<String>,
}

/// A lineup channel before it is stored.
#[derive(Debug, Clone)]
pub struct Line {
    pub key: String,
    pub number: String,
    pub name: String,
    pub logo: Option<String>,
    pub url: String,
    pub hd: bool,
    pub group: Option<String>,
    /// From a real tuner's lineup (`VideoCodec`, `AudioCodec`, `DRM`).
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub drm: bool,
}

/// A parsed guide: channel definitions, every channel id seen, programmes per XMLTV id.
#[derive(Debug, Default)]
pub struct ParsedGuide {
    pub defs: Vec<XmltvChannel>,
    pub ids: HashSet<String>,
    pub programmes: HashMap<String, Vec<XmltvProgramme>>,
    pub skipped: usize,
}

/// Parses an XMLTV document, keeping programmes that end after `keep_from` and start before `keep_to`.
pub fn parse_guide(
    bytes: &[u8],
    keep_from: chrono::DateTime<Utc>,
    keep_to: chrono::DateTime<Utc>,
) -> anyhow::Result<ParsedGuide> {
    let mut g = ParsedGuide::default();
    g.skipped = parse_xmltv(bytes, |item| match item {
        Item::Channel(c) => {
            g.ids.insert(c.id.clone());
            g.defs.push(c);
        }
        Item::Programme(p) => {
            g.ids.insert(p.channel.clone());
            if p.start < keep_to && p.stop.map_or(p.start >= keep_from, |s| s > keep_from) {
                g.programmes.entry(p.channel.clone()).or_default().push(p);
            }
        }
    })
    .map_err(|e| anyhow::anyhow!("reading the guide: {e}"))?;
    for list in g.programmes.values_mut() {
        list.sort_by_key(|p| p.start);
        fill_missing_stops(list);
        list.retain(|p| p.stop.is_some_and(|s| s > p.start));
    }
    Ok(g)
}

/// Drops channels listed twice with the same key and stream (a playlist that repeats a channel
/// per region). Only within one tuner: other tuners keep their own copies.
fn dedupe_exact(lines: &mut Vec<Line>) {
    let mut seen = HashSet::new();
    lines.retain(|l| seen.insert((l.key.clone(), l.url.clone())));
}

/// Gunzips a guide when it is gzip (by magic bytes), capped at 1 GiB.
pub fn maybe_gunzip(bytes: bytes::Bytes) -> anyhow::Result<bytes::Bytes> {
    use std::io::Read;
    if bytes.len() < 2 || bytes[0] != 0x1f || bytes[1] != 0x8b {
        return Ok(bytes);
    }
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(&bytes[..])
        .take(1 << 30)
        .read_to_end(&mut out)
        .map_err(|e| anyhow::anyhow!("the guide is not valid gzip: {e}"))?;
    Ok(out.into())
}

/// Gives every channel a key that is unique within the tuner.
fn unique_keys(lines: &mut [Line]) {
    let mut seen: HashMap<String, usize> = HashMap::new();
    for l in lines.iter_mut() {
        let n = seen.entry(l.key.clone()).or_insert(0);
        *n += 1;
        if *n > 1 {
            l.key = format!("{}#{}", l.key, n);
        }
    }
}

impl Core {
    async fn get_bytes(&self, url: &str) -> anyhow::Result<bytes::Bytes> {
        let res = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("fetching {url}: {e}"))?;
        anyhow::ensure!(res.status().is_success(), "{url} answered {}", res.status());
        res.bytes()
            .await
            .map_err(|e| anyhow::anyhow!("reading {url}: {e}"))
    }

    /// The lineup and, for HDHomeRun, the tuner count.
    async fn fetch_lineup(
        &self,
        t: &Tuner,
    ) -> anyhow::Result<(Vec<Line>, Option<i32>, Option<String>)> {
        let base = t.url.trim_end_matches('/');
        match t.kind.as_str() {
            "hdhomerun" => {
                let count = match self.get_bytes(&format!("{base}/discover.json")).await {
                    Ok(b) => parse_discover(&String::from_utf8_lossy(&b))
                        .ok()
                        .and_then(|d| d.tuner_count),
                    Err(e) => {
                        tracing::debug!("{e}");
                        None
                    }
                };
                // `show=found` lists everything the device found, copy-protected channels included
                // (flagged `DRM`); software emulators ignore the query.
                let found = match self
                    .get_bytes(&format!("{base}/lineup.json?show=found"))
                    .await
                {
                    Ok(b) => parse_lineup(&String::from_utf8_lossy(&b), base)
                        .ok()
                        .filter(|l| !l.is_empty()),
                    Err(_) => None,
                };
                let entries = match found {
                    Some(e) => e,
                    None => {
                        let body = self.get_bytes(&format!("{base}/lineup.json")).await?;
                        parse_lineup(&String::from_utf8_lossy(&body), base)?
                    }
                };
                let mut lines: Vec<Line> = entries
                    .into_iter()
                    .map(|e| Line {
                        key: e
                            .lineup_identifier
                            .clone()
                            .unwrap_or_else(|| e.guide_number.clone()),
                        number: e.guide_number,
                        name: e.guide_name,
                        logo: e.logo,
                        url: e.url,
                        hd: e.hd,
                        group: e.favorite.then(|| "Favorites".to_string()),
                        video_codec: e.video_codec,
                        audio_codec: e.audio_codec,
                        drm: e.drm,
                    })
                    .collect();
                unique_keys(&mut lines);
                Ok((lines, count, None))
            }
            _ => {
                let body = self.get_bytes(&t.url).await?;
                let text = String::from_utf8_lossy(&body);
                let guide_hint = playlist_guide_url(&text);
                let entries = parse_m3u(&text);
                let mut lines: Vec<Line> = entries
                    .into_iter()
                    .enumerate()
                    .map(|(i, e)| {
                        let number = e.number.clone().unwrap_or_else(|| (i + 1).to_string());
                        Line {
                            key: e.tvg_id.clone().unwrap_or_else(|| number.clone()),
                            number,
                            hd: e.name.to_ascii_lowercase().contains("hd"),
                            name: e.name,
                            logo: e.logo,
                            url: e.url,
                            group: e.group,
                            video_codec: None,
                            audio_codec: None,
                            drm: false,
                        }
                    })
                    .collect();
                dedupe_exact(&mut lines);
                unique_keys(&mut lines);
                Ok((lines, None, guide_hint))
            }
        }
    }

    async fn fetch_guide(&self, url: &str) -> anyhow::Result<ParsedGuide> {
        let bytes = self.get_bytes(url).await?;
        let bytes = tokio::task::spawn_blocking(move || maybe_gunzip(bytes)).await??;
        let now = Utc::now();
        let (from, to) = (
            now - chrono::Duration::hours(6),
            now + chrono::Duration::days(15),
        );
        tokio::task::spawn_blocking(move || parse_guide(&bytes, from, to)).await?
    }

    /// Refreshes one tuner. Failures are recorded on the tuner and in the report, never panicked on.
    pub async fn refresh_tuner(&self, id: i64) -> RefreshReport {
        let _guard = self.refresh_lock.lock().await;
        let Ok(Some(t)) = self.store.tuner(id).await else {
            return RefreshReport {
                error: Some("no such tuner".into()),
                ..Default::default()
            };
        };
        let mut report = RefreshReport {
            tuner: t.name.clone(),
            ..Default::default()
        };
        let res = if t.kind == crate::virt::TUNER_KIND {
            self.sync_virtual(t.id).await.map(|(c, p)| {
                report.channels = c;
                report.programmes = p;
                None
            })
        } else {
            self.refresh_inner(&t, &mut report).await
        };
        let error = match res {
            Ok(guide_error) => guide_error,
            Err(e) => Some(e.to_string()),
        };
        report.error = error.clone();
        if let Some(e) = &error {
            tracing::warn!(tuner = %t.name, "refresh: {e}");
        } else {
            tracing::info!(tuner = %t.name, channels = report.channels, matched = report.matched, programmes = report.programmes, "refreshed");
        }
        let discovered = self.discovered.lock().unwrap().remove(&id);
        let _ = self
            .store
            .set_refresh_result(id, error.as_deref(), discovered)
            .await;
        report
    }

    /// Ok(Some(msg)): the lineup was stored but the guide could not be.
    async fn refresh_inner(
        &self,
        t: &Tuner,
        report: &mut RefreshReport,
    ) -> anyhow::Result<Option<String>> {
        let (lines, count, guide_hint) = self.fetch_lineup(t).await?;
        anyhow::ensure!(!lines.is_empty(), "the lineup is empty");
        if let Some(c) = count {
            self.discovered.lock().unwrap().insert(t.id, c);
        }
        let xmltv = t
            .xmltv_url
            .clone()
            .filter(|u| !u.trim().is_empty())
            .or(guide_hint)
            .or_else(|| {
                (t.kind == "hdhomerun").then(|| format!("{}/epg.xml", t.url.trim_end_matches('/')))
            });
        let (guide, guide_error) = match xmltv {
            Some(u) => match self.fetch_guide(&u).await {
                Ok(g) => (Some(g), None),
                Err(e) => (None, Some(format!("guide: {e}"))),
            },
            None => (None, None),
        };
        let lineup: Vec<LineupChannel> = lines
            .iter()
            .map(|l| LineupChannel {
                key: l.key.clone(),
                number: l.number.clone(),
                name: l.name.clone(),
            })
            .collect();
        let matched = guide
            .as_ref()
            .map(|g| match_channels(&lineup, &g.defs, &g.ids))
            .unwrap_or_default();
        let new: Vec<NewChannel> = lines
            .iter()
            .enumerate()
            .map(|(i, l)| NewChannel {
                key: l.key.clone(),
                number: l.number.clone(),
                name: l.name.clone(),
                logo: l.logo.clone().or_else(|| {
                    guide.as_ref().and_then(|g| {
                        matched
                            .get(&i)
                            .and_then(|m| g.defs.iter().find(|d| &d.id == m))
                            .and_then(|d| d.icon.clone())
                    })
                }),
                stream_url: l.url.clone(),
                hd: l.hd,
                group_title: l.group.clone(),
                guide_id: matched.get(&i).cloned(),
                sort_order: number_sort(&l.number, i),
            })
            .collect();
        let ids = self.store.replace_lineup(t.id, &new).await?;
        if t.kind == "hdhomerun" {
            let hints: Vec<ChannelHint> = lines
                .iter()
                .map(|l| ChannelHint {
                    key: l.key.clone(),
                    video_codec: l.video_codec.clone(),
                    audio_codec: l.audio_codec.clone(),
                    drm: l.drm,
                })
                .collect();
            if let Err(e) = self.store.set_channel_hints(t.id, &hints).await {
                tracing::warn!(tuner = %t.name, "storing the lineup's codec hints: {e}");
            }
        }
        report.channels = ids.len();
        report.matched = matched.len();
        if let Some(g) = &guide {
            let by_key: HashMap<&str, i64> = ids.iter().map(|(i, k)| (k.as_str(), *i)).collect();
            for (i, l) in lines.iter().enumerate() {
                let (Some(xml_id), Some(&cid)) = (matched.get(&i), by_key.get(l.key.as_str()))
                else {
                    continue;
                };
                if let Some(progs) = g.programmes.get(xml_id) {
                    let refs: Vec<&XmltvProgramme> = progs.iter().collect();
                    report.programmes += self.store.replace_guide(cid, &refs).await?;
                }
            }
        }
        Ok(guide_error)
    }

    /// Refreshes every enabled tuner (one after the other), then prunes old guide data.
    pub async fn refresh_all(&self) -> Vec<RefreshReport> {
        let mut out = vec![];
        for t in self.store.tuners().await.unwrap_or_default() {
            if t.enabled {
                out.push(self.refresh_tuner(t.id).await);
            }
        }
        if let Err(e) = self.store.prune_guide(self.settings.keep_guide_hours).await {
            tracing::warn!("pruning the guide: {e}");
        }
        if let Err(e) = self.store.prune_recordings().await {
            tracing::warn!("pruning recordings: {e}");
        }
        self.dvr_dirty
            .store(true, std::sync::atomic::Ordering::Relaxed);
        out
    }
}

pub fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .connect_timeout(Duration::from_secs(10))
        .user_agent("tachyon-livetv")
        .build()
        .expect("http client")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn guide_window_and_stops() {
        let xml = r#"<tv>
          <channel id="a"><display-name>A</display-name></channel>
          <programme start="20261209060000 +1100" stop="20261209070000 +1100" channel="a"><title>Old</title></programme>
          <programme start="20261209200000 +1100" channel="a"><title>Now</title></programme>
          <programme start="20261209210000 +1100" channel="a"><title>Later</title></programme>
          <programme start="20270301210000 +1100" channel="a"><title>Far future</title></programme>
        </tv>"#;
        let now = Utc.with_ymd_and_hms(2026, 12, 9, 9, 30, 0).unwrap(); // 20:30 +1100
        let g = parse_guide(
            xml.as_bytes(),
            now - chrono::Duration::hours(6),
            now + chrono::Duration::days(15),
        )
        .unwrap();
        let a = &g.programmes["a"];
        assert_eq!(
            a.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(),
            ["Now", "Later"],
            "Old ended > 6h ago, Far future is out of range"
        );
        assert_eq!(a[0].stop, Some(a[1].start));
        assert_eq!(a[1].stop, Some(a[1].start + chrono::Duration::minutes(30)));
        assert!(g.ids.contains("a"));
    }

    #[test]
    fn duplicate_keys_become_unique() {
        let mk = |k: &str| Line {
            key: k.into(),
            number: "1".into(),
            name: "n".into(),
            logo: None,
            url: "u".into(),
            hd: false,
            group: None,
            video_codec: None,
            audio_codec: None,
            drm: false,
        };
        let mut v = vec![mk("x"), mk("x"), mk("y"), mk("x")];
        unique_keys(&mut v);
        assert_eq!(
            v.iter().map(|l| l.key.as_str()).collect::<Vec<_>>(),
            ["x", "x#2", "y", "x#3"]
        );
    }

    #[test]
    fn gzip_guides_are_unpacked_and_plain_ones_pass() {
        use std::io::Write;
        let mut e = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
        e.write_all(b"<tv></tv>").unwrap();
        let gz = bytes::Bytes::from(e.finish().unwrap());
        assert_eq!(&maybe_gunzip(gz).unwrap()[..], b"<tv></tv>");
        assert_eq!(
            &maybe_gunzip(bytes::Bytes::from_static(b"<tv/>")).unwrap()[..],
            b"<tv/>"
        );
    }

    #[test]
    fn repeated_channels_are_dropped_within_a_tuner() {
        let mk = |k: &str, u: &str| Line {
            key: k.into(),
            number: "1".into(),
            name: "n".into(),
            logo: None,
            url: u.into(),
            hd: false,
            group: None,
            video_codec: None,
            audio_codec: None,
            drm: false,
        };
        let mut v = vec![mk("a", "u1"), mk("a", "u1"), mk("a", "u2"), mk("b", "u1")];
        dedupe_exact(&mut v);
        assert_eq!(v.len(), 3);
    }
}
