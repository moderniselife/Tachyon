//! Parsing and building the Jellyfin `Authorization` header, and finding the
//! access token across the places clients put it.
//!
//! Header shape (from jellyfin-sdk-kotlin and Swiftfin):
//! `MediaBrowser Client="Swiftfin", Device="Apple TV", DeviceId="abc", Version="1.0", Token="..."`
//! Values are percent-encoded; the server URL-decodes them (so `+` is a space).
//! Real servers only honour `X-Emby-Token`, `X-MediaBrowser-Token`, `api_key` and the
//! `Emby` scheme when "legacy authorization" is on; Tachyon accepts all of them.

use std::fmt::Write;

/// Fields of a parsed `MediaBrowser` authorization header. All are optional because
/// clients omit `Token` before login and some omit `Version`/`Device`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuthHeader {
    pub client: Option<String>,
    pub device: Option<String>,
    pub device_id: Option<String>,
    pub version: Option<String>,
    pub token: Option<String>,
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                let hex = std::str::from_utf8(&b[i + 1..i + 3])
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok());
                match hex {
                    Some(v) => {
                        out.push(v);
                        i += 2;
                    }
                    None => out.push(b'%'),
                }
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.trim().replace('\n', " ").bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Split `key="value", key2="value2"` the way Jellyfin does: commas inside double
/// quotes do not split, quotes are stripped, values are URL-decoded.
fn parse_parts(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut in_quotes = false;
    let mut start = 0;
    let mut key = String::new();
    let bytes = s.as_bytes();
    for (i, &c) in bytes.iter().enumerate() {
        match c {
            b'"' => in_quotes = !in_quotes,
            b',' if !in_quotes => {
                if start < i {
                    out.push((
                        key.clone(),
                        percent_decode(s[start..i].trim().trim_matches('"')),
                    ));
                    key.clear();
                }
                start = i + 1;
            }
            b'=' if !in_quotes && key.is_empty() => {
                key = s[start..i].trim().to_string();
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < s.len() {
        out.push((key, percent_decode(s[start..].trim().trim_matches('"'))));
    }
    out
}

/// Parse an `Authorization` (or legacy `X-Emby-Authorization`) header value.
/// Returns `None` when the scheme is not `MediaBrowser` or `Emby` (case-insensitive),
/// e.g. `Bearer ...` or `Basic ...`.
pub fn parse_authorization_header(value: &str) -> Option<AuthHeader> {
    let value = value.trim_start();
    let (scheme, rest) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("MediaBrowser") && !scheme.eq_ignore_ascii_case("Emby") {
        return None;
    }
    let mut h = AuthHeader::default();
    for (k, v) in parse_parts(rest) {
        let slot = match k.to_ascii_lowercase().as_str() {
            "client" => &mut h.client,
            "device" => &mut h.device,
            "deviceid" => &mut h.device_id,
            "version" => &mut h.version,
            "token" => &mut h.token,
            _ => continue,
        };
        *slot = Some(v);
    }
    Some(h)
}

impl AuthHeader {
    /// Build a header value the way jellyfin-sdk-kotlin does (order: Client, Version,
    /// DeviceId, Device, Token; empty fields skipped; values percent-encoded).
    pub fn to_header_value(&self) -> String {
        let fields = [
            ("Client", &self.client),
            ("Version", &self.version),
            ("DeviceId", &self.device_id),
            ("Device", &self.device),
            ("Token", &self.token),
        ];
        let parts: Vec<String> = fields
            .iter()
            .filter_map(|(k, v)| v.as_ref().map(|v| format!("{k}=\"{}\"", percent_encode(v))))
            .collect();
        format!("MediaBrowser {}", parts.join(", "))
    }
}

/// Find the access token for a request. Order: token in the `Authorization` header,
/// `X-Emby-Token`, `X-MediaBrowser-Token`, then query `ApiKey` / `api_key`
/// (query names are case-insensitive in ASP.NET, so `apikey` and `API_KEY` match too).
/// Empty values are skipped.
pub fn find_token(
    auth: Option<&AuthHeader>,
    x_emby_token: Option<&str>,
    x_mediabrowser_token: Option<&str>,
    query: &[(String, String)],
) -> Option<String> {
    let non_empty = |s: &str| (!s.is_empty()).then(|| s.to_string());
    auth.and_then(|a| a.token.as_deref().and_then(non_empty))
        .or_else(|| x_emby_token.and_then(non_empty))
        .or_else(|| x_mediabrowser_token.and_then(non_empty))
        .or_else(|| {
            query
                .iter()
                .find(|(k, v)| {
                    !v.is_empty() && matches!(k.to_ascii_lowercase().as_str(), "apikey" | "api_key")
                })
                .map(|(_, v)| v.clone())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sdk_style_header() {
        let h = parse_authorization_header(
            r#"MediaBrowser Client="Jellyfin Android", Version="2.6.0", DeviceId="a1b2", Device="Pixel%207", Token="tok123""#,
        )
        .unwrap();
        assert_eq!(h.client.as_deref(), Some("Jellyfin Android"));
        assert_eq!(h.device.as_deref(), Some("Pixel 7"));
        assert_eq!(h.device_id.as_deref(), Some("a1b2"));
        assert_eq!(h.version.as_deref(), Some("2.6.0"));
        assert_eq!(h.token.as_deref(), Some("tok123"));
    }

    #[test]
    fn comma_inside_quotes_and_no_token() {
        let h = parse_authorization_header(
            r#"mediabrowser Client="A, B", Device="Living Room", DeviceId="x""#,
        )
        .unwrap();
        assert_eq!(h.client.as_deref(), Some("A, B"));
        assert_eq!(h.token, None);
    }

    #[test]
    fn legacy_emby_scheme_and_unquoted_values() {
        let h = parse_authorization_header("Emby Client=Infuse,DeviceId=D1,Token=abc").unwrap();
        assert_eq!(h.client.as_deref(), Some("Infuse"));
        assert_eq!(h.device_id.as_deref(), Some("D1"));
        assert_eq!(h.token.as_deref(), Some("abc"));
    }

    #[test]
    fn rejects_other_schemes() {
        assert!(parse_authorization_header("Bearer abc").is_none());
        assert!(parse_authorization_header("Basic dXNlcjpwdw==").is_none());
        assert!(parse_authorization_header("MediaBrowser").is_none());
        assert!(parse_authorization_header("").is_none());
    }

    #[test]
    fn builds_and_round_trips() {
        let h = AuthHeader {
            client: Some("Swiftfin".into()),
            device: Some("Apple TV 4K".into()),
            device_id: Some("D-1".into()),
            version: Some("1.0".into()),
            token: Some("t".into()),
        };
        let s = h.to_header_value();
        assert_eq!(
            s,
            r#"MediaBrowser Client="Swiftfin", Version="1.0", DeviceId="D-1", Device="Apple%20TV%204K", Token="t""#
        );
        assert_eq!(parse_authorization_header(&s).unwrap(), h);
    }

    #[test]
    fn token_lookup_order() {
        let q = vec![("api_key".to_string(), "fromquery".to_string())];
        let a = AuthHeader {
            token: Some("fromauth".into()),
            ..Default::default()
        };
        assert_eq!(
            find_token(Some(&a), Some("emby"), None, &q).as_deref(),
            Some("fromauth")
        );
        assert_eq!(
            find_token(None, Some("emby"), Some("mb"), &q).as_deref(),
            Some("emby")
        );
        assert_eq!(
            find_token(None, Some(""), Some("mb"), &q).as_deref(),
            Some("mb")
        );
        assert_eq!(
            find_token(None, None, None, &q).as_deref(),
            Some("fromquery")
        );
        let q2 = vec![("ApiKey".to_string(), "k".to_string())];
        assert_eq!(find_token(None, None, None, &q2).as_deref(), Some("k"));
        assert_eq!(find_token(None, None, None, &[]), None);
    }
}
