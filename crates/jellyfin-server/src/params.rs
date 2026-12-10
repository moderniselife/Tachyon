//! Query-string parsing the way ASP.NET does it: names are case-insensitive, a name can repeat
//! (`ids=a&ids=b`), and list values are comma separated (sometimes pipe separated).

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use std::collections::HashSet;
use tachyon_jellyfin_api::Guid;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Params(pub Vec<(String, String)>);

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                match std::str::from_utf8(&b[i + 1..i + 3])
                    .ok()
                    .and_then(|h| u8::from_str_radix(h, 16).ok())
                {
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

impl Params {
    pub fn parse(query: Option<&str>) -> Self {
        let Some(q) = query else {
            return Self::default();
        };
        Params(
            q.split('&')
                .filter(|kv| !kv.is_empty())
                .map(|kv| {
                    let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                    (decode(k).to_ascii_lowercase(), decode(v))
                })
                .collect(),
        )
    }

    /// First non-empty value of `key` (any case).
    pub fn get(&self, key: &str) -> Option<&str> {
        let key = key.to_ascii_lowercase();
        self.0
            .iter()
            .find(|(k, v)| *k == key && !v.is_empty())
            .map(|(_, v)| v.as_str())
    }

    /// Every value of `key`, each split on `,` and `|`, empty pieces dropped.
    pub fn list(&self, key: &str) -> Vec<String> {
        let key = key.to_ascii_lowercase();
        self.0
            .iter()
            .filter(|(k, _)| *k == key)
            .flat_map(|(_, v)| v.split([',', '|']))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect()
    }

    pub fn set(&self, key: &str) -> HashSet<String> {
        self.list(key)
            .into_iter()
            .map(|s| s.to_ascii_lowercase())
            .collect()
    }

    pub fn bool(&self, key: &str) -> Option<bool> {
        match self.get(key)?.to_ascii_lowercase().as_str() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        }
    }

    pub fn i64(&self, key: &str) -> Option<i64> {
        self.get(key)?.trim().parse().ok()
    }

    pub fn guid(&self, key: &str) -> Option<Guid> {
        self.get(key)?.parse().ok()
    }

    pub fn guids(&self, key: &str) -> Vec<Guid> {
        self.list(key)
            .iter()
            .filter_map(|s| s.parse().ok())
            .collect()
    }

    /// Pairs as the shape `find_token` takes.
    pub fn pairs(&self) -> &[(String, String)] {
        &self.0
    }
}

#[axum::async_trait]
impl<S: Send + Sync> FromRequestParts<S> for Params {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(Params::parse(parts.uri.query()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_case_insensitive_and_values_decoded() {
        let p = Params::parse(Some(
            "UserId=abc&includeItemTypes=Movie%2CSeries&SearchTerm=big+buck%20bunny&x",
        ));
        assert_eq!(p.get("userid"), Some("abc"));
        assert_eq!(p.get("USERID"), Some("abc"));
        assert_eq!(p.list("IncludeItemTypes"), vec!["Movie", "Series"]);
        assert_eq!(p.get("searchTerm"), Some("big buck bunny"));
        assert_eq!(p.get("missing"), None);
        assert_eq!(p.get("x"), None, "empty values are absent");
    }

    #[test]
    fn lists_repeat_comma_and_pipe() {
        let p = Params::parse(Some(
            "ids=a,b&ids=c&genres=Action|Comedy&fields=Overview,,MediaSources",
        ));
        assert_eq!(p.list("ids"), vec!["a", "b", "c"]);
        assert_eq!(p.list("genres"), vec!["Action", "Comedy"]);
        assert!(p.set("fields").contains("mediasources"));
        assert_eq!(p.list("nothing"), Vec::<String>::new());
    }

    #[test]
    fn typed_getters() {
        let p = Params::parse(Some(
            "recursive=True&limit=25&startIndex=x&parentId=7463687900010000000000000000007b",
        ));
        assert_eq!(p.bool("recursive"), Some(true));
        assert_eq!(p.i64("limit"), Some(25));
        assert_eq!(p.i64("startindex"), None);
        assert_eq!(
            p.guid("parentid").map(|g| g.to_string()).as_deref(),
            Some("7463687900010000000000000000007b")
        );
        assert_eq!(Params::parse(None), Params::default());
    }

    #[test]
    fn decodes_edge_cases() {
        assert_eq!(decode("100%"), "100%");
        assert_eq!(decode("%zz"), "%zz");
        assert_eq!(decode("a%2"), "a%2");
        assert_eq!(decode("%41%2b"), "A+");
    }
}
