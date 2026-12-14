//! A YouTube sign-in is a set of browser cookies (yt-dlp has no other way in since Google closed
//! the TV sign-in to it). People paste or upload them in one of two shapes: a Netscape
//! `cookies.txt` file, or the JSON array that cookie-editor browser extensions export. Both become
//! a `cookies.txt` holding only the YouTube and Google cookies.

use serde_json::Value;
use sha2::{Digest, Sha256};

const HEADER: &str = "# Netscape HTTP Cookie File";

/// Cookies for these sites are kept; everything else in an export is dropped.
fn wanted(domain: &str) -> bool {
    let d = domain
        .trim_start_matches("#HttpOnly_")
        .trim_start_matches('.')
        .to_ascii_lowercase();
    d == "youtube.com"
        || d.ends_with(".youtube.com")
        || d == "google.com"
        || d.ends_with(".google.com")
        || d.starts_with("google.")
        || d.contains(".google.")
}

/// One cookies.txt line: domain, subdomains, path, secure, expiry, name, value.
fn line(
    domain: &str,
    subdomains: bool,
    path: &str,
    secure: bool,
    expiry: i64,
    name: &str,
    value: &str,
) -> String {
    let b = |v: bool| if v { "TRUE" } else { "FALSE" };
    format!(
        "{domain}\t{}\t{path}\t{}\t{expiry}\t{name}\t{value}",
        b(subdomains),
        b(secure)
    )
}

/// `cookies.txt` text from what was pasted or uploaded, or why it can't be used.
pub fn normalise(input: &str) -> Result<String, String> {
    let input = input.trim_start_matches('\u{feff}').trim();
    if input.is_empty() {
        return Err("No cookies were given.".into());
    }
    let mut lines = vec![];
    if input.starts_with('[') || input.starts_with('{') {
        let v: Value = serde_json::from_str(input).map_err(|_| {
            "That isn't a cookies.txt file or a cookie-editor JSON export.".to_string()
        })?;
        let items = match &v {
            Value::Array(a) => a.clone(),
            Value::Object(o) => o
                .get("cookies")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
            _ => vec![],
        };
        for c in items {
            let s = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            let (domain, name) = (s("domain"), s("name"));
            if domain.is_empty() || name.is_empty() || !wanted(&domain) {
                continue;
            }
            let host_only = c
                .get("hostOnly")
                .and_then(Value::as_bool)
                .unwrap_or(!domain.starts_with('.'));
            let domain = if host_only || domain.starts_with('.') {
                domain
            } else {
                format!(".{domain}")
            };
            let path = Some(s("path"))
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| "/".into());
            let secure = c.get("secure").and_then(Value::as_bool).unwrap_or(false);
            let expiry = c
                .get("expirationDate")
                .or_else(|| c.get("expires"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0) as i64;
            let value = s("value");
            if value.contains(['\t', '\n', '\r']) {
                continue;
            }
            lines.push(line(
                &domain,
                !host_only,
                &path,
                secure,
                expiry.max(0),
                &name,
                &value,
            ));
        }
    } else {
        for l in input.lines() {
            let l = l.trim_end_matches('\r');
            if l.trim().is_empty() || (l.starts_with('#') && !l.starts_with("#HttpOnly_")) {
                continue;
            }
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() != 7 {
                return Err("That cookies.txt has lines that aren't cookies (each line needs 7 tab-separated parts). Export it again with a cookies.txt extension.".into());
            }
            if wanted(f[0]) {
                lines.push(l.to_string());
            }
        }
    }
    if lines.is_empty() {
        return Err("There are no youtube.com cookies in that. Export them while youtube.com is open and you're signed in.".into());
    }
    let out = format!("{HEADER}\n{}\n", lines.join("\n"));
    if !signed_in(&out) {
        return Err("Those YouTube cookies aren't from a signed-in browser. Sign in to YouTube, then export them again.".into());
    }
    Ok(out)
}

/// Whether the cookies carry a Google sign-in for YouTube.
pub fn signed_in(cookies: &str) -> bool {
    cookies.lines().any(|l| {
        let f: Vec<&str> = l.split('\t').collect();
        f.len() == 7
            && wanted(f[0])
            && matches!(
                f[5],
                "SID" | "__Secure-3PSID" | "__Secure-1PSID" | "LOGIN_INFO" | "SAPISID"
            )
            && !f[6].is_empty()
    })
}

/// A short stable name for a set of cookies (cache keys; never the cookies themselves).
pub fn fingerprint(cookies: Option<&str>) -> String {
    match cookies {
        None => "anon".into(),
        Some(c) => hex::encode(&Sha256::digest(c.as_bytes())[..8]),
    }
}

/// The cookies with their lines in a fixed order, to tell whether yt-dlp changed any.
pub fn canonical(cookies: &str) -> Vec<String> {
    let mut v: Vec<String> = cookies
        .lines()
        .filter(|l| !l.trim().is_empty() && (!l.starts_with('#') || l.starts_with("#HttpOnly_")))
        .map(str::to_string)
        .collect();
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    const TXT: &str = "# Netscape HTTP Cookie File\n# comment\n.youtube.com\tTRUE\t/\tTRUE\t1900000000\tSID\tabc\n.example.com\tTRUE\t/\tFALSE\t0\tx\ty\n#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t1900000000\tLOGIN_INFO\tzzz\n";

    #[test]
    fn keeps_only_youtube_and_google_lines() {
        let out = normalise(TXT).unwrap();
        assert!(out.starts_with(HEADER));
        assert!(out.contains("\tSID\tabc"));
        assert!(out.contains("#HttpOnly_.youtube.com"));
        assert!(!out.contains("example.com"));
    }

    #[test]
    fn json_exports_become_cookies_txt() {
        let j = r#"[{"domain":".youtube.com","hostOnly":false,"path":"/","secure":true,"expirationDate":1900000000.5,"name":"__Secure-3PSID","value":"v1"},
                    {"domain":"www.youtube.com","hostOnly":true,"path":"/","secure":false,"session":true,"name":"PREF","value":"f6=8"},
                    {"domain":".facebook.com","name":"c_user","value":"1"}]"#;
        let out = normalise(j).unwrap();
        assert!(out.contains(".youtube.com\tTRUE\t/\tTRUE\t1900000000\t__Secure-3PSID\tv1"));
        assert!(out.contains("www.youtube.com\tFALSE\t/\tFALSE\t0\tPREF\tf6=8"));
        assert!(!out.contains("facebook"));
    }

    #[test]
    fn signed_out_or_broken_exports_are_refused() {
        assert!(normalise(".youtube.com\tTRUE\t/\tFALSE\t0\tPREF\tx").is_err());
        assert!(normalise("hello world").is_err());
        assert!(normalise("").is_err());
        assert!(normalise("[]").is_err());
    }

    #[test]
    fn canonical_ignores_order_and_comments() {
        let a = "# x\nb\t1\t2\t3\t4\t5\t6\na\t1\t2\t3\t4\t5\t6\n";
        let b = "a\t1\t2\t3\t4\t5\t6\nb\t1\t2\t3\t4\t5\t6";
        assert_eq!(canonical(a), canonical(b));
        assert_ne!(fingerprint(Some(a)), fingerprint(Some(b)));
        assert_eq!(fingerprint(None), "anon");
    }
}
