//! One HTTP round trip with timeout and retries (429, 5xx, timeouts, connection errors).

use std::time::Duration;

use serde_json::Value;

use crate::config::Secret;
use crate::error::{AiError, Result};

pub struct Retry {
    pub timeout: Duration,
    pub retries: u32,
    pub base: Duration,
    /// Told about every push-back and every answer's rate-limit headers.
    pub pace: Option<std::sync::Arc<crate::pacer::Pacer>>,
}

/// A header as a number.
fn header_u64(r: &reqwest::Response, name: &str) -> Option<u64> {
    r.headers().get(name)?.to_str().ok()?.trim().parse().ok()
}

/// How long until the time in an `anthropic-ratelimit-*-reset` header (RFC 3339).
fn reset_in(r: &reqwest::Response, name: &str) -> Option<Duration> {
    let t =
        chrono::DateTime::parse_from_rfc3339(r.headers().get(name)?.to_str().ok()?.trim()).ok()?;
    (t.with_timezone(&chrono::Utc) - chrono::Utc::now())
        .to_std()
        .ok()
}

/// What a provider's answer tells the pacer: the allowance used up, or a request to wait.
fn tell_pacer(r: &Retry, res: &reqwest::Response) {
    let Some(p) = &r.pace else { return };
    let status = res.status().as_u16();
    if status == 429 || status == 529 {
        let asked = res
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(Duration::from_secs);
        p.push_back(asked);
    } else if let Some(w) = crate::pacer::wait_from_headers(
        header_u64(res, "anthropic-ratelimit-requests-remaining"),
        reset_in(res, "anthropic-ratelimit-requests-reset"),
        header_u64(res, "anthropic-ratelimit-tokens-remaining"),
        reset_in(res, "anthropic-ratelimit-tokens-reset"),
    ) {
        p.hold(w);
    }
}

/// The `Retry-After` of a response in whole seconds, if it has one.
fn retry_after(r: &reqwest::Response) -> Option<Duration> {
    r.headers()
        .get("retry-after")?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
        .map(|s| Duration::from_secs(s.min(30)))
}

/// A provider's error text: its JSON `error.message`, else the first 200 characters.
pub fn error_message(body: &str, key: &Secret) -> String {
    let from_json = serde_json::from_str::<Value>(body).ok().and_then(|v| {
        let e = v.get("error")?;
        e.get("message")
            .and_then(Value::as_str)
            .or_else(|| e.as_str())
            .map(str::to_owned)
    });
    let text = from_json.unwrap_or_else(|| body.trim().chars().take(200).collect());
    key.redact(&text)
}

/// Send the request `build` makes, retrying what is worth retrying. Returns the body of a 2xx.
pub async fn send(
    build: impl Fn() -> reqwest::RequestBuilder,
    r: &Retry,
    key: &Secret,
) -> Result<String> {
    let mut attempt = 0u32;
    loop {
        let delay = r
            .base
            .saturating_mul(1u32 << attempt.min(6))
            .min(Duration::from_secs(20));
        match build().timeout(r.timeout).send().await {
            Ok(res) => {
                let status = res.status();
                tell_pacer(r, &res);
                let wait = retry_after(&res).unwrap_or(delay);
                let body = match res.text().await {
                    Ok(b) => b,
                    Err(e) if attempt < r.retries => {
                        tracing::debug!(
                            "reading the provider's answer failed: {}",
                            key.redact(&e.without_url().to_string())
                        );
                        attempt += 1;
                        tokio::time::sleep(delay).await;
                        continue;
                    }
                    Err(e) => {
                        return Err(AiError::Transport(key.redact(&e.without_url().to_string())))
                    }
                };
                if status.is_success() {
                    return Ok(body);
                }
                let retryable = status.as_u16() == 429 || status.is_server_error();
                if retryable && attempt < r.retries {
                    tracing::debug!(
                        status = status.as_u16(),
                        attempt,
                        "provider asked us to wait; retrying"
                    );
                    attempt += 1;
                    tokio::time::sleep(wait).await;
                    continue;
                }
                return Err(AiError::Http {
                    status: status.as_u16(),
                    message: error_message(&body, key),
                });
            }
            Err(e) => {
                let transient = e.is_timeout() || e.is_connect() || e.is_request();
                if transient && attempt < r.retries {
                    attempt += 1;
                    tokio::time::sleep(delay).await;
                    continue;
                }
                return Err(if e.is_timeout() {
                    AiError::Timeout
                } else {
                    AiError::Transport(key.redact(&e.without_url().to_string()))
                });
            }
        }
    }
}

/// `base` + `path`, where a base with no path of its own (`http://localhost:1234`) gets `/v1`.
pub fn join_v1(base: &str, path: &str) -> String {
    let b = base.trim_end_matches('/');
    let after_scheme = b.split_once("://").map(|(_, r)| r).unwrap_or(b);
    let bare = !after_scheme.contains('/');
    if bare {
        format!("{b}/v1{path}")
    } else {
        format!("{b}{path}")
    }
}
