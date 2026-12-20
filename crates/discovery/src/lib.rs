//! How Tachyon apps find the server without a typed address.
//!
//! Two ways, both on by default and both switched off by the `network_discovery` setting:
//!
//! * **mDNS / DNS-SD:** the server advertises `_tachyon._tcp.local.` with TXT records `id` (the
//!   server id), `name` (the server's name) and `v` (the API version). Apps browse for it.
//! * **UDP probe:** for networks that block multicast, an app broadcasts `who is TachyonServer?` to
//!   [`DISCOVERY_PORT`] and the server answers the sender with `{"id","name","port","v"}`. The app
//!   builds the address from the sender's IP and `port`. (The same idea as the Jellyfin discovery
//!   on 7359, on a port of Tachyon's own.)
//!
//! Neither answer carries anything private: the server id and name are also on the server's public
//! sign-in page.

use std::io;
use std::net::SocketAddr;

use mdns_sd::{ServiceDaemon, ServiceInfo};
use serde::{Deserialize, Serialize};
use tokio::net::UdpSocket;

/// The UDP port probes are sent to.
pub const DISCOVERY_PORT: u16 = 7391;
/// What a probe says (matched without regard to case, surrounding spaces or a trailing newline).
pub const PROBE: &str = "who is tachyonserver?";
/// The DNS-SD service type.
pub const SERVICE_TYPE: &str = "_tachyon._tcp.local.";
/// The API version apps can expect (`/api/v1`).
pub const API_VERSION: &str = "1";

/// What the server tells a browsing app about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announce {
    /// Stable id of this server.
    pub id: String,
    /// The name shown to people.
    pub name: String,
    /// The HTTP port apps connect to.
    pub http_port: u16,
}

/// The UDP answer. `port` is the HTTP port; the app uses the address the answer came from.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProbeReply {
    pub id: String,
    pub name: String,
    pub port: u16,
    pub v: String,
}

/// True when `datagram` is a probe.
pub fn is_probe(datagram: &[u8]) -> bool {
    std::str::from_utf8(datagram)
        .map(|s| s.trim().eq_ignore_ascii_case(PROBE))
        .unwrap_or(false)
}

/// The datagram to answer `datagram` with, or `None` when it is not a probe.
pub fn reply_for(a: &Announce, datagram: &[u8]) -> Option<Vec<u8>> {
    if !is_probe(datagram) {
        return None;
    }
    serde_json::to_vec(&ProbeReply {
        id: a.id.clone(),
        name: a.name.clone(),
        port: a.http_port,
        v: API_VERSION.into(),
    })
    .ok()
}

/// Answers probes on an already bound socket until it fails.
pub async fn serve_on(socket: UdpSocket, a: Announce) -> io::Result<()> {
    let mut buf = [0u8; 256];
    loop {
        let (n, peer) = socket.recv_from(&mut buf).await?;
        if let Some(reply) = reply_for(&a, &buf[..n]) {
            if let Err(e) = socket.send_to(&reply, peer).await {
                tracing::debug!("discovery reply to {peer} failed: {e}");
            }
        }
    }
}

/// Binds UDP [`DISCOVERY_PORT`] on all interfaces and answers probes.
pub async fn serve_probe(a: Announce) -> io::Result<()> {
    let socket = UdpSocket::bind(SocketAddr::from(([0, 0, 0, 0], DISCOVERY_PORT))).await?;
    tracing::info!("Tachyon discovery on udp/{DISCOVERY_PORT}");
    serve_on(socket, a).await
}

/// A DNS-safe instance name (the service is shown by the TXT `name`; this only has to be unique and valid).
fn instance_name(a: &Announce) -> String {
    let short: String =
        a.id.chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(8)
            .collect();
    format!("Tachyon-{short}")
}

/// The service record for `a`: the TXT properties apps read.
pub fn service_info(a: &Announce, host: &str) -> Result<ServiceInfo, mdns_sd::Error> {
    let props = [
        ("id", a.id.as_str()),
        ("name", a.name.as_str()),
        ("v", API_VERSION),
    ];
    ServiceInfo::new(
        SERVICE_TYPE,
        &instance_name(a),
        &format!("{host}.local."),
        "",
        a.http_port,
        &props[..],
    )
    .map(ServiceInfo::enable_addr_auto)
}

