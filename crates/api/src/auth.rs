//! Passwords (argon2id) and bearer tokens: HMAC-SHA256 over user, profile, expiry and the sign-in
//! session they belong to. The signature proves the token was issued here; the session (see
//! [`crate::accounts::SessionStore`]) says it has not been signed out since.

use argon2::password_hash::{
    rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString,
};
use argon2::Argon2;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

pub fn hash_password(password: &str) -> anyhow::Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| anyhow::anyhow!("hash: {e}"))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash)
        .map(|h| {
            Argon2::default()
                .verify_password(password.as_bytes(), &h)
                .is_ok()
        })
        .unwrap_or(false)
}

/// Who a valid token belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claims {
    pub user: i64,
    pub profile: i64,
    pub expires: i64,
    /// The sign-in session (None: a token from before sessions, or a stream token).
    pub sid: Option<String>,
}

#[derive(Clone)]
pub struct Tokens {
    key: Vec<u8>,
    ttl_secs: i64,
    /// Sign-in sessions. With them, an account's token is only good while its session is live
    /// (and tokens from before sessions are refused); without (tests), the signature is enough.
    sessions: Option<std::sync::Arc<crate::accounts::SessionStore>>,
}

impl Tokens {
    pub fn new(key: impl Into<Vec<u8>>, ttl_secs: i64) -> Self {
        Self {
            key: key.into(),
            ttl_secs,
            sessions: None,
        }
    }

    pub fn with_sessions(
        mut self,
        sessions: std::sync::Arc<crate::accounts::SessionStore>,
    ) -> Self {
        self.sessions = Some(sessions);
        self
    }

    pub fn sessions(&self) -> Option<&std::sync::Arc<crate::accounts::SessionStore>> {
        self.sessions.as_ref()
    }

    /// How long a token lasts.
    pub fn ttl_secs(&self) -> i64 {
        self.ttl_secs
    }

    /// A random 32-byte key, hex encoded, for a fresh config.
    pub fn generate_key() -> String {
        let bytes: [u8; 32] = rand::random();
        hex::encode(bytes)
    }

    fn sign(&self, body: &str) -> Vec<u8> {
        let mut mac = HmacSha256::new_from_slice(&self.key).expect("hmac takes any key length");
        mac.update(body.as_bytes());
        mac.finalize().into_bytes().to_vec()
    }

    /// A token with no session (tests, and nothing else: with sessions configured such tokens
    /// are refused).
    pub fn issue(&self, user: i64, profile: i64, now: i64) -> String {
        let body = format!("{user}.{profile}.{}", now + self.ttl_secs);
        let sig = URL_SAFE_NO_PAD.encode(self.sign(&body));
        format!("{}.{sig}", URL_SAFE_NO_PAD.encode(body))
    }

    /// A token of a sign-in session. `expires` is the session's own end (a profile switch keeps it).
    pub fn issue_session(&self, user: i64, profile: i64, sid: &str, expires: i64) -> String {
        let body = format!("{user}.{profile}.{expires}.{sid}");
        let sig = URL_SAFE_NO_PAD.encode(self.sign(&body));
        format!("{}.{sig}", URL_SAFE_NO_PAD.encode(body))
    }

    /// A token that only opens `/stream` (user -1: no account has it): handed to transcode
    /// workers so they can read a file for a while.
    pub fn issue_stream(&self, now: i64, ttl_secs: i64) -> String {
        let body = format!("-1.-1.{}", now + ttl_secs);
        let sig = URL_SAFE_NO_PAD.encode(self.sign(&body));
        format!("{}.{sig}", URL_SAFE_NO_PAD.encode(body))
    }

    /// A token for one file's `/stream` URL, handed to the holder of `caller` (user -2: no account
    /// has it). It opens that file and nothing else, until the caller's session ends or is signed
    /// out; so a direct-play link can't be turned into a way to read the rest of the sources.
    pub fn issue_file_for(&self, caller: &str, source: &str, path: &str, now: i64) -> String {
        let (expires, sid) = self
            .verify(caller, now)
            .map(|c| (c.expires, c.sid.unwrap_or_default()))
            .unwrap_or((now + 3600, String::new()));
        let body = format!("-2.-1.{expires}.{}~{sid}", file_scope(source, path));
        let sig = URL_SAFE_NO_PAD.encode(self.sign(&body));
        format!("{}.{sig}", URL_SAFE_NO_PAD.encode(body))
    }

    /// Whether `token` opens `/stream/{source}/{path}`: a worker's stream token (any file), or a
    /// file token for exactly this file whose session is still live. Account tokens don't.
    pub async fn opens_file(&self, token: &str, source: &str, path: &str, now: i64) -> bool {
        let Some(c) = self.verify(token, now) else {
            return false;
        };
        match c.user {
            -1 => true,
            -2 => {
                let Some((scope, sid)) = c.sid.as_deref().and_then(|s| s.split_once('~')) else {
                    return false;
                };
                if scope != file_scope(source, path) {
                    return false;
                }
                match (&self.sessions, sid) {
                    (_, "") | (None, _) => true,
                    (Some(store), sid) => store.live_user(sid).await.is_some(),
                }
            }
            _ => false,
        }
    }

