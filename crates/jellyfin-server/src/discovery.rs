//! UDP auto-discovery on port 7359: clients broadcast `who is JellyfinServer?` and the server
//! answers the sender with `{"Address","Id","Name"}`.

use std::io;
use std::net::{IpAddr, SocketAddr, UdpSocket as StdUdp};

use tachyon_jellyfin_api::discovery::{is_discovery_request, ServerDiscoveryInfo, DISCOVERY_PORT};
use tokio::net::UdpSocket;

#[derive(Debug, Clone)]
pub struct DiscoveryConfig {
    /// Server id (32 hex).
    pub id: String,
    pub name: String,
    /// The HTTP port clients should connect to.
    pub http_port: u16,
    /// A fixed base URL (reverse proxy, public name) used instead of the LAN address.
    pub address_override: Option<String>,
}

/// The local address the OS would use to reach `peer`: on a multi-homed host that is the address
/// on the interface that received the probe, which is the one the client can reach.
pub fn local_ip_for(peer: IpAddr) -> Option<IpAddr> {
    let bind: SocketAddr = if peer.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    }
    .parse()
    .ok()?;
    let s = StdUdp::bind(bind).ok()?;
    s.connect(SocketAddr::new(peer, 9)).ok()?;
    s.local_addr().ok().map(|a| a.ip())
}

/// The datagram to answer a probe from `peer` with, or `None` when it is not a probe.
pub fn reply_for(cfg: &DiscoveryConfig, datagram: &[u8], peer: IpAddr) -> Option<Vec<u8>> {
    if !is_discovery_request(datagram) {
        return None;
    }
    let address = match &cfg.address_override {
        Some(a) => a.clone(),
        None => format!("http://{}:{}", local_ip_for(peer)?, cfg.http_port),
    };
    serde_json::to_vec(&ServerDiscoveryInfo {
        address,
        id: cfg.id.clone(),
        name: cfg.name.clone(),
        endpoint_address: None,
    })
    .ok()
}

/// Answers probes on an already bound socket until it fails.
pub async fn serve_on(socket: UdpSocket, cfg: DiscoveryConfig) -> io::Result<()> {
    let mut buf = [0u8; 1024];
    loop {
        let (n, peer) = socket.recv_from(&mut buf).await?;
        if let Some(reply) = reply_for(&cfg, &buf[..n], peer.ip()) {
            if let Err(e) = socket.send_to(&reply, peer).await {
                tracing::debug!("discovery reply to {peer} failed: {e}");
            }
        }
    }
}

/// Binds UDP 7359 on all interfaces and answers probes.
pub async fn serve(cfg: DiscoveryConfig) -> io::Result<()> {
    let socket = UdpSocket::bind(("0.0.0.0", DISCOVERY_PORT)).await?;
    tracing::info!("Jellyfin discovery on udp/{DISCOVERY_PORT}");
    serve_on(socket, cfg).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn cfg() -> DiscoveryConfig {
        DiscoveryConfig {
            id: "a".repeat(32),
            name: "tachyon".into(),
            http_port: 8790,
            address_override: None,
        }
    }

    #[test]
    fn replies_only_to_probes() {
        let peer: IpAddr = "127.0.0.1".parse().unwrap();
        let r = reply_for(&cfg(), b"Who is JellyfinServer?", peer).unwrap();
        let info: ServerDiscoveryInfo = serde_json::from_slice(&r).unwrap();
        assert_eq!(info.address, "http://127.0.0.1:8790");
        assert_eq!((info.id.len(), info.name.as_str()), (32, "tachyon"));
        assert!(reply_for(&cfg(), b"hello", peer).is_none());
        let fixed = DiscoveryConfig {
            address_override: Some("https://tv.example.com".into()),
            ..cfg()
        };
        let info: ServerDiscoveryInfo =
            serde_json::from_slice(&reply_for(&fixed, b"who is jellyfinserver?", peer).unwrap())
                .unwrap();
        assert_eq!(info.address, "https://tv.example.com");
    }

    #[tokio::test]
    async fn answers_over_udp() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = server.local_addr().unwrap();
        tokio::spawn(serve_on(server, cfg()));
        let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        client
            .send_to(b"who is JellyfinServer?", addr)
            .await
            .unwrap();
        let mut buf = [0u8; 1024];
        let (n, _) = tokio::time::timeout(Duration::from_secs(3), client.recv_from(&mut buf))
            .await
            .expect("reply")
            .unwrap();
        let info: ServerDiscoveryInfo = serde_json::from_slice(&buf[..n]).unwrap();
        assert_eq!(info.name, "tachyon");
        assert!(info.address.starts_with("http://127.0.0.1:"));
    }
}
