//! Finding HDHomeRun devices on the LAN: the SiliconDust UDP discovery protocol (broadcast to
//! port 65001) and, as a fallback for networks that don't pass broadcasts (Docker bridge, VLANs),
//! a probe of `http://<ip>/discover.json`.
//!
//! Packet: `type (u16 BE) | payload length (u16 BE) | TLVs | CRC32 (u32 LE)` where the CRC covers
//! everything before it. A TLV is `tag (u8) | length (1 byte, or 2 bytes when >= 128) | value`.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use serde::Serialize;

pub const DISCOVER_PORT: u16 = 65001;
pub const TYPE_DISCOVER_REQ: u16 = 0x0002;
pub const TYPE_DISCOVER_RPY: u16 = 0x0003;
pub const TAG_DEVICE_TYPE: u8 = 0x01;
pub const TAG_DEVICE_ID: u8 = 0x02;
pub const TAG_TUNER_COUNT: u8 = 0x10;
pub const TAG_LINEUP_URL: u8 = 0x27;
pub const TAG_BASE_URL: u8 = 0x2A;
pub const DEVICE_TYPE_TUNER: u32 = 0x0000_0001;
pub const DEVICE_WILDCARD: u32 = 0xFFFF_FFFF;

/// A device found on the network, not necessarily added yet.
#[derive(Debug, Clone, PartialEq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredDevice {
    pub device_id: String,
    pub base_url: String,
    pub lineup_url: String,
    pub tuner_count: Option<i32>,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub name: Option<String>,
    /// `udp` or `http`.
    pub found_by: &'static str,
    /// A tuner with this address is already set up.
    pub added: bool,
}

/// Standard CRC-32 (IEEE, reflected, as zlib).
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn push_tlv(out: &mut Vec<u8>, tag: u8, value: &[u8]) {
    out.push(tag);
    if value.len() < 128 {
        out.push(value.len() as u8);
    } else {
        out.push(0x80 | (value.len() & 0x7F) as u8);
        out.push((value.len() >> 7) as u8);
    }
    out.extend_from_slice(value);
}

fn seal(kind: u16, payload: &[u8]) -> Vec<u8> {
    let mut p = Vec::with_capacity(payload.len() + 8);
    p.extend_from_slice(&kind.to_be_bytes());
    p.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    p.extend_from_slice(payload);
    let crc = crc32(&p);
    p.extend_from_slice(&crc.to_le_bytes());
    p
}

/// The discover request for tuner devices with any id.
pub fn build_discover_request(device_type: u32, device_id: u32) -> Vec<u8> {
    let mut payload = vec![];
    push_tlv(&mut payload, TAG_DEVICE_TYPE, &device_type.to_be_bytes());
    push_tlv(&mut payload, TAG_DEVICE_ID, &device_id.to_be_bytes());
    seal(TYPE_DISCOVER_REQ, &payload)
}

/// What a discover reply says.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DiscoverReply {
    pub device_type: Option<u32>,
    pub device_id: Option<u32>,
    pub tuner_count: Option<u8>,
    pub base_url: Option<String>,
    pub lineup_url: Option<String>,
}

impl DiscoverReply {
    pub fn device_id_hex(&self) -> Option<String> {
        self.device_id.map(|i| format!("{i:08X}"))
    }
}

/// Parses a reply datagram; `None` when it is not a valid discover reply (short, bad CRC, other type).
pub fn parse_discover_reply(data: &[u8]) -> Option<DiscoverReply> {
    if data.len() < 8 {
        return None;
    }
    let (body, crc) = data.split_at(data.len() - 4);
    if crc32(body) != u32::from_le_bytes(crc.try_into().ok()?) {
        return None;
    }
    let kind = u16::from_be_bytes([body[0], body[1]]);
    let len = u16::from_be_bytes([body[2], body[3]]) as usize;
    if kind != TYPE_DISCOVER_RPY || body.len() != 4 + len {
        return None;
    }
    let mut r = DiscoverReply::default();
    let mut p = &body[4..];
    while p.len() >= 2 {
        let tag = p[0];
        let (vlen, hdr) = if p[1] & 0x80 != 0 {
            if p.len() < 3 {
                return None;
            }
            (((p[1] & 0x7F) as usize) | ((p[2] as usize) << 7), 3)
        } else {
            (p[1] as usize, 2)
        };
        let v = p.get(hdr..hdr + vlen)?;
        let text = || {
            String::from_utf8_lossy(v)
                .trim_end_matches('\0')
                .to_string()
        };
        match tag {
            TAG_DEVICE_TYPE if v.len() == 4 => {
                r.device_type = Some(u32::from_be_bytes(v.try_into().ok()?))
            }
            TAG_DEVICE_ID if v.len() == 4 => {
                r.device_id = Some(u32::from_be_bytes(v.try_into().ok()?))
            }
            TAG_TUNER_COUNT if v.len() == 1 => r.tuner_count = Some(v[0]),
            TAG_LINEUP_URL => r.lineup_url = Some(text()),
            TAG_BASE_URL => r.base_url = Some(text()),
            _ => {}
        }
        p = &p[hdr + vlen..];
    }
    Some(r)
}

