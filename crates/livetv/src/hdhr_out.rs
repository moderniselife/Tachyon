//! HDHomeRun-compatible output for the built-in channels, so Plex DVR, Jellyfin and anything
//! else that speaks HDHomeRun can use them while the web app and the clients move over.
//! These are the JSON and XMLTV documents; the server mounts them (off by default) under
//! `/hdhr/<device key>/`.

use chrono::{DateTime, Utc};
use serde_json::{json, Value};

use crate::model::{Channel, Programme};

/// What `/hdhr/<key>/...` needs to build URLs and device ids.
#[derive(Debug, Clone)]
pub struct HdhrIdentity {
    /// `http://host:port/hdhr/<key>` (no trailing slash).
    pub base_url: String,
    pub device_id: String,
    pub friendly_name: String,
    pub tuner_count: usize,
}

/// An 8-hex-digit device id with a valid HDHomeRun checksum nibble, derived from the key.
pub fn device_id(key: &str) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(key.as_bytes());
    let mut id = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) & 0x00ff_ffff | 0x1000_0000;
    // the last nibble is a checksum over the first seven
    const LOOKUP: [u32; 16] = [
        0xA, 0x5, 0xF, 0x6, 0x7, 0xC, 0x1, 0xB, 0x9, 0x2, 0x8, 0xD, 0x4, 0x3, 0xE, 0x0,
    ];
    let mut checksum = 0u32;
    for n in 1..8 {
        checksum ^= LOOKUP[((id >> (4 * n)) & 0xF) as usize];
    }
    id = (id & 0xFFFF_FFF0) | checksum;
    format!("{id:08X}")
}

pub fn discover_json(i: &HdhrIdentity) -> Value {
    json!({
        "FriendlyName": i.friendly_name,
        "Manufacturer": "Silicondust",
        "ModelNumber": "HDTC-2US",
        "FirmwareName": "hdhomeruntc_atsc",
        "FirmwareVersion": "20200101",
        "DeviceID": i.device_id,
        "DeviceAuth": "tachyon",
        "TunerCount": i.tuner_count,
        "BaseURL": i.base_url,
        "LineupURL": format!("{}/lineup.json", i.base_url),
    })
}

pub fn lineup_status_json() -> Value {
    json!({ "ScanInProgress": 0, "ScanPossible": 1, "Source": "Cable", "SourceList": ["Cable"] })
}

/// The channel number a viewer asks for in `/auto/v<number>`.
pub fn guide_number(c: &Channel) -> String {
    c.number.clone()
}

pub fn lineup_json(i: &HdhrIdentity, channels: &[Channel]) -> Value {
    Value::Array(
        channels
            .iter()
            .filter(|c| c.enabled)
            .map(|c| {
                json!({
                    "GuideNumber": guide_number(c),
                    "GuideName": c.name,
                    "HD": 1,
                    "URL": format!("{}/auto/v{}", i.base_url, guide_number(c)),
                })
            })
            .collect(),
    )
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' => {}
            c => o.push(c),
        }
    }
    o
}

fn xmltv_time(t: DateTime<Utc>) -> String {
    t.format("%Y%m%d%H%M%S +0000").to_string()
}

/// XMLTV for the channels; a channel's id is its number (what the lineup's `GuideNumber` says).
pub fn xmltv(channels: &[Channel], programmes: &[Programme]) -> String {
    let mut s = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tv generator-info-name=\"tachyon\">\n",
    );
    for c in channels.iter().filter(|c| c.enabled) {
        s.push_str(&format!("  <channel id=\"{}\">\n    <display-name>{}</display-name>\n    <display-name>{}</display-name>\n", esc(&c.number), esc(&c.name), esc(&c.number)));
        if let Some(l) = c.logo.as_deref().filter(|l| l.starts_with("http")) {
            s.push_str(&format!("    <icon src=\"{}\"/>\n", esc(l)));
        }
        s.push_str("  </channel>\n");
    }
    for p in programmes {
        let Some(c) = channels.iter().find(|c| c.id == p.channel_id && c.enabled) else {
            continue;
        };
        s.push_str(&format!(
            "  <programme start=\"{}\" stop=\"{}\" channel=\"{}\">\n    <title>{}</title>\n",
            xmltv_time(p.start_at),
            xmltv_time(p.stop_at),
            esc(&c.number),
            esc(&p.title)
        ));
        if let Some(t) = &p.subtitle {
            s.push_str(&format!("    <sub-title>{}</sub-title>\n", esc(t)));
        }
        if let Some(d) = &p.description {
            s.push_str(&format!("    <desc>{}</desc>\n", esc(d)));
        }
        for cat in &p.categories {
            s.push_str(&format!("    <category>{}</category>\n", esc(cat)));
        }
        if let Some(e) = &p.episode_num {
            s.push_str(&format!(
                "    <episode-num system=\"onscreen\">{}</episode-num>\n",
                esc(e)
            ));
        }
        s.push_str("  </programme>\n");
    }
    s.push_str("</tv>\n");
    s
}

