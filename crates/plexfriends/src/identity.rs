//! Who Tachyon says it is to plex.tv and to friends' servers: always Tachyon, never an official
//! Plex client (that was decided explicitly). The client identifier is Tachyon's own, generated
//! once and kept in the settings.

pub const PRODUCT: &str = "Tachyon";
pub const PLATFORM: &str = "Tachyon Media Server";

#[derive(Debug, Clone)]
pub struct Identity {
    /// `X-Plex-Client-Identifier`: Tachyon's own, stable across restarts.
    pub client_id: String,
    pub version: String,
}

impl Identity {
    pub fn new(client_id: impl Into<String>) -> Self {
        Self {
            client_id: client_id.into(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
        }
    }

    /// A fresh identifier, `tachyon-` and 16 random bytes in hex.
    pub fn generate_client_id() -> String {
        format!("tachyon-{}", hex::encode(rand::random::<[u8; 16]>()))
    }

    /// The device name a friend sees in their server's dashboard: `Tachyon (<server name>)`.
    pub fn device_name(server_name: &str) -> String {
        format!("Tachyon ({server_name})")
    }

    /// The headers every request to plex.tv or a friend's server carries.
    pub fn headers(&self, device_name: &str, token: Option<&str>) -> Vec<(&'static str, String)> {
        let mut h = vec![
            ("X-Plex-Product", PRODUCT.to_owned()),
            ("X-Plex-Version", self.version.clone()),
            ("X-Plex-Client-Identifier", self.client_id.clone()),
            ("X-Plex-Device-Name", device_name.to_owned()),
            ("X-Plex-Platform", PLATFORM.to_owned()),
            ("Accept", "application/json".to_owned()),
        ];
        if let Some(t) = token.filter(|t| !t.is_empty()) {
            h.push(("X-Plex-Token", t.to_owned()));
        }
        h
    }

    /// The same identification as query parameters (the transcoder reads them from the query).
    pub fn query(&self, device_name: &str) -> Vec<(&'static str, String)> {
        vec![
            ("X-Plex-Product", PRODUCT.to_owned()),
            ("X-Plex-Version", self.version.clone()),
            ("X-Plex-Client-Identifier", self.client_id.clone()),
            ("X-Plex-Device-Name", device_name.to_owned()),
            ("X-Plex-Platform", PLATFORM.to_owned()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_as_tachyon_never_as_plex() {
        let id = Identity::new("tachyon-abc");
        let h = id.headers(&Identity::device_name("Sam's Plex"), Some("tok"));
        let get = |k: &str| h.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("X-Plex-Product"), Some("Tachyon"));
        assert_eq!(get("X-Plex-Client-Identifier"), Some("tachyon-abc"));
        assert_eq!(get("X-Plex-Device-Name"), Some("Tachyon (Sam's Plex)"));
        assert_eq!(get("X-Plex-Token"), Some("tok"));
        assert!(h
            .iter()
            .all(|(_, v)| !v.contains("Plex Web") && !v.contains("Plex for")));
        assert!(Identity::generate_client_id().starts_with("tachyon-"));
        assert_ne!(
            Identity::generate_client_id(),
            Identity::generate_client_id()
        );
    }
}
