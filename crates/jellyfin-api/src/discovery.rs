//! UDP auto-discovery. Clients broadcast the ASCII text `who is JellyfinServer?`
//! to UDP port 7359 (Swiftfin and the Kotlin SDK: 255.255.255.255 and per-interface
//! broadcast addresses). The server replies unicast to the sender with a JSON object.

use serde::{Deserialize, Serialize};

pub const DISCOVERY_PORT: u16 = 7359;
pub const DISCOVERY_MESSAGE: &str = "who is JellyfinServer?";

/// True if a received datagram is a discovery probe (server matches case-insensitively
/// anywhere in the text).
pub fn is_discovery_request(datagram: &[u8]) -> bool {
    String::from_utf8_lossy(datagram)
        .to_ascii_lowercase()
        .contains(&DISCOVERY_MESSAGE.to_ascii_lowercase())
}

/// Reply body. `Address` is the base URL a client should use (`http://192.168.1.5:8096`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub struct ServerDiscoveryInfo {
    pub address: String,
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint_address: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_probe() {
        assert!(is_discovery_request(b"who is JellyfinServer?"));
        assert!(is_discovery_request(b"WHO IS JELLYFINSERVER?\n"));
        assert!(!is_discovery_request(b"hello"));
        assert!(!is_discovery_request(&[0xff, 0xfe]));
    }

    #[test]
    fn reply_shape() {
        let r = ServerDiscoveryInfo {
            address: "http://192.168.1.5:8096".into(),
            id: "a".repeat(32),
            name: "Tachyon".into(),
            endpoint_address: None,
        };
        let j = serde_json::to_string(&r).unwrap();
        assert!(j.starts_with("{\"Address\":\"http://192.168.1.5:8096\""));
        assert!(!j.contains("EndpointAddress"));
        assert_eq!(serde_json::from_str::<ServerDiscoveryInfo>(&j).unwrap(), r);
    }
}
