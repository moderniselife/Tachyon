//! Passwords (argon2id) and stateless bearer tokens (HMAC-SHA256 over user, profile and expiry).

use argon2::password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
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
        .map(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
        .unwrap_or(false)
}

/// Who a valid token belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Claims {
    pub user: i64,
    pub profile: i64,
    pub expires: i64,
}

#[derive(Clone)]
pub struct Tokens {
    key: Vec<u8>,
    ttl_secs: i64,
}

impl Tokens {
    pub fn new(key: impl Into<Vec<u8>>, ttl_secs: i64) -> Self {
        Self { key: key.into(), ttl_secs }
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

    pub fn issue(&self, user: i64, profile: i64, now: i64) -> String {
        let body = format!("{user}.{profile}.{}", now + self.ttl_secs);
        let sig = URL_SAFE_NO_PAD.encode(self.sign(&body));
        format!("{}.{sig}", URL_SAFE_NO_PAD.encode(body))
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
        };
        (claims.expires > now).then_some(claims)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_round_trip() {
        let h = hash_password("hunter2").unwrap();
        assert!(verify_password("hunter2", &h));
        assert!(!verify_password("hunter3", &h));
        assert!(!verify_password("x", "not a hash"));
    }

    #[test]
    fn token_round_trip_and_tamper() {
        let t = Tokens::new(b"k".to_vec(), 100);
        let tok = t.issue(7, 9, 1000);
        assert_eq!(t.verify(&tok, 1050), Some(Claims { user: 7, profile: 9, expires: 1100 }));
        assert_eq!(t.verify(&tok, 1100), None, "expired");
        let other = Tokens::new(b"other".to_vec(), 100);
        assert_eq!(other.verify(&tok, 1050), None, "wrong key");
        let (b, s) = tok.split_once('.').unwrap();
        let forged_body = URL_SAFE_NO_PAD.encode("1.9.99999");
        assert_eq!(t.verify(&format!("{forged_body}.{s}"), 1050), None);
        assert_eq!(t.verify(b, 1050), None);
        assert_eq!(t.verify("", 1050), None);
    }
}
