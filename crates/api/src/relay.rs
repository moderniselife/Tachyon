//! The server's half of the sign-in relay (`relay/`, docs/design/sign-in.md).
//!
//! With `email_relay_url` set (admin setting; empty means off), the server tells the relay which emails
//! belong to people on it, so a device that knows only an email can find this server: it registers each
//! confirmed email (`POST /v1/register`), removes one when it is removed or changed (`/v1/unregister`), registers all
//! of them again every day (so a relay that lost its data, or a server newly pointed at it, catches up), and
//! removes them all when the setting is cleared or points elsewhere. Every call is signed with this
//! server's own Ed25519 key (made on first use, kept in `relay_key`, shown nowhere) over `"<time ms>.<body>"`.
//! The relay does the hashing and sealing; the server sends it the email, its own public address and its name.
//! The relay then asks the email's owner to confirm the server, and forwards nothing for the email until they do.
//!
//! The relay passes a sign-in ask back as an ordinary `POST /auth/email/link`. The link is made here, but the
//! relay sends the mail: the server hands the link back to the relay (`POST /v1/deliver`, signed with the same key,
//! see [`deliver`]), so a server needs no mail setup of its own. The relay mails it only to the email asked for,
//! only for a server registered for that email, and only for a link on that server's own address. (The link is
//! not returned in the answer to the relay's ask: the ask carries no secret, so anyone could make it.) A server with
//! no relay still sends through [`crate::emailauth::Mailer`], which by default sends nothing.

use std::time::Duration;

use base64::Engine;
use ring::rand::SecureRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::json;

use crate::ApiState;

const DAILY: Duration = Duration::from_secs(24 * 3600);
const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// The relay's address from the setting: https, or http on this machine (for tests and a relay run locally); no path.
pub fn endpoint(raw: &str) -> Option<String> {
    let u = reqwest::Url::parse(raw.trim()).ok()?;
    let host = u.host_str()?;
    let loopback = matches!(host, "127.0.0.1" | "localhost" | "[::1]");
    let ok = u.scheme() == "https" || (u.scheme() == "http" && loopback);
    if !ok || !u.username().is_empty() || u.password().is_some() || !matches!(u.path(), "" | "/") {
        return None;
    }
    Some(u.as_str().trim_end_matches('/').to_owned())
}

/// This server's address as the relay wants it: `https://host`, no port, no path. None when `public_url` is not that.
pub fn server_address(public_url: Option<&str>) -> Option<String> {
    let u = reqwest::Url::parse(public_url?.trim()).ok()?;
    let host = u.host_str()?.to_lowercase();
    if u.scheme() != "https" || u.port().is_some() || !host.contains('.') {
        return None;
    }
    Some(format!("https://{host}"))
}

/// What a call to the relay carries: the public key, and the signature over `"<time>.<body>"`.
pub fn sign(kp: &Ed25519KeyPair, time_ms: u64, body: &str) -> (String, String) {
    let sig = kp.sign(format!("{time_ms}.{body}").as_bytes());
    (
        B64.encode(kp.public_key().as_ref()),
        B64.encode(sig.as_ref()),
    )
}

pub fn key_from_seed(seed: &[u8]) -> Option<Ed25519KeyPair> {
    Ed25519KeyPair::from_seed_unchecked(seed).ok()
}

async fn key(st: &ApiState) -> Result<Ed25519KeyPair, String> {
    let pool = st.catalog.pool();
    let get = || async {
        sqlx::query_scalar::<_, Vec<u8>>("SELECT seed FROM relay_key WHERE id")
            .fetch_optional(pool)
            .await
    };
    let seed = match get().await.map_err(|e| e.to_string())? {
        Some(s) => s,
        None => {
            let mut s = vec![0u8; 32];
            ring::rand::SystemRandom::new()
                .fill(&mut s)
                .map_err(|_| "no randomness".to_string())?;
            sqlx::query("INSERT INTO relay_key (seed) VALUES ($1) ON CONFLICT DO NOTHING")
                .bind(&s)
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?;
            get().await.map_err(|e| e.to_string())?.ok_or("no key")?
        }
    };
    key_from_seed(&seed).ok_or_else(|| "the stored key is not valid".into())
}

async fn call(
    kp: &Ed25519KeyPair,
    relay: &str,
    path: &str,
    email: &str,
    server: &str,
    name: Option<&str>,
) -> Result<(), String> {
    let mut body = json!({ "email": email, "server": server });
    if let Some(name) = name {
        // shown to the email's owner when the relay asks them to confirm this server
        body["name"] = json!(name);
    }
    post(kp, relay, path, body).await
}

