//! plex.tv: the PIN sign-in flow, the account's resources (servers) and which connection to a
//! server to prefer.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::identity::Identity;

#[derive(Debug, thiserror::Error)]
pub enum AccountError {
    #[error("plex.tv request failed: {0}")]
    Http(String),
    #[error("plex.tv answered {0}")]
    Status(u16),
    #[error("bad plex.tv response: {0}")]
    Parse(String),
}

pub const PLEX_TV: &str = "https://plex.tv";
pub const CLIENTS_PLEX_TV: &str = "https://clients.plex.tv";
pub const AUTH_APP: &str = "https://app.plex.tv/auth";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    pub id: i64,
    pub code: String,
}

/// The link a person opens (on any device) to approve the PIN.
pub fn auth_url(client_id: &str, code: &str) -> String {
    const Q: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.');
    let enc = |s: &str| percent_encoding::utf8_percent_encode(s, Q).to_string();
    format!(
        "{AUTH_APP}#?clientID={}&code={}&context%5Bdevice%5D%5Bproduct%5D=Tachyon",
        enc(client_id),
        enc(code)
    )
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PinJson {
    id: i64,
    code: String,
    #[serde(default)]
    auth_token: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub address: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub uri: String,
    #[serde(default)]
    pub local: bool,
    #[serde(default)]
    pub relay: bool,
    #[serde(default, rename = "IPv6")]
    pub ipv6: bool,
}

impl Connection {
    pub fn https(&self) -> bool {
        self.uri.starts_with("https://")
    }
}

/// A device on the account that provides a server.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Resource {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub provides: String,
    #[serde(default)]
    pub owned: bool,
    #[serde(default)]
    pub access_token: Option<String>,
    #[serde(default)]
    pub client_identifier: String,
    /// For a shared server: who shares it.
    #[serde(default)]
    pub source_title: Option<String>,
    #[serde(default)]
    pub connections: Vec<Connection>,
}

impl Resource {
    pub fn is_server(&self) -> bool {
        self.provides.split(',').any(|p| p.trim() == "server")
    }
}

/// The servers among the account's resources. `owned == false` are the friends' servers.
pub fn parse_resources(body: &[u8]) -> Result<Vec<Resource>, AccountError> {
    let all: Vec<Resource> =
        serde_json::from_slice(body).map_err(|e| AccountError::Parse(e.to_string()))?;
    Ok(all
        .into_iter()
        .filter(|r| r.is_server() && !r.client_identifier.is_empty())
        .collect())
}

/// Connections in the order to try them: direct HTTPS first (a local one before a remote one),
/// then direct plain HTTP, relays last; IPv6 after IPv4 within each step.
pub fn order_connections(conns: &[Connection]) -> Vec<Connection> {
    let mut v: Vec<Connection> = conns
        .iter()
        .filter(|c| !c.uri.is_empty())
        .cloned()
        .collect();
    v.sort_by_key(|c| (c.relay, !c.https(), !c.local, c.ipv6));
    v.dedup_by(|a, b| a.uri == b.uri);
    v
}

#[derive(Clone)]
pub struct PlexTv {
    base: String,
    clients_base: String,
    identity: Identity,
    http: reqwest::Client,
}

impl PlexTv {
    pub fn new(identity: Identity) -> Self {
        Self::with_bases(identity, PLEX_TV, CLIENTS_PLEX_TV)
    }