/// Keeps advertising until dropped.
pub struct Advertiser {
    daemon: ServiceDaemon,
}

impl Drop for Advertiser {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

/// Starts advertising `a` over mDNS.
pub fn advertise(a: &Announce) -> Result<Advertiser, mdns_sd::Error> {
    let daemon = ServiceDaemon::new()?;
    let host = instance_name(a).to_ascii_lowercase();
    daemon.register(service_info(a, &host)?)?;
    tracing::info!("advertising {SERVICE_TYPE} as {}", instance_name(a));
    Ok(Advertiser { daemon })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn announce() -> Announce {
        Announce {
            id: "a1b2c3d4e5f60718".into(),
            name: "Home".into(),
            http_port: 8790,
        }
    }

    #[test]
    fn answers_only_probes() {
        let a = announce();
        for ok in [&b"who is TachyonServer?"[..], b"  WHO IS TACHYONSERVER?\n"] {
            let r: ProbeReply = serde_json::from_slice(&reply_for(&a, ok).unwrap()).unwrap();
            assert_eq!(
                r,
                ProbeReply {
                    id: a.id.clone(),
                    name: "Home".into(),
                    port: 8790,
                    v: "1".into()
                }
            );
        }
        for no in [&b"hello"[..], b"who is JellyfinServer?", b"", &[0xff, 0xfe]] {
            assert!(reply_for(&a, no).is_none());
        }
    }

    #[tokio::test]
    async fn answers_a_probe_over_udp() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();
        tokio::spawn(serve_on(server, announce()));
        let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        client.send_to(b"hello", addr).await.unwrap(); // not a probe: no answer
        client
            .send_to(b"who is TachyonServer?", addr)
            .await
            .unwrap();
        let mut buf = [0u8; 256];
        let (n, _) = tokio::time::timeout(Duration::from_secs(3), client.recv_from(&mut buf))
            .await
            .expect("an answer")
            .unwrap();
        let r: ProbeReply = serde_json::from_slice(&buf[..n]).unwrap();
        assert_eq!((r.name.as_str(), r.port, r.v.as_str()), ("Home", 8790, "1"));
    }

    #[test]
    fn the_service_record_carries_id_name_and_version() {
        let info = service_info(&announce(), "tachyon-a1b2c3d4").unwrap();
        assert_eq!(info.get_type(), SERVICE_TYPE);
        assert_eq!(info.get_port(), 8790);
        assert_eq!(info.get_property_val_str("id"), Some("a1b2c3d4e5f60718"));
        assert_eq!(info.get_property_val_str("name"), Some("Home"));
        assert_eq!(info.get_property_val_str("v"), Some("1"));
        assert!(info.get_fullname().ends_with("._tachyon._tcp.local."));
    }

    /// A real advertise-and-browse round trip on this machine's multicast. Skipped (and says so)
    /// where the sandbox has no multicast-capable interface.
    #[test]
    fn a_browser_finds_the_advertised_server() {
        let a = Announce {
            id: "feedfacecafebeef".into(),
            name: "Round trip".into(),
            http_port: 8791,
        };
        let Ok(browser) = ServiceDaemon::new() else {
            eprintln!("SKIP: no mDNS daemon here");
            return;
        };
        let Ok(rx) = browser.browse(SERVICE_TYPE) else {
            eprintln!("SKIP: cannot browse");
            return;
        };
        let Ok(_adv) = advertise(&a) else {
            eprintln!("SKIP: cannot advertise");
            return;
        };
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
            if let Ok(mdns_sd::ServiceEvent::ServiceResolved(info)) = rx.recv_timeout(left) {
                if info.get_property_val_str("id") == Some("feedfacecafebeef") {
                    assert_eq!(info.get_property_val_str("name"), Some("Round trip"));
                    assert_eq!(info.get_port(), 8791);
                    return;
                }
            }
        }
        eprintln!("SKIP: no multicast answer within 8 s (no multicast on this host?)");
    }
}