/// One signed call to the relay.
async fn post(
    kp: &Ed25519KeyPair,
    relay: &str,
    path: &str,
    body: serde_json::Value,
) -> Result<(), String> {
    let body = body.to_string();
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_millis() as u64;
    let (pk, sig) = sign(kp, time, &body);
    let res = reqwest::Client::new()
        .post(format!("{relay}{path}"))
        .timeout(Duration::from_secs(10))
        .header("content-type", "application/json")
        .header("x-relay-key", pk)
        .header("x-relay-time", time.to_string())
        .header("x-relay-sig", sig)
        .body(body)
        .send()
        .await
        .map_err(|e| e.without_url().to_string())?;
    if res.status().is_success() {
        Ok(())
    } else {
        Err(format!("the relay answered {}", res.status()))
    }
}

struct Setup {
    relay: String,
    server: String,
    /// The server's name, as the person who gets the confirmation email sees it.
    name: String,
}

async fn setup(st: &ApiState) -> Option<Setup> {
    let raw = crate::admin::setting(&st.catalog, "email_relay_url").await;
    let name = crate::admin::setting(&st.catalog, "server_name").await;
    Some(Setup {
        relay: endpoint(raw.as_str().unwrap_or(""))?,
        server: server_address(st.public_url().await.as_deref())?,
        name: name.as_str().unwrap_or("Tachyon").to_owned(),
    })
}

/// Whether sign-in links go through a relay: one is set and this server has registered with it.
pub async fn in_use(st: &ApiState) -> bool {
    public_url(st).await.is_some()
}

/// Hands a sign-in link to the relay to mail to `email`. The link must start with this server's own address (the
/// relay checks too). `Ok(false)`: no relay is in use, so the caller sends it some other way.
pub async fn deliver(st: &ApiState, email: &str, name: &str, link: &str) -> Result<bool, String> {
    let (Some(want), true) = (setup(st).await, in_use(st).await) else {
        return Ok(false);
    };
    let kp = key(st).await?;
    post(
        &kp,
        &want.relay,
        "/v1/deliver",
        json!({ "email": email, "server": want.server, "name": name, "link": link }),
    )
    .await?;
    Ok(true)
}

/// A confirmed email: tell the relay (in the background; the daily run catches up if this fails).
/// Whether a relay is set is decided now, when the email is confirmed, not whenever the background
/// task runs: an email confirmed with no relay is left to the first sync once one is set, which
/// otherwise could register it a second time.
pub async fn registered(st: &ApiState, email: &str) {
    let Some(s) = setup(st).await else { return };
    let (st, email) = (st.clone(), email.to_owned());
    tokio::spawn(async move {
        let Ok(kp) = key(&st).await else { return };
        if let Err(e) = call(
            &kp,
            &s.relay,
            "/v1/register",
            &email,
            &s.server,
            Some(&s.name),
        )
        .await
        {
            tracing::warn!(error = %e, "registering an email with the sign-in relay failed; the daily run retries");
        }
    });
}