    pub fn verify(&self, token: &str, now: i64) -> Option<Claims> {
        let (body64, sig64) = token.split_once('.')?;
        let body = String::from_utf8(URL_SAFE_NO_PAD.decode(body64).ok()?).ok()?;
        let sig = URL_SAFE_NO_PAD.decode(sig64).ok()?;
        let mut mac = HmacSha256::new_from_slice(&self.key).ok()?;
        mac.update(body.as_bytes());
        mac.verify_slice(&sig).ok()?;
        let mut parts = body.split('.');
        let claims = Claims {
            user: parts.next()?.parse().ok()?,
            profile: parts.next()?.parse().ok()?,
            expires: parts.next()?.parse().ok()?,
            sid: parts.next().map(str::to_owned).filter(|s| !s.is_empty()),
        };
        if parts.next().is_some() {
            return None;
        }
        (claims.expires > now).then_some(claims)
    }

    /// `verify`, and for an account's token, that its session has not been signed out. Stream
    /// tokens (user -1) need no session.
    pub async fn verify_live(&self, token: &str, now: i64) -> Option<Claims> {
        let c = self.verify(token, now)?;
        if c.user < 0 {
            return Some(c);
        }
        match (&self.sessions, &c.sid) {
            (None, _) => Some(c),
            (Some(_), None) => None,
            (Some(store), Some(sid)) => (store.live_user(sid).await == Some(c.user)).then_some(c),
        }
    }
}

/// What a file token is bound to: a hash of the file's source and path.
pub fn file_scope(source: &str, path: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(source.as_bytes());
    h.update([0]);
    h.update(path.trim_start_matches('/').as_bytes());
    h.finalize()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn file_tokens_open_one_file_only() {
        let t = Tokens::new(b"k".to_vec(), 3600);
        let user = t.issue_session(7, 9, "sid1", 5000);
        let f = t.issue_file_for(&user, "webdav", "Films/A (2020)/a.mkv", 1000);
        assert!(
            t.opens_file(&f, "webdav", "Films/A (2020)/a.mkv", 1000)
                .await
        );
        assert!(
            t.opens_file(&f, "webdav", "/Films/A (2020)/a.mkv", 1000)
                .await
        );
        assert!(
            !t.opens_file(&f, "webdav", "Films/B/b.mkv", 1000).await,
            "another file"
        );
        assert!(
            !t.opens_file(&f, "local", "Films/A (2020)/a.mkv", 1000)
                .await,
            "another source"
        );
        assert!(
            !t.opens_file(&f, "webdav", "Films/A (2020)/a.mkv", 5000)
                .await,
            "ends with the session"
        );
        assert!(
            !t.opens_file(&user, "webdav", "Films/A (2020)/a.mkv", 1000)
                .await,
            "an account token is not a file token"
        );
        assert!(
            t.opens_file(&t.issue_stream(1000, 60), "webdav", "x.mkv", 1000)
                .await,
            "workers read any file"
        );
        let c = t.verify(&f, 1000).unwrap();
        assert!(
            c.user < 0,
            "file tokens belong to no account, so the API refuses them"
        );
    }

    #[test]
    fn password_round_trip() {
        let h = hash_password("hunter2").unwrap();
        assert!(verify_password("hunter2", &h));
        assert!(!verify_password("hunter3", &h));
        assert!(!verify_password("x", "not a hash"));
    }

    #[test]
    fn stream_tokens_verify_but_belong_to_no_account() {
        let t = Tokens::new(b"k".to_vec(), 100);
        let tok = t.issue_stream(1000, 7200);
        assert_eq!(
            t.verify(&tok, 5000),
            Some(Claims {
                user: -1,
                profile: -1,
                expires: 8200,
                sid: None
            })
        );
        assert_eq!(t.verify(&tok, 8200), None);
    }

    #[test]
    fn token_round_trip_and_tamper() {
        let t = Tokens::new(b"k".to_vec(), 100);
        let tok = t.issue(7, 9, 1000);
        assert_eq!(
            t.verify(&tok, 1050),
            Some(Claims {
                user: 7,
                profile: 9,
                expires: 1100,
                sid: None
            })
        );
        assert_eq!(t.verify(&tok, 1100), None, "expired");
        let other = Tokens::new(b"other".to_vec(), 100);
        assert_eq!(other.verify(&tok, 1050), None, "wrong key");
        let (b, s) = tok.split_once('.').unwrap();
        let forged_body = URL_SAFE_NO_PAD.encode("1.9.99999");
        assert_eq!(t.verify(&format!("{forged_body}.{s}"), 1050), None);
        assert_eq!(t.verify(b, 1050), None);
        assert_eq!(t.verify("", 1050), None);
    }

    #[test]
    fn session_tokens_carry_their_session_and_cannot_be_rebound() {
        let t = Tokens::new(b"k".to_vec(), 100);
        let tok = t.issue_session(7, 9, "abc123", 5000);
        assert_eq!(
            t.verify(&tok, 1000),
            Some(Claims {
                user: 7,
                profile: 9,
                expires: 5000,
                sid: Some("abc123".into())
            })
        );
        // the session id is under the signature: swapping it breaks the token
        let (_, sig) = tok.split_once('.').unwrap();
        let swapped = URL_SAFE_NO_PAD.encode("7.9.5000.other");
        assert_eq!(t.verify(&format!("{swapped}.{sig}"), 1000), None);
        // extra fields are refused rather than ignored
        let body = "7.9.5000.abc.extra";
        let sig = URL_SAFE_NO_PAD.encode(t.sign(body));
        assert_eq!(
            t.verify(&format!("{}.{sig}", URL_SAFE_NO_PAD.encode(body)), 1000),
            None
        );
    }
}