/// Turns a reply from `from` into a device (base URL defaults to the sender's address).
pub fn reply_to_device(r: &DiscoverReply, from: Ipv4Addr) -> Option<DiscoverDevice> {
    if r.device_type.is_some_and(|t| t != DEVICE_TYPE_TUNER) {
        return None;
    }
    let base = r
        .base_url
        .clone()
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| format!("http://{from}"));
    let base = base.trim_end_matches('/').to_string();
    let lineup = r
        .lineup_url
        .clone()
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| format!("{base}/lineup.json"));
    Some(DiscoverDevice {
        device_id: r.device_id_hex()?,
        base_url: base,
        lineup_url: lineup,
        tuner_count: r.tuner_count.map(i32::from).filter(|n| *n > 0),
    })
}

/// A device straight from a UDP reply.
#[derive(Debug, Clone, PartialEq)]
pub struct DiscoverDevice {
    pub device_id: String,
    pub base_url: String,
    pub lineup_url: String,
    pub tuner_count: Option<i32>,
}

/// Broadcasts a discover request and collects replies for `wait`.
pub async fn udp_discover(wait: Duration) -> anyhow::Result<Vec<DiscoverDevice>> {
    let sock = tokio::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    sock.set_broadcast(true)?;
    let req = build_discover_request(DEVICE_TYPE_TUNER, DEVICE_WILDCARD);
    sock.send_to(&req, SocketAddr::from((Ipv4Addr::BROADCAST, DISCOVER_PORT)))
        .await?;
    let mut found: Vec<DiscoverDevice> = vec![];
    let deadline = tokio::time::Instant::now() + wait;
    let mut buf = [0u8; 2048];
    loop {
        match tokio::time::timeout_at(deadline, sock.recv_from(&mut buf)).await {
            Err(_) => break,
            Ok(Err(_)) => break,
            Ok(Ok((n, SocketAddr::V4(from)))) => {
                if let Some(d) =
                    parse_discover_reply(&buf[..n]).and_then(|r| reply_to_device(&r, *from.ip()))
                {
                    if !found.iter().any(|f| f.device_id == d.device_id) {
                        found.push(d);
                    }
                }
            }
            Ok(Ok(_)) => {}
        }
    }
    Ok(found)
}

/// Fills in model, firmware and name from `/discover.json` (and the tuner count when the UDP reply had none).
pub async fn enrich(
    http: &reqwest::Client,
    d: DiscoverDevice,
    found_by: &'static str,
) -> DiscoveredDevice {
    let mut out = DiscoveredDevice {
        device_id: d.device_id,
        base_url: d.base_url.clone(),
        lineup_url: d.lineup_url,
        tuner_count: d.tuner_count,
        found_by,
        ..Default::default()
    };
    let body = async {
        http.get(format!("{}/discover.json", d.base_url))
            .timeout(Duration::from_secs(3))
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?
            .text()
            .await
            .ok()
    }
    .await;
    if let Some(info) = body.and_then(|b| crate::hdhr::parse_discover(&b).ok()) {
        out.model = info.model;
        out.firmware = info.firmware;
        out.name = info.friendly_name;
        out.tuner_count = out.tuner_count.or(info.tuner_count);
        if let Some(id) = info.device_id.filter(|i| !i.is_empty()) {
            out.device_id = id;
        }
    }
    out
}