/// Constant-time comparison of the key in the URL with the configured one.
pub fn key_matches(given: &str, wanted: &str) -> bool {
    let (a, b) = (given.as_bytes(), wanted.as_bytes());
    let mut diff = a.len() ^ b.len();
    for i in 0..a.len().max(b.len()) {
        diff |= (a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0)) as usize;
    }
    diff == 0 && !wanted.is_empty()
}

/// A fresh device key: 32 random bytes in hex.
pub fn generate_key() -> String {
    hex::encode(rand::random::<[u8; 32]>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn ch(id: i64, number: &str, name: &str) -> Channel {
        Channel {
            id,
            tuner_id: 1,
            tuner_name: "Tachyon channels".into(),
            number: number.into(),
            name: name.into(),
            logo: Some("http://x/l.png".into()),
            hd: true,
            group_title: None,
            enabled: true,
            favourite: false,
            stream_url: "tachyon-channel://1".into(),
            drm: false,
            video_codec: None,
            audio_codec: None,
            network: None,
            categories: vec![],
            source_key: None,
            region: None,
            geo_blocked: false,
            language: None,
        }
    }

    fn prog(channel: i64, title: &str) -> Programme {
        Programme {
            id: 1,
            channel_id: channel,
            start_at: Utc.with_ymd_and_hms(2026, 12, 9, 20, 0, 0).unwrap(),
            stop_at: Utc.with_ymd_and_hms(2026, 12, 9, 20, 30, 0).unwrap(),
            title: title.into(),
            subtitle: Some("Pilot & more".into()),
            description: None,
            episode_num: Some("S01E01".into()),
            categories: vec!["Movie".into()],
            icon: None,
            is_new: false,
            is_premiere: false,
            recording_id: None,
            recording_state: None,
        }
    }

    fn ident() -> HdhrIdentity {
        HdhrIdentity {
            base_url: "http://h:8790/hdhr/KEY".into(),
            device_id: device_id("KEY"),
            friendly_name: "Tachyon channels".into(),
            tuner_count: 4,
        }
    }

    #[test]
    fn discover_and_lineup_point_at_the_keyed_base() {
        let d = discover_json(&ident());
        assert_eq!(d["BaseURL"], "http://h:8790/hdhr/KEY");
        assert_eq!(d["LineupURL"], "http://h:8790/hdhr/KEY/lineup.json");
        assert_eq!(d["TunerCount"], 4);
        let l = lineup_json(&ident(), &[ch(1, "7", "Seven"), ch(2, "9", "Nine")]);
        assert_eq!(l[0]["URL"], "http://h:8790/hdhr/KEY/auto/v7");
        assert_eq!(l[1]["GuideName"], "Nine");
        assert_eq!(lineup_status_json()["ScanInProgress"], 0);
    }

    #[test]
    fn the_device_id_is_stable_hex_with_eight_digits() {
        let id = device_id("KEY");
        assert_eq!(id.len(), 8);
        assert!(id.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(id, device_id("KEY"));
        assert_ne!(id, device_id("OTHER"));
    }

    #[test]
    fn xmltv_escapes_and_keys_programmes_by_number() {
        let x = xmltv(
            &[ch(1, "7", "Seven & Co")],
            &[prog(1, "A <b>"), prog(99, "Orphan")],
        );
        assert!(x.contains("<channel id=\"7\">") && x.contains("Seven &amp; Co"));
        assert!(x.contains(
            "start=\"20261209200000 +0000\" stop=\"20261209203000 +0000\" channel=\"7\""
        ));
        assert!(
            x.contains("<title>A &lt;b&gt;</title>")
                && x.contains("<sub-title>Pilot &amp; more</sub-title>")
        );
        assert!(x.contains("<category>Movie</category>") && !x.contains("Orphan"));
        assert!(
            crate::xmltv::parse_xmltv(x.as_bytes(), |_| {}).is_ok(),
            "our own parser reads it back"
        );
    }

    #[test]
    fn key_comparison() {
        assert!(key_matches("abc", "abc"));
        assert!(!key_matches("abd", "abc") && !key_matches("ab", "abc") && !key_matches("", ""));
        assert_eq!(generate_key().len(), 64);
    }
}