    /// Tests point both at a mock.
    pub fn with_bases(identity: Identity, base: &str, clients_base: &str) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .connect_timeout(Duration::from_secs(8))
            .build()
            .expect("http client");
        Self {
            base: base.trim_end_matches('/').to_owned(),
            clients_base: clients_base.trim_end_matches('/').to_owned(),
            identity,
            http,
        }
    }

    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    fn req(
        &self,
        method: reqwest::Method,
        url: &str,
        token: Option<&str>,
    ) -> reqwest::RequestBuilder {
        let mut r = self.http.request(method, url);
        for (k, v) in self.identity.headers("Tachyon", token) {
            r = r.header(k, v);
        }
        r
    }

    async fn send(&self, r: reqwest::RequestBuilder) -> Result<bytes::Bytes, AccountError> {
        let res = r
            .send()
            .await
            .map_err(|e| AccountError::Http(e.without_url().to_string()))?;
        let status = res.status();
        if !status.is_success() {
            return Err(AccountError::Status(status.as_u16()));
        }
        res.bytes()
            .await
            .map_err(|e| AccountError::Http(e.without_url().to_string()))
    }

    /// `POST /api/v2/pins?strong=true`.
    pub async fn create_pin(&self) -> Result<Pin, AccountError> {
        let body = self
            .send(self.req(
                reqwest::Method::POST,
                &format!("{}/api/v2/pins?strong=true", self.base),
                None,
            ))
            .await?;
        let p: PinJson =
            serde_json::from_slice(&body).map_err(|e| AccountError::Parse(e.to_string()))?;
        Ok(Pin {
            id: p.id,
            code: p.code,
        })
    }

    /// `GET /api/v2/pins/{id}`: the account token once the person approved the PIN, else None.
    /// A short PIN (four characters) that a person types at plex.tv/link, for TVs and consoles.
    pub async fn create_short_pin(&self) -> Result<Pin, AccountError> {
        let body = self
            .send(self.req(
                reqwest::Method::POST,
                &format!("{}/api/v2/pins", self.base),
                None,
            ))
            .await?;
        let p: PinJson =
            serde_json::from_slice(&body).map_err(|e| AccountError::Parse(e.to_string()))?;
        Ok(Pin {
            id: p.id,
            code: p.code,
        })
    }

    pub async fn poll_pin(&self, pin: &Pin) -> Result<Option<String>, AccountError> {
        let url = format!("{}/api/v2/pins/{}?code={}", self.base, pin.id, pin.code);
        let body = self
            .send(self.req(reqwest::Method::GET, &url, None))
            .await?;
        let p: PinJson =
            serde_json::from_slice(&body).map_err(|e| AccountError::Parse(e.to_string()))?;
        Ok(p.auth_token.filter(|t| !t.is_empty()))
    }

    /// The account's user name, which also proves the token works.
    pub async fn username(&self, token: &str) -> Result<String, AccountError> {
        let body = self
            .send(self.req(
                reqwest::Method::GET,
                &format!("{}/api/v2/user", self.base),
                Some(token),
            ))
            .await?;
        let v: serde_json::Value =
            serde_json::from_slice(&body).map_err(|e| AccountError::Parse(e.to_string()))?;
        Ok(v.get("username")
            .or_else(|| v.get("title"))
            .and_then(|x| x.as_str())
            .unwrap_or_default()
            .to_owned())
    }

    /// `GET /api/v2/resources?includeHttps=1&includeRelay=1`.
    pub async fn resources(&self, token: &str) -> Result<Vec<Resource>, AccountError> {
        let url = format!(
            "{}/api/v2/resources?includeHttps=1&includeRelay=1",
            self.clients_base
        );
        let body = self
            .send(self.req(reqwest::Method::GET, &url, Some(token)))
            .await?;
        parse_resources(&body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RESOURCES: &str = r#"[
      {"name":"Sam's Plex","provides":"server","owned":false,"accessToken":"friend-token","clientIdentifier":"mach-sam","sourceTitle":"sam",
       "connections":[
         {"protocol":"https","address":"203.0.113.9","port":32400,"uri":"https://203-0-113-9.abc.plex.direct:32400","local":false,"relay":false,"IPv6":false},
         {"protocol":"https","address":"10.0.0.4","port":32400,"uri":"https://10-0-0-4.abc.plex.direct:32400","local":true,"relay":false,"IPv6":false},
         {"protocol":"https","address":"1.2.3.4","port":8443,"uri":"https://1-2-3-4.abc.plex.direct:8443","local":false,"relay":true,"IPv6":false},
         {"protocol":"http","address":"203.0.113.9","port":32400,"uri":"http://203.0.113.9:32400","local":false,"relay":false,"IPv6":false},
         {"protocol":"https","address":"2001:db8::1","port":32400,"uri":"https://2001-db8--1.abc.plex.direct:32400","local":false,"relay":false,"IPv6":true}]},
      {"name":"Mine","provides":"server","owned":true,"accessToken":"my-token","clientIdentifier":"mach-mine","connections":[]},
      {"name":"Living room TV","provides":"client,player","owned":true,"clientIdentifier":"tv","connections":[]},
      {"name":"No id","provides":"server","owned":false,"connections":[]}
    ]"#;

    #[test]
    fn resources_keep_servers_and_tell_owned_from_shared() {
        let rs = parse_resources(RESOURCES.as_bytes()).unwrap();
        assert_eq!(
            rs.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["Sam's Plex", "Mine"]
        );
        let sam = &rs[0];
        assert!(!sam.owned);
        assert_eq!(sam.access_token.as_deref(), Some("friend-token"));
        assert_eq!(sam.client_identifier, "mach-sam");
        assert_eq!(sam.source_title.as_deref(), Some("sam"));
        assert_eq!(sam.connections.len(), 5);
        assert!(sam.connections[4].ipv6 && sam.connections[2].relay && sam.connections[1].local);
        assert!(rs[1].owned);
    }

    #[test]
    fn connections_prefer_direct_https_then_http_and_relay_last() {
        let rs = parse_resources(RESOURCES.as_bytes()).unwrap();
        let uris: Vec<String> = order_connections(&rs[0].connections)
            .into_iter()
            .map(|c| c.uri)
            .collect();
        assert_eq!(
            uris,
            [
                "https://10-0-0-4.abc.plex.direct:32400",
                "https://203-0-113-9.abc.plex.direct:32400",
                "https://2001-db8--1.abc.plex.direct:32400",
                "http://203.0.113.9:32400",
                "https://1-2-3-4.abc.plex.direct:8443",
            ]
        );
    }

    #[test]
    fn the_auth_link_carries_the_client_id_and_code() {
        let u = auth_url("tachyon-1", "ABCD");
        assert!(u.starts_with("https://app.plex.tv/auth#?clientID=tachyon-1&code=ABCD"));
    }
}