/// An email removed or replaced: remember to tell the relay, and tell it now if it can be reached.
pub async fn removed(st: &ApiState, email: &str) {
    let _ = sqlx::query("INSERT INTO relay_removals (email) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(email)
        .execute(st.catalog.pool())
        .await;
    let st = st.clone();
    tokio::spawn(async move {
        let _ = flush_removals(&st).await;
    });
}

async fn flush_removals(st: &ApiState) -> Result<(), String> {
    let pool = st.catalog.pool();
    let Some(s) = setup(st).await else {
        // no relay to tell: nothing is waiting for one
        if sqlx::query_scalar::<_, Option<String>>("SELECT registered_url FROM relay_key WHERE id")
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?
            .flatten()
            .is_none()
        {
            sqlx::query("DELETE FROM relay_removals")
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?;
        }
        return Ok(());
    };
    let kp = key(st).await?;
    let rows: Vec<String> =
        sqlx::query_scalar("SELECT email FROM relay_removals ORDER BY created_at")
            .fetch_all(pool)
            .await
            .map_err(|e| e.to_string())?;
    for email in rows {
        // someone else has since confirmed this address here: it stays registered
        let still: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM users WHERE lower(email) = $1 AND email_confirmed_at IS NOT NULL",
        )
        .bind(&email)
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
        if still == 0 {
            call(&kp, &s.relay, "/v1/unregister", &email, &s.server, None).await?;
        }
        sqlx::query("DELETE FROM relay_removals WHERE email = $1")
            .bind(&email)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Brings the relay in line: removes what is waiting, registers every confirmed email, and, when the setting was
/// cleared or changed, removes everything from the relay it was registered with. Returns how many it registered.
pub async fn sync(st: &ApiState) -> Result<usize, String> {
    let pool = st.catalog.pool();
    let now = setup(st).await;
    let was: Option<String> =
        sqlx::query_scalar::<_, Option<String>>("SELECT registered_url FROM relay_key WHERE id")
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?
            .flatten();
    let emails: Vec<String> = sqlx::query_scalar(
        "SELECT lower(email) FROM users WHERE email IS NOT NULL AND email_confirmed_at IS NOT NULL",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    // turned off, or pointed at another relay: take everything off the old one
    if let Some(old) = was.as_deref() {
        if now.as_ref().map(|s| s.relay.as_str()) != Some(old) {
            if let Some(server) = server_address(st.public_url().await.as_deref()) {
                let kp = key(st).await?;
                for e in &emails {
                    call(&kp, old, "/v1/unregister", e, &server, None).await?;
                }
            }
            sqlx::query("UPDATE relay_key SET registered_url = NULL WHERE id")
                .execute(pool)
                .await
                .map_err(|e| e.to_string())?;
        }
    }
    let Some(s) = now else {
        flush_removals(st).await?;
        return Ok(0);
    };
    let kp = key(st).await?;
    flush_removals(st).await?;
    for e in &emails {
        call(&kp, &s.relay, "/v1/register", e, &s.server, Some(&s.name)).await?;
    }
    sqlx::query("UPDATE relay_key SET registered_url = $1 WHERE id")
        .bind(&s.relay)
        .execute(pool)
        .await
        .map_err(|e| e.to_string())?;
    Ok(emails.len())
}

/// Runs [`sync`] a minute after start and then daily.
pub fn spawn_worker(st: ApiState) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(60)).await;
        loop {
            if let Err(e) = sync(&st).await {
                tracing::warn!(error = %e, "syncing emails with the sign-in relay failed; trying again tomorrow");
            }
            tokio::time::sleep(DAILY).await;
        }
    });
}

/// The relay's address for apps to show a QR code for (public), when this server is registered with one.
pub async fn public_url(st: &ApiState) -> Option<String> {
    let registered: Option<String> =
        sqlx::query_scalar::<_, Option<String>>("SELECT registered_url FROM relay_key WHERE id")
            .fetch_optional(st.catalog.pool())
            .await
            .ok()
            .flatten()
            .flatten();
    let want = setup(st).await?.relay;
    (registered.as_deref() == Some(&want)).then_some(want)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same vector the relay's tests use (relay/test/vector.json): a fixed seed signs a fixed body, and the
    /// relay's own verification accepts exactly this signature.
    #[test]
    fn the_signature_matches_the_vector_the_relay_verifies() {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("../../../relay/test/vector.json")).unwrap();
        let seed = hex::decode(v["seedHex"].as_str().unwrap()).unwrap();
        let kp = key_from_seed(&seed).unwrap();
        let (pk, sig) = sign(
            &kp,
            v["time"].as_u64().unwrap(),
            v["body"].as_str().unwrap(),
        );
        assert_eq!(pk, v["publicKey"].as_str().unwrap());
        assert_eq!(sig, v["signature"].as_str().unwrap());
    }

    #[test]
    fn the_relay_address_is_https_or_this_machine() {
        assert_eq!(
            endpoint("https://relay.example.org/").as_deref(),
            Some("https://relay.example.org")
        );
        assert_eq!(
            endpoint("http://127.0.0.1:8787").as_deref(),
            Some("http://127.0.0.1:8787")
        );
        for bad in [
            "",
            "http://relay.example.org",
            "https://u:p@relay.example.org",
            "https://relay.example.org/x",
            "ftp://x.org",
            "nonsense",
        ] {
            assert_eq!(endpoint(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_server_address_is_what_the_relay_accepts() {
        assert_eq!(
            server_address(Some("https://Media.Example.org/")).as_deref(),
            Some("https://media.example.org")
        );
        for bad in [
            None,
            Some("http://media.example.org"),
            Some("https://media.example.org:8443"),
            Some("https://localhost"),
        ] {
            assert_eq!(server_address(bad), None, "{bad:?}");
        }
    }
}
