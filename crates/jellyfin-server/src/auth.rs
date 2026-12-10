//! Token extraction and verification. A token is a Tachyon token ([`tachyon_api::auth::Tokens`]),
//! so a login on either API works on both. It may arrive in every place real Jellyfin looks
//! (see `docs/jellyfin-api.md` section 2) plus `Authorization: Bearer`, which Tachyon's own clients use.

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::HeaderMap;
use tachyon_jellyfin_api::{find_token, parse_authorization_header, AuthHeader};

use crate::error::JfError;
use crate::params::Params;
use crate::JfState;

/// A caller with a valid token. `profile` is the Jellyfin "user".
#[derive(Debug, Clone)]
pub struct Auth {
    pub user: i64,
    pub profile: i64,
    pub token: String,
    pub device: AuthHeader,
}

/// The `MediaBrowser` header (or legacy `X-Emby-Authorization`) of a request.
pub fn device_header(headers: &HeaderMap) -> AuthHeader {
    ["authorization", "x-emby-authorization"]
        .iter()
        .filter_map(|h| headers.get(*h).and_then(|v| v.to_str().ok()))
        .find_map(parse_authorization_header)
        .unwrap_or_default()
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// The access token of a request, wherever the client put it.
pub fn token_of(headers: &HeaderMap, query: &Params) -> Option<String> {
    let dev = device_header(headers);
    find_token(
        Some(&dev),
        header(headers, "x-emby-token"),
        header(headers, "x-mediabrowser-token"),
        query.pairs(),
    )
    .or_else(|| {
        header(headers, "authorization")
            .and_then(|h| {
                h.strip_prefix("Bearer ")
                    .or_else(|| h.strip_prefix("bearer "))
            })
            .map(str::to_owned)
    })
}

#[axum::async_trait]
impl FromRequestParts<JfState> for Auth {
    type Rejection = JfError;

    async fn from_request_parts(parts: &mut Parts, state: &JfState) -> Result<Self, JfError> {
        let query = Params::parse(parts.uri.query());
        let token = token_of(&parts.headers, &query)
            .ok_or_else(|| JfError::unauthorized("missing access token"))?;
        let claims = state
            .tokens
            .verify_live(&token, chrono::Utc::now().timestamp())
            .await
            .filter(|c| c.user >= 0)
            .ok_or_else(|| JfError::unauthorized("invalid or expired access token"))?;
        Ok(Auth {
            user: claims.user,
            profile: claims.profile,
            token,
            device: device_header(&parts.headers),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn h(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut m = HeaderMap::new();
        for (k, v) in pairs {
            m.insert(*k, HeaderValue::from_str(v).unwrap());
        }
        m
    }

    #[test]
    fn every_token_location() {
        let q = Params::parse(Some("api_key=fromquery"));
        let none = Params::default();
        assert_eq!(
            token_of(
                &h(&[("authorization", r#"MediaBrowser Client="x", Token="t1""#)]),
                &none
            )
            .as_deref(),
            Some("t1")
        );
        assert_eq!(
            token_of(&h(&[("x-emby-token", "t2")]), &none).as_deref(),
            Some("t2")
        );
        assert_eq!(
            token_of(&h(&[("x-mediabrowser-token", "t3")]), &none).as_deref(),
            Some("t3")
        );
        assert_eq!(token_of(&h(&[]), &q).as_deref(), Some("fromquery"));
        assert_eq!(
            token_of(&h(&[]), &Params::parse(Some("ApiKey=k"))).as_deref(),
            Some("k")
        );
        assert_eq!(
            token_of(
                &h(&[("x-emby-authorization", r#"Emby Client="x", Token="t4""#)]),
                &none
            )
            .as_deref(),
            Some("t4")
        );
        assert_eq!(
            token_of(&h(&[("authorization", "Bearer t5")]), &none).as_deref(),
            Some("t5")
        );
        assert_eq!(
            token_of(
                &h(&[("authorization", r#"MediaBrowser Client="x""#)]),
                &none
            ),
            None
        );
    }

    #[test]
    fn device_identity() {
        let d = device_header(&h(&[(
            "authorization",
            r#"MediaBrowser Client="Swiftfin", Device="Apple%20TV", DeviceId="D1", Version="1.0""#,
        )]));
        assert_eq!(d.device.as_deref(), Some("Apple TV"));
        assert_eq!(d.client.as_deref(), Some("Swiftfin"));
    }
}