/// Probes `http://<ip>/discover.json` (the address may carry a port).
pub async fn http_probe(http: &reqwest::Client, addr: &str) -> Option<DiscoveredDevice> {
    let addr = addr
        .trim()
        .trim_start_matches("http://")
        .trim_end_matches('/');
    if addr.is_empty() || addr.contains(['/', ' ']) {
        return None;
    }
    let base = format!("http://{addr}");
    let body = http
        .get(format!("{base}/discover.json"))
        .timeout(Duration::from_secs(3))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .text()
        .await
        .ok()?;
    let info = crate::hdhr::parse_discover(&body).ok()?;
    let id = info.device_id.clone().filter(|i| !i.is_empty())?;
    Some(DiscoveredDevice {
        device_id: id,
        base_url: info
            .base_url
            .clone()
            .map(|b| b.trim_end_matches('/').to_string())
            .filter(|b| b.starts_with("http"))
            .unwrap_or(base.clone()),
        lineup_url: info
            .lineup_url
            .clone()
            .unwrap_or_else(|| format!("{base}/lineup.json")),
        tuner_count: info.tuner_count,
        model: info.model,
        firmware: info.firmware,
        name: info.friendly_name,
        found_by: "http",
        added: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn discover_request_bytes() {
        let p = build_discover_request(DEVICE_TYPE_TUNER, DEVICE_WILDCARD);
        // type 0x0002, length 12, tag 1 len 4 value 1, tag 2 len 4 value ffffffff, CRC32 little-endian
        let body = [
            0x00, 0x02, 0x00, 0x0c, 0x01, 0x04, 0x00, 0x00, 0x00, 0x01, 0x02, 0x04, 0xff, 0xff,
            0xff, 0xff,
        ];
        assert_eq!(&p[..16], &body);
        assert_eq!(p.len(), 20);
        assert_eq!(&p[16..], &crc32(&body).to_le_bytes());
    }

    /// A reply as a FLEX 4K would send it, built by hand.
    fn reply(extra: &[u8]) -> Vec<u8> {
        let mut payload = vec![
            0x01, 0x04, 0, 0, 0, 1, 0x02, 0x04, 0x10, 0x80, 0xAB, 0xCD, 0x10, 0x01, 0x04,
        ];
        let url = b"http://192.168.1.50:80";
        payload.push(TAG_BASE_URL);
        payload.push(url.len() as u8);
        payload.extend_from_slice(url);
        let lu = b"http://192.168.1.50:80/lineup.json";
        payload.push(TAG_LINEUP_URL);
        payload.push(lu.len() as u8);
        payload.extend_from_slice(lu);
        payload.extend_from_slice(extra);
        seal(TYPE_DISCOVER_RPY, &payload)
    }

    #[test]
    fn parses_a_reply() {
        let r = parse_discover_reply(&reply(&[])).unwrap();
        assert_eq!(r.device_id_hex().as_deref(), Some("1080ABCD"));
        assert_eq!((r.device_type, r.tuner_count), (Some(1), Some(4)));
        assert_eq!(r.base_url.as_deref(), Some("http://192.168.1.50:80"));
        assert_eq!(
            r.lineup_url.as_deref(),
            Some("http://192.168.1.50:80/lineup.json")
        );
        let d = reply_to_device(&r, Ipv4Addr::new(192, 168, 1, 50)).unwrap();
        assert_eq!((d.device_id.as_str(), d.tuner_count), ("1080ABCD", Some(4)));
    }

    #[test]
    fn long_values_and_unknown_tags_are_skipped() {
        let mut extra = vec![0x7F, 0x80 | (200 & 0x7F) as u8, (200 >> 7) as u8];
        extra.extend(std::iter::repeat_n(b'x', 200));
        let r = parse_discover_reply(&reply(&extra)).unwrap();
        assert_eq!(r.tuner_count, Some(4));
    }

    #[test]
    fn rejects_bad_packets() {
        let mut bad = reply(&[]);
        let n = bad.len();
        bad[n - 1] ^= 0xFF;
        assert!(parse_discover_reply(&bad).is_none(), "bad CRC");
        assert!(
            parse_discover_reply(&build_discover_request(1, 2)).is_none(),
            "a request is not a reply"
        );
        assert!(parse_discover_reply(&[0, 3, 0]).is_none());
        let mut storage = vec![0x01, 0x04, 0, 0, 0, 5, 0x02, 0x04, 0, 0, 0, 1];
        storage.extend_from_slice(&[]);
        let r = parse_discover_reply(&seal(TYPE_DISCOVER_RPY, &storage)).unwrap();
        assert!(
            reply_to_device(&r, Ipv4Addr::LOCALHOST).is_none(),
            "not a tuner device"
        );
        let r = parse_discover_reply(&seal(
            TYPE_DISCOVER_RPY,
            &[0x01, 0x04, 0, 0, 0, 1, 0x02, 0x04, 0, 0, 0, 1],
        ))
        .unwrap();
        let d = reply_to_device(&r, Ipv4Addr::new(10, 0, 0, 9)).unwrap();
        assert_eq!(
            (d.base_url.as_str(), d.lineup_url.as_str()),
            ("http://10.0.0.9", "http://10.0.0.9/lineup.json")
        );
    }
}
